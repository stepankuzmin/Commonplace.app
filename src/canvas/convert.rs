//! Turns a note into the question it asks. If there is no answer, the note is there again.

use super::{Canvas, card::Card};
use crate::book::{Node, ids};
use gpui::{Context, Window};
use std::sync::Arc;

impl Canvas {
    /// Asks what a note says, or `text` if the person has changed it. Returns whether the note can be a question.
    pub(super) fn turn_into_question(&mut self, card: usize, text: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let id = self.cards[card].id.clone();
        let Some(book) = self.book.as_mut().filter(|book| book.can_become_question(&id)) else { return false };
        let Some(before) = book.nodes.get(&id).cloned() else { return false };
        let question = text.unwrap_or(&before.markdown).trim().to_string();
        let place = self.parents[card].filter(|_| before.is_docked()).map(|parent| self.place_child(parent, before.origin["anchor"].is_null()));
        let Some(book) = &mut self.book else { return false };
        book.turn_into_question(&id, &question, place, &ids::now());
        // The words of the note come back as the person last wrote them.
        let mut note = Arc::unwrap_or_clone(before);
        note.markdown = question;
        self.conversions.insert(id.clone(), note);
        self.show_again(&id, cx);
        self.start_answer(&id, cx);
        self.open_beside(&id, window, cx);
        true
    }

    /// Puts the note back in place of its question.
    pub(super) fn restore_note(&mut self, id: &str, note: Node, cx: &mut Context<Self>) {
        let Some(book) = &mut self.book else { return };
        book.nodes.insert(id.to_string(), Arc::new(note));
        self.show_again(id, cx);
        self.prune_trail(cx);
        self.show_toast("Couldn't get an answer. Your note is back.", cx);
    }

    /// Makes the card of a node anew, because the node has become something else.
    pub(super) fn show_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let system = self.system(cx);
        let (Some(index), Some((book, node))) = (self.index_of(id), self.book.as_ref().and_then(|book| Some((book, book.node(id)?)))) else { return };
        let mut card = Card::new(book, node, &system);
        // A note that was in the margin gets a place that is free.
        card.settled = if self.cards[index].is_docked { Some(card.open_height()) } else { self.cards[index].settled };
        card.find_anchor(node, self.parents[index].map(|parent| &*self.cards[parent].document));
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
