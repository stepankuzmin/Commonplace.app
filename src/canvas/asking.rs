//! Where a person asks: a field at the selected text, and a field below each card.

use super::{
    Canvas,
    camera::Rect,
    pdf::{PagePassage, Surface},
    wake::AWAKE,
};
use crate::{
    book::versions::Field,
    composer::{self, Composer, HINT},
    controls::tip,
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

/// What a question or a note is about.
#[derive(Clone, Debug)]
pub(super) enum Passage {
    Text(Range<usize>),
    /// Something on the pages of a PDF.
    Page(PagePassage),
    /// Words that were selected in a diagram or a page of HTML: the id of its block, the words and where they were in the window.
    Block { block: String, text: String, place: Bounds<Pixels> },
}

/// The field at the selected text.
pub(super) struct Popup {
    composer: Entity<Composer>,
    card: String,
    passage: Passage,
    _events: Subscription,
}

impl Popup {
    pub fn is_on(&self, card: &str) -> bool {
        self.card == card
    }

    /// The area of a page that the field is about.
    pub fn page_area(&self, surface: Surface) -> Option<(usize, [f64; 4])> {
        match &self.passage {
            Passage::Page(passage) => passage.area(surface),
            Passage::Text(_) | Passage::Block { .. } => None,
        }
    }
}

/// The field below a card. It keeps what was written when it is closed.
pub(super) struct Drawer {
    composer: Entity<Composer>,
    is_open: bool,
    _events: Subscription,
}

const POPUP_WIDTH: f32 = 372.;
/// The tab that opens the field below a card.
pub(super) const HANDLE: (f32, f32) = (104., 24.);
/// The space around the field in which it still belongs to the card.
const DRAWER_REACH: f32 = 26.;

/// The field in which a person asks about selected text.
fn new_field(window: &mut Window, cx: &mut Context<Canvas>) -> Entity<Composer> {
    let field = cx.new(|cx| Composer::new(5, window, cx));
    field.update(cx, |field, _| field.selection = true);
    field
}

impl Canvas {
    /// Opens the field at the selection, if there is one.
    pub(super) fn open_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.as_ref() else { return };
        let card = &self.cards[selection.card];
        if card.document.text[selection.range.clone()].trim().is_empty() {
            return;
        }
        let passage = Passage::Text(selection.range.clone());
        self.show_popup(selection.card, passage, window, cx);
    }

    pub(super) fn show_popup(&mut self, card: usize, passage: Passage, window: &mut Window, cx: &mut Context<Self>) {
        if self.take_passage(card, &passage, window, cx) {
            return;
        }
        let card = self.cards[card].id.clone();
        let composer = new_field(window, cx);
        let unsent = self.book.as_ref().map(|book| book.unsent(Field::Passage(&card)).to_string()).unwrap_or_default();
        composer.update(cx, |composer, cx| {
            composer.can_note = !matches!(passage, Passage::Block { .. });
            composer.go_on_with(&unsent, window, cx);
        });
        window.focus(&composer.focus_handle(cx), cx);
        let events = cx.subscribe_in(&composer, window, |canvas, _, event, window, cx| canvas.popup_event(event, window, cx));
        self.popup = Some(Popup { composer, card, passage, _events: events });
        cx.notify();
    }

    /// Draws the field once, where nobody sees it. The first time, its letters take 7 ms, which made the frame that opens the
    /// popup late. This happens in one of the frames that follow an input anyway, when nothing has moved for a while.
    pub(super) fn popup_ahead(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<gpui::Div> {
        const QUIET: Duration = Duration::from_millis(400);
        let is_quiet = self.awake_until.is_some_and(|until| until.saturating_duration_since(Instant::now()) < AWAKE - QUIET);
        if !(self.needs_popup_ahead && is_quiet) {
            return None;
        }
        self.needs_popup_ahead = false;
        // GPUI draws no letters outside the window. The next frame is without the field, so it takes no clicks.
        Some(div().absolute().left_0().top_0().w(px(POPUP_WIDTH)).opacity(0.).debug_selector(|| "ahead".into()).child(new_field(window, cx)))
    }

    fn popup_event(&mut self, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event, composer::Event::Left) {
            return;
        }
        if matches!(event, composer::Event::Typed) {
            let Some((card, words)) = self.popup.as_ref().map(|popup| (popup.card.clone(), popup.composer.read(cx).draft(cx))) else { return };
            return self.keep_unsent(Field::Passage(&card), &words, cx);
        }
        let Some(popup) = self.popup.take() else { return };
        self.keep_unsent(Field::Passage(&popup.card), "", cx);
        window.focus(&self.focus, cx);
        cx.notify();
        if matches!(event, composer::Event::Close) {
            return self.resume_lightbox(window);
        }
        self.selection = None;
        self.clear_page_selection();
        self.content.picked = None;
        self.close_lightbox(window, cx);
        self.commit(&popup.card, Some(popup.passage), event, window, cx);
    }

    fn commit(&mut self, card: &str, passage: Option<Passage>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.index_of(card) else { return };
        match event {
            composer::Event::Ask(question) => self.ask(card, passage, question, None, window, cx),
            composer::Event::Reaction(key) => {
                let (anchor, selected_text) = self.anchor_for(card, &passage);
                self.add_reaction(card, anchor, selected_text, key, cx);
            }
            composer::Event::Quick(key, question) => self.ask(card, passage, question, Some(key), window, cx),
            // A note on a whole card stands beside it. Only a note on a passage can stay with its text.
            composer::Event::Note { text, is_placed } => self.add_note(card, passage.clone(), text, *is_placed || passage.is_none(), cx),
            _ => {}
        }
    }

    /// The field at the end of the current document in the reader.
    pub(super) fn reader_event(&mut self, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            composer::Event::Left => {}
            composer::Event::Typed => {
                let words = self.reader.composer.as_ref().map(|(composer, _)| composer.read(cx).draft(cx)).unwrap_or_default();
                self.keep_unsent(Field::Reader, &words, cx);
            }
            composer::Event::Close => window.focus(&self.focus, cx),
            _ => {
                if let Some((composer, _)) = &self.reader.composer {
                    composer.update(cx, |composer, cx| composer.clear(window, cx));
                }
                window.focus(&self.focus, cx);
                self.keep_unsent(Field::Reader, "", cx);
                let id = self.current.clone();
                self.commit(&id, None, event, window, cx);
            }
        }
    }

    /// Keeps the words in a field with the book, so that they are there again when the field is.
    fn keep_unsent(&mut self, field: Field, words: &str, cx: &mut Context<Self>) {
        if self.book.as_mut().is_some_and(|book| book.set_unsent(field, words)) {
            self.save_soon(false, cx);
        }
    }

    /// Shows the words that were not sent when the book was open the last time. Those about selected words come back with the next selection on their card.
    pub(super) fn show_unsent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        if let Some((composer, _)) = &self.reader.composer {
            composer.update(cx, |composer, cx| composer.go_on_with(book.unsent(Field::Reader), window, cx));
        }
        let below: Vec<String> = self.cards.iter().filter(|card| !book.unsent(Field::Below(&card.id)).is_empty()).map(|card| card.id.clone()).collect();
        for id in below {
            self.drawer(&id, window, cx).is_open = true;
        }
    }

    /// Lets go of empty fields below cards for which an agent has written something, so that they open with its words.
    pub(super) fn renew_drawers(&mut self, cx: &Context<Self>) {
        let Some(book) = &self.book else { return };
        self.drawers.retain(|id, drawer| book.unsent(Field::Below(id)).is_empty() || !drawer.composer.read(cx).draft(cx).is_empty());
    }

    /// Whether something is written below a card that was not sent.
    pub(super) fn has_draft(&self, id: &str, cx: &Context<Self>) -> bool {
        self.is_writing_on(id) || self.drawers.get(id).is_some_and(|drawer| !drawer.composer.read(cx).draft(cx).is_empty())
    }

    pub(super) fn open_drawer(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards[card].is_busy() {
            return;
        }
        if self.cards[card].is_collapsed {
            self.fold(card, super::fold::Scope::Card, cx);
        }
        self.engage(card, cx);
        let id = self.cards[card].id.clone();
        let drawer = self.drawer(&id, window, cx);
        drawer.is_open = true;
        let focus = drawer.composer.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// The field below a card, with the words that were not sent yet.
    fn drawer(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> &mut Drawer {
        let unsent = self.book.as_ref().map_or("", |book| book.unsent(Field::Below(id)));
        self.drawers.entry(id.to_string()).or_insert_with(|| {
            let composer = cx.new(|cx| Composer::new(4, window, cx));
            composer.update(cx, |composer, cx| composer.go_on_with(unsent, window, cx));
            let id = id.to_string();
            let events = cx.subscribe_in(&composer, window, move |canvas: &mut Canvas, _, event, window, cx| canvas.drawer_event(&id, event, window, cx));
            Drawer { composer, is_open: false, _events: events }
        })
    }

    fn drawer_event(&mut self, id: &str, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        let is_hovered = self.hovered.is_some_and(|card| self.cards[card].id == id);
        let Some(drawer) = self.drawers.get_mut(id) else { return };
        cx.notify();
        match event {
            composer::Event::Typed => {
                let words = drawer.composer.read(cx).draft(cx);
                self.keep_unsent(Field::Below(id), &words, cx);
            }
            composer::Event::Left => drawer.is_open = is_hovered || !drawer.composer.read(cx).draft(cx).is_empty(),
            composer::Event::Close => {
                drawer.is_open = false;
                window.focus(&self.focus, cx);
            }
            _ => {
                drawer.is_open = false;
                drawer.composer.update(cx, |composer, cx| composer.clear(window, cx));
                window.focus(&self.focus, cx);
                self.keep_unsent(Field::Below(id), "", cx);
                self.commit(id, None, event, window, cx);
            }
        }
    }

    /// Closes the empty field of a card that the pointer has left.
    pub(super) fn left_card(&mut self, card: usize, window: &Window, cx: &mut Context<Self>) {
        if let Some(drawer) = self.drawers.get_mut(&self.cards[card].id) {
            let composer = drawer.composer.read(cx);
            drawer.is_open &= !composer.draft(cx).is_empty() || composer.focus_handle(cx).contains_focused(window, cx);
        }
    }

    /// The space below a card that belongs to it, on the canvas.
    pub(super) fn below_card(&self, card: usize, cx: &Context<Self>) -> Option<Rect> {
        let frame = self.cards[card].live().frame();
        if self.cards[card].is_collapsed {
            return None;
        }
        Some(match self.drawers.get(&self.cards[card].id).filter(|drawer| drawer.is_open) {
            Some(drawer) => Rect { y: frame.bottom(), h: f32::from(drawer.composer.read(cx).height) / self.camera_of(card).scale + DRAWER_REACH, ..frame },
            None => Rect { x: frame.center().0 - HANDLE.0 / 2., y: frame.bottom(), w: HANDLE.0, h: HANDLE.1 },
        })
    }

    /// The fields and tabs that are on the screen now: those of cards on the canvas, and those of pinned windows.
    pub(super) fn fields(&mut self, window: &mut Window, cx: &mut Context<Self>) -> (Vec<AnyElement>, Vec<AnyElement>) {
        let (mut fields, mut pinned) = (vec![], vec![]);
        let visible = self.visible();
        let is_away = self.is_agent_away(cx);
        for index in 0..if self.reader.is_shown { 0 } else { self.cards.len() } {
            let is_hovered = self.hovered == Some(index) || self.is_keyed(index);
            let (card, camera) = (self.cards[index].live(), self.camera_of(index));
            let scale = camera.scale;
            let open = self.drawers.get(&card.id).filter(|drawer| drawer.is_open).map(|drawer| drawer.composer.clone());
            if (!is_hovered && open.is_none()) || card.is_docked || card.is_collapsed || card.is_busy() || (!card.is_window && !card.frame().grown(200.).intersects(&visible)) {
                continue;
            }
            let frame = card.frame();
            let field = match open {
                Some(composer) => {
                    composer.update(cx, |composer, cx| {
                        composer.scale = scale;
                        composer.set_hint(if is_away { "Questions are saved for the agent…" } else { HINT }, window, cx);
                    });
                    let at = camera.place(frame.x, frame.bottom() + 5.);
                    div().absolute().left(at.x).top(at.y).w(px(frame.w * scale)).child(composer).into_any_element()
                }
                None => {
                    let at = camera.place(frame.center().0 - HANDLE.0 / 2., frame.bottom());
                    self.handle(index, cx).left(at.x).top(at.y).into_any_element()
                }
            };
            if self.cards[index].pin.is_some() { &mut pinned } else { &mut fields }.push(field);
        }
        (fields, pinned)
    }

    fn handle(&self, card: usize, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = *cx.global::<Theme>();
        let scale = self.camera_of(card).scale;
        let has_draft = self.has_draft(&self.cards[card].id, cx);
        div()
            .id(("ask-or-note", card))
            .absolute()
            .w(px(HANDLE.0 * scale))
            .h(px(HANDLE.1 * scale))
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5. * scale))
            .bg(theme.card)
            .border(px(scale.max(0.5)))
            .border_t(px(0.))
            .border_color(theme.border)
            .rounded_b(px(10. * scale))
            .font_family(".SystemUIFont")
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(10.5 * scale))
            .text_color(theme.dim)
            .cursor_pointer()
            .hover(move |style| style.text_color(theme.heading))
            .tooltip(tip("Ask or note about this document"))
            .child(div().text_size(px(13. * scale)).text_color(theme.accent).child("+"))
            .child("Ask or note")
            .when(has_draft, |handle| handle.child(div().size(px(4. * scale)).rounded_full().bg(theme.accent)))
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.open_drawer(card, window, cx)))
    }

    /// Below the selected text, or above it when there is no room. It fades away with text that is scrolled out of sight.
    pub(super) fn popup_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        const GAP: f32 = 8.;
        const EDGE: f32 = 12.;
        let popup = self.popup.as_ref()?;
        let index = self.index_of(&popup.card)?;
        let card = &self.cards[index];
        let (place, clip) = match &popup.passage {
            Passage::Text(range) => {
                let view = self.text_view(index);
                (view.passage(range)?, view.clip)
            }
            Passage::Page(passage) => self.page_passage_place(index, passage)?,
            // The words move with their card. In the lightbox they stay where they are.
            Passage::Block { place, .. } if self.content.has_lightbox() => (*place, self.area),
            Passage::Block { .. } => (self.picked_words(cx.global::<Theme>())?.1, self.text_view(index).clip),
        };
        let is_shown = place.intersects(&clip.intersect(&self.area)) && (self.reader.is_shown || self.content.has_lightbox() || !card.is_collapsed);
        let can_ask = !card.is_busy();
        popup.composer.update(cx, |composer, cx| composer.set_can_ask(can_ask, window, cx));
        let height = popup.composer.read(cx).height.max(px(80.));
        let below = place.bottom() + px(GAP);
        let has_room = below + height + px(EDGE) <= self.area.bottom() || place.top() - self.area.top() < self.area.bottom() - place.bottom();
        let top = if has_room { below } else { place.top() - px(GAP) - height };
        let left = place.left().min(self.area.right() - px(POPUP_WIDTH + EDGE)).max(self.area.left() + px(EDGE));
        let top = top.min(self.area.bottom() - height - px(EDGE)).max(self.area.top() + px(EDGE));
        // On whole points it uses the letters that were drawn ahead.
        Some(div().absolute().left(left.round()).top(top.round()).w(px(POPUP_WIDTH)).shadow_lg().rounded(px(12.)).when(!is_shown, |field| field.invisible()).child(popup.composer.clone()).into_any_element())
    }
}
