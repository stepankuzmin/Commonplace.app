//! Where a person asks: a field at the selected text, and a field at the end of a document in the reader.

use super::{
    CanvasView,
    pdf::{PagePassage, Surface},
    wake::AWAKE,
};
use crate::{
    book::versions::Field,
    composer::{self, Composer, HINT},
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Div, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Styled, Subscription, Window, div, point, prelude::FluentBuilder, px,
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

const POPUP_WIDTH: f32 = 372.;
/// The field in which a person asks about selected text.
fn new_field(window: &mut Window, cx: &mut Context<CanvasView>) -> Entity<Composer> {
    let field = cx.new(|cx| Composer::new(5, window, cx));
    field.update(cx, |field, _| field.selection = true);
    field
}

/// A field that floats over the canvas view or a text: at selected words, and in the place of a new card.
pub(super) fn floating(field: &Entity<Composer>, at: Point<Pixels>, width: f32, scale: f32) -> Div {
    div().absolute().left(at.x).top(at.y).w(px(width * scale)).shadow_lg().rounded(px(12. * scale)).child(field.clone())
}

impl CanvasView {
    /// What every empty field for a question or a note says.
    pub(super) fn field_hint(&self, cx: &Context<Self>) -> &'static str {
        if self.is_agent_away(cx) { "Ask or note. The agent answers when it is back…" } else { HINT }
    }

    /// Opens the field at the selection, if there is one.
    pub(super) fn open_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.as_ref() else { return };
        let card = &self.cards[selection.card];
        if card.parsed.text[selection.range.clone()].trim().is_empty() {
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
        let unsent = self.canvas.as_ref().map(|canvas| canvas.unsent(Field::Passage(&card)).to_string()).unwrap_or_default();
        composer.update(cx, |composer, cx| {
            composer.can_note = !matches!(passage, Passage::Block { .. });
            composer.go_on_with(&unsent, window, cx);
        });
        window.focus(&composer.focus_handle(cx), cx);
        let events = cx.subscribe_in(&composer, window, |canvas_view, _, event, window, cx| canvas_view.popup_event(event, window, cx));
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
                let (anchor, selected_text) = passage.as_ref().map(|p| self.anchor_for(card, p)).unwrap_or_default();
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

    /// Keeps the words in a field with the canvas, so that they are there again when the field is.
    pub(super) fn keep_unsent(&mut self, field: Field, words: &str, cx: &mut Context<Self>) {
        if self.canvas.as_mut().is_some_and(|canvas| canvas.set_unsent(field, words)) {
            self.save_soon(false, cx);
        }
    }

    /// Shows the words that were not sent when the canvas was open the last time. Those about selected words come back with the next selection on their card, and those of a branch with the next branch from it.
    pub(super) fn show_unsent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(canvas) = &self.canvas else { return };
        if let Some((composer, _)) = &self.reader.composer {
            composer.update(cx, |composer, cx| composer.go_on_with(canvas.unsent(Field::Reader), window, cx));
        }
    }

    /// Whether a card is being changed, or a branch from it has words that were not sent.
    pub(super) fn has_draft(&self, id: &str) -> bool {
        self.is_writing_on(id) || self.canvas.as_ref().is_some_and(|canvas| !canvas.unsent(Field::Below(id)).is_empty())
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
        let (can_ask, hint) = (!card.is_busy(), self.field_hint(cx));
        popup.composer.update(cx, |composer, cx| composer.set_can_ask(can_ask, hint, window, cx));
        let height = popup.composer.read(cx).height.max(px(80.));
        let below = place.bottom() + px(GAP);
        let has_room = below + height + px(EDGE) <= self.area.bottom() || place.top() - self.area.top() < self.area.bottom() - place.bottom();
        let top = if has_room { below } else { place.top() - px(GAP) - height };
        let left = place.left().min(self.area.right() - px(POPUP_WIDTH + EDGE)).max(self.area.left() + px(EDGE));
        let top = top.min(self.area.bottom() - height - px(EDGE)).max(self.area.top() + px(EDGE));
        // On whole points it uses the letters that were drawn ahead.
        Some(floating(&popup.composer, point(left.round(), top.round()), POPUP_WIDTH, 1.).when(!is_shown, |field| field.invisible()).into_any_element())
    }
}
