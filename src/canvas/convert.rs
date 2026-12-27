//! Turns a note into the question it asks. If there is no answer, the note is there again.

use super::{Canvas, card::Card};
use crate::hole::{Node, ids};
use gpui::{Context, Window};
use std::sync::Arc;

impl Canvas {
    /// Asks what a note says, or `text` if the person has changed it. Returns whether the note can be a question.
    pub(super) fn turn_into_question(&mut self, card: usize, text: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let id = self.cards[card].id.clone();
        let Some(hole) = self.hole.as_mut().filter(|hole| hole.can_become_question(&id)) else { return false };
        let Some(before) = hole.nodes.get(&id).cloned() else { return false };
        let question = text.unwrap_or(&before.markdown).trim().to_string();
        let place = self.parents[card].filter(|_| before.is_docked()).map(|parent| self.place_child(parent, before.origin["anchor"].is_null()));
        let Some(hole) = &mut self.hole else { return false };
        hole.turn_into_question(&id, &question, place, &ids::now());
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
        let Some(hole) = &mut self.hole else { return };
        hole.nodes.insert(id.to_string(), Arc::new(note));
        self.show_again(id, cx);
        self.prune_trail(cx);
        self.show_toast("Couldn't get an answer — that ask was undone.", cx);
    }

    /// Makes the card of a node anew, because the node has become something else.
    pub(super) fn show_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let system = self.system(cx);
        let (Some(index), Some(node)) = (self.index_of(id), self.hole.as_ref().and_then(|hole| hole.node(id))) else { return };
        let mut card = Card::new(node, node.id == self.hole.as_ref().map_or("", |hole| &hole.root_id), &system);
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
