//! Turns a note into the question it asks. If there is no answer, the note is there again.

use super::{CanvasView, card::Card};
use crate::book::{Document, ids};
use gpui::{Context, Window};
use std::sync::Arc;

impl CanvasView {
    /// Asks what a note says, or `text` if an agent wants to ask something else. Returns whether the note can be a question.
    pub(super) fn turn_into_question(&mut self, card: usize, text: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let id = self.cards[card].id.clone();
        let Some(canvas) = self.canvas.as_mut().filter(|canvas| canvas.can_become_question(&id)) else { return false };
        let Some(before) = canvas.documents.get(&id).cloned() else { return false };
        let question = text.unwrap_or(&before.markdown).trim().to_string();
        let place = self.parents[card].filter(|_| before.is_docked()).map(|parent| self.place_child(parent, before.origin["anchor"].is_null()));
        let Some(canvas) = &mut self.canvas else { return false };
        canvas.turn_into_question(&id, &question, place, &ids::now());
        // The note comes back with the words that were asked.
        let mut note = Arc::unwrap_or_clone(before);
        if text.is_some() {
            note.markdown = question;
        }
        self.conversions.insert(id.clone(), note);
        self.show_again(&id, cx);
        self.start_answer(&id, cx);
        self.open_beside(&id, window, cx);
        true
    }

    /// Puts the note back in place of its question.
    pub(super) fn restore_note(&mut self, id: &str, note: Document, cx: &mut Context<Self>) {
        let Some(canvas) = &mut self.canvas else { return };
        canvas.documents.insert(id.to_string(), Arc::new(note));
        self.show_again(id, cx);
        self.prune_trail(cx);
        self.show_toast("Couldn't get an answer. Your note is back.", cx);
    }

    /// Makes the card of a document anew, because the document has become something else.
    pub(super) fn show_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let system = self.system(cx);
        let (Some(index), Some((canvas, document))) = (self.index_of(id), self.canvas.as_ref().and_then(|canvas| Some((canvas, canvas.document(id)?)))) else { return };
        let mut card = Card::new(canvas, document, &self.loads, &system);
        // A note that was in the margin gets a place that is free.
        card.settled = if self.cards[index].is_docked { Some(card.open_height()) } else { self.cards[index].settled };
        card.find_anchor(document, self.parents[index].map(|parent| &*self.cards[parent].parsed));
        for stack in [&mut self.order, &mut self.pins] {
            stack.retain(|other| *other != index);
        }
        if !card.is_docked {
            self.order.push(index);
        }
        if card.pin.is_some() {
            self.pins.push(index);
        }
        self.layouts.remove(id);
        self.cards[index] = card;
        self.save_soon(false, cx);
        cx.notify();
    }
}
