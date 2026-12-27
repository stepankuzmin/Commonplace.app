//! Where a person asks: a field at the selected text, and a field below each card.

use super::{Canvas, content, camera::Rect};
use crate::{
    composer::{self, Composer, HINT},
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Bounds, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use std::ops::Range;

/// The field at the selected text.
pub(super) struct Popup {
    composer: Entity<Composer>,
    card: String,
    passage: Range<usize>,
    /// The words of a diagram or a page the question is about instead: their block, the words and where they are in the window.
    visual: Option<(String, String, Bounds<Pixels>)>,
    _events: Subscription,
}

impl Popup {
    pub fn is_on(&self, card: &str) -> bool {
        self.card == card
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
const HANDLE: (f32, f32) = (104., 24.);
/// The space around the field in which it still belongs to the card.
const DRAWER_REACH: f32 = 26.;

impl Canvas {
    /// Opens the field at the selection, if there is one.
    pub(super) fn open_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(selection) = self.selection.as_ref() else { return };
        let card = &self.cards[selection.card];
        if card.document.text[selection.range.clone()].trim().is_empty() {
            return;
        }
        let composer = cx.new(|cx| Composer::new(5, window, cx));
        composer.update(cx, |composer, _| composer.selection = true);
        window.focus(&composer.focus_handle(cx), cx);
        let events = cx.subscribe_in(&composer, window, |canvas, _, event, window, cx| canvas.popup_event(event, window, cx));
        self.popup = Some(Popup { composer, card: card.id.clone(), passage: selection.range.clone(), visual: None, _events: events });
        cx.notify();
    }

    /// Opens the field at words that were selected in a diagram or a page. They can only be asked about.
    pub(super) fn open_visual_popup(&mut self, card: &str, block: &str, text: String, place: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let composer = cx.new(|cx| Composer::new(5, window, cx));
        composer.update(cx, |composer, _| (composer.selection, composer.can_note) = (true, false));
        window.focus(&composer.focus_handle(cx), cx);
        let events = cx.subscribe_in(&composer, window, |canvas, _, event, window, cx| canvas.popup_event(event, window, cx));
        self.popup = Some(Popup { composer, card: card.to_string(), passage: 0..0, visual: Some((block.to_string(), text, place)), _events: events });
        cx.notify();
    }

    fn popup_event(&mut self, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(event, composer::Event::Left) {
            return;
        }
        let Some(popup) = self.popup.take() else { return };
        window.focus(&self.focus, cx);
        cx.notify();
        if matches!(event, composer::Event::Close) {
            return self.resume_lightbox(window);
        }
        self.selection = None;
        self.content.picked = None;
        if let Some((block, text, _)) = popup.visual {
            self.close_lightbox(window, cx);
            let anchor = content::block_anchor(&block, &text);
            return match (self.index_of(&popup.card), event) {
                (Some(card), composer::Event::Ask(question)) => self.ask_with_anchor(card, anchor, text, false, question, None, window, cx),
                (Some(card), composer::Event::Quick(key, question)) => self.ask_with_anchor(card, anchor, text, false, question, Some(key), window, cx),
                _ => {}
            };
        }
        self.commit(&popup.card, Some(popup.passage), event, window, cx);
    }

    fn commit(&mut self, card: &str, passage: Option<Range<usize>>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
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
            composer::Event::Close => window.focus(&self.focus, cx),
            _ => {
                if let Some((composer, _)) = &self.reader.composer {
                    composer.update(cx, |composer, cx| composer.clear(window, cx));
                }
                window.focus(&self.focus, cx);
                let id = self.current.clone();
                self.commit(&id, None, event, window, cx);
            }
        }
    }

    /// Whether something is written below a card that was not sent.
    pub(super) fn has_draft(&self, id: &str, cx: &Context<Self>) -> bool {
        self.drawers.get(id).is_some_and(|drawer| !drawer.composer.read(cx).draft(cx).is_empty())
    }

    pub(super) fn open_drawer(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.engage(card, cx);
        let id = self.cards[card].id.clone();
        let drawer = self.drawers.entry(id.clone()).or_insert_with(|| {
            let composer = cx.new(|cx| Composer::new(4, window, cx));
            let events = cx.subscribe_in(&composer, window, move |canvas: &mut Canvas, _, event, window, cx| canvas.drawer_event(&id, event, window, cx));
            Drawer { composer, is_open: true, _events: events }
        });
        drawer.is_open = true;
        let field = drawer.composer.clone();
        self.engage(card, cx);
        window.focus(&field.focus_handle(cx), cx);
        cx.notify();
    }

    fn drawer_event(&mut self, id: &str, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        let is_hovered = self.hovered.is_some_and(|card| self.cards[card].id == id);
        let Some(drawer) = self.drawers.get_mut(id) else { return };
        cx.notify();
        match event {
            composer::Event::Left => drawer.is_open = is_hovered || !drawer.composer.read(cx).draft(cx).is_empty(),
            composer::Event::Close => {
                drawer.is_open = false;
                window.focus(&self.focus, cx);
            }
            _ => {
                drawer.is_open = false;
                drawer.composer.update(cx, |composer, cx| composer.clear(window, cx));
                window.focus(&self.focus, cx);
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
            let is_hovered = self.hovered == Some(index);
            let (card, camera) = (self.cards[index].live(), self.camera_of(index));
            let scale = camera.scale;
            let open = self.drawers.get(&card.id).filter(|drawer| drawer.is_open).map(|drawer| drawer.composer.clone());
            if (!is_hovered && open.is_none()) || card.is_docked || card.is_collapsed || card.is_pending || (!card.is_window && !card.frame().grown(200.).intersects(&visible)) {
                continue;
            }
            let frame = card.frame();
            let field = match open {
                Some(composer) => {
                    composer.update(cx, |composer, cx| {
                        composer.scale = scale;
                        composer.set_hint(if is_away { "Asks are saved for the agent…" } else { HINT }, window, cx);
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
            .id("ask-or-note")
            .role(gpui::Role::Button)
            .aria_label("Ask or note about this document")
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
        let view = self.text_view(index);
        let place = match &popup.visual {
            // The words move with their card. In the lightbox they stay where they are.
            Some((.., place)) if self.content.has_lightbox() => *place,
            Some(_) => self.picked_words(cx.global::<Theme>())?.1,
            None => view.passage(&popup.passage)?,
        };
        let is_shown = self.content.has_lightbox() || place.intersects(&view.clip.intersect(&self.area)) && (self.reader.is_shown || !card.is_collapsed);
        let can_ask = !card.is_pending;
        popup.composer.update(cx, |composer, cx| composer.set_can_ask(can_ask, window, cx));
        let height = popup.composer.read(cx).height.max(px(80.));
        let below = place.bottom() + px(GAP);
        let has_room = below + height + px(EDGE) <= self.area.bottom() || place.top() - self.area.top() < self.area.bottom() - place.bottom();
        let top = if has_room { below } else { place.top() - px(GAP) - height };
        let left = place.left().min(self.area.right() - px(POPUP_WIDTH + EDGE)).max(self.area.left() + px(EDGE));
        let top = top.min(self.area.bottom() - height - px(EDGE)).max(self.area.top() + px(EDGE));
        Some(div().absolute().left(left).top(top).w(px(POPUP_WIDTH)).shadow_lg().rounded(px(12.)).when(!is_shown, |field| field.invisible()).child(popup.composer.clone()).into_any_element())
    }
}
