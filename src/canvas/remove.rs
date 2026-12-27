//! Removes a branch, and brings it back until its message goes away.

use super::{Canvas, Drag, answers::Running, card::Card};
use crate::{ai::Part, hole::Node};
use gpui::{Context, Window};
use std::{collections::HashMap, sync::Arc, time::Duration};

const UNDO: Duration = Duration::from_secs(6);

/// A branch that was removed a moment ago, with the places it was at.
pub(super) struct Removal {
    cards: Vec<(usize, Card)>,
    nodes: Vec<(usize, Arc<Node>)>,
    current: String,
    /// Its answers keep arriving, and wait here.
    running: HashMap<String, Running>,
    parts: Vec<(String, Part)>,
}

impl Removal {
    /// Keeps a part of an answer of the removed branch.
    pub fn keep(&mut self, id: &str, part: Part) {
        if self.running.contains_key(id) {
            self.parts.push((id.to_string(), part));
        }
    }
}

/// Where each of `count` things is after those at `gone` were taken out.
fn closed_up(count: usize, gone: &[usize]) -> Vec<Option<usize>> {
    let mut next = 0..;
    (0..count).map(|at| if gone.contains(&at) { None } else { next.next() }).collect()
}

impl Canvas {
    pub(super) fn remove_branch(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.hole.as_ref().map(|hole| hole.root_id.clone()).filter(|root| *root != self.cards[card].id) else { return };
        self.drop_toast(true);
        self.finish_removal();
        let parent = self.cards[card].parent.clone();
        let mut gone = self.branch(card);
        gone.sort();
        let ids: Vec<String> = gone.iter().map(|card| self.cards[*card].id.clone()).collect();
        let Some(Ok(nodes)) = self.hole.as_mut().map(|hole| hole.take(&ids)) else { return };
        self.tell_agent_removed(&ids, cx);
        let current = self.current.clone();
        let removal = Removal {
            nodes,
            running: ids.iter().filter_map(|id| self.running.remove_entry(id)).collect(),
            cards: self.take_cards(&gone),
            parts: vec![],
            current,
        };
        self.removal = Some(removal);
        self.show_toast_until("Branch removed", "Undo", UNDO, Self::undo_removal, Self::finish_removal, cx);
        if ids.contains(&self.current) {
            let next = parent.filter(|parent| self.index_of(parent).is_some()).unwrap_or(root);
            self.set_current(&next, window, cx);
            if self.reader.is_shown {
                self.open_in_reader(&next, window, cx);
            }
        }
        self.prune_trail(cx);
        self.save_soon(false, cx);
    }

    /// Takes cards off the canvas. `gone` is in ascending order.
    fn take_cards(&mut self, gone: &[usize]) -> Vec<(usize, Card)> {
        self.move_indices(&closed_up(self.cards.len(), gone));
        let mut cards: Vec<(usize, Card)> = gone.iter().rev().map(|at| (*at, self.cards.remove(*at))).collect();
        cards.reverse();
        for (_, card) in &cards {
            self.layouts.remove(&card.id);
            if self.popup.as_ref().is_some_and(|popup| popup.is_on(&card.id)) {
                self.popup = None;
            }
        }
        self.link_cards();
        cards
    }

    /// Gives everything that points to a card the new place of that card.
    fn move_indices(&mut self, to: &[Option<usize>]) {
        for stack in [&mut self.order, &mut self.pins] {
            *stack = stack.iter().filter_map(|card| to[*card]).collect();
        }
        self.hovered = self.hovered.and_then(|card| to[card]);
        self.flash = self.flash.and_then(|(card, at)| Some((to[card]?, at)));
        (self.pointed, self.reaction_tip, self.flight) = (None, None, None);
        self.reader.mark = self.reader.mark.and_then(|card| to[card]);
        self.selection = self.selection.take().and_then(|selection| Some(super::Selection { card: to[selection.card]?, ..selection }));
        self.drag = Drag::None;
        self.scroll.end();
    }

    /// Finds the parent and the children of every card.
    pub(super) fn link_cards(&mut self) {
        let index: HashMap<&str, usize> = self.cards.iter().enumerate().map(|(i, card)| (card.id.as_str(), i)).collect();
        self.parents = self.cards.iter().map(|card| card.parent.as_deref().and_then(|parent| index.get(parent).copied())).collect();
        self.children = vec![vec![]; self.cards.len()];
        for (child, parent) in self.parents.iter().enumerate() {
            if let Some(parent) = parent {
                self.children[*parent].push(child);
            }
        }
    }

    pub(super) fn undo_removal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(removal), Some(hole)) = (self.removal.take(), &mut self.hole) else { return };
        hole.put_back(removal.nodes);
        let places: Vec<usize> = removal.cards.iter().map(|(at, _)| *at).collect();
        let stay: Vec<Option<usize>> = (0..self.cards.len() + places.len()).filter(|at| !places.contains(at)).map(Some).collect();
        self.move_indices(&stay);
        let ids: Vec<String> = removal.cards.iter().map(|(_, card)| card.id.clone()).collect();
        for (at, card) in removal.cards {
            if !card.is_docked {
                self.order.push(at);
            }
            if card.pin.is_some() {
                self.pins.push(at);
            }
            self.cards.insert(at, card);
        }
        self.link_cards();
        self.running.extend(removal.running);
        for (id, part) in removal.parts {
            self.receive(&id, part, cx);
        }
        // A layout that was not done when the branch went away was given up.
        ids.iter().for_each(|id| self.lay_out_soon(id, cx));
        // The agent was told that its questions are gone, so it gets them again.
        for id in &ids {
            if !self.running.contains_key(id) && self.index_of(id).is_some_and(|card| self.cards[card].is_pending) {
                self.ask_agent(id, cx);
            }
        }
        if self.current != removal.current && self.index_of(&removal.current).is_some() {
            self.set_current(&removal.current, window, cx);
            if self.reader.is_shown {
                self.open_in_reader(&removal.current, window, cx);
            }
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    /// The branch is gone for good, and so are the files that only it needed.
    pub(super) fn finish_removal(&mut self) {
        let (Some(removal), Some(hole)) = (self.removal.take(), &self.hole) else { return };
        removal.running.values().for_each(Running::stop);
        for (_, node) in &removal.nodes {
            self.drawers.remove(&node.id);
        }
        self.delete_assets(&hole.orphaned_assets(&removal.nodes));
    }

    /// A file that cannot be deleted only takes up space.
    pub(super) fn delete_assets(&self, names: &[String]) {
        let Some(hole) = &self.hole else { return };
        for name in names {
            let _ = self.store.delete_asset(&hole.id, name);
        }
    }
}

#[test]
fn what_stays_moves_together() {
    assert_eq!(closed_up(5, &[1, 3]), [Some(0), None, Some(1), None, Some(2)]);
}
