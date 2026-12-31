//! Removes a branch, and brings it back until its message goes away.

use super::{CanvasView, Drag, answers::Running, card::Card};
use crate::{ai::Part, book::{Canvas, Document, ids}, settings::access::{Access, Kind}};
use gpui::{Context, Window};
use std::{collections::{HashMap, HashSet}, sync::Arc, time::Duration};

const UNDO: Duration = Duration::from_secs(6);

/// A branch that was removed a moment ago, with the places it was at.
pub(super) struct Removal {
    cards: Vec<(usize, Card)>,
    documents: Vec<(usize, Arc<Document>)>,
    current: String,
    /// The starting document of the branch.
    root: String,
    /// Answers of a provider keep arriving, and wait here. An agent writes its answers into `documents`.
    pub(super) running: HashMap<String, Running>,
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

impl CanvasView {
    pub(super) fn remove_branch(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.canvas.as_ref().map(|canvas| canvas.root_id.clone()).filter(|root| *root != self.cards[card].id) else { return };
        // Undo brings back what was still being written too.
        self.keep_note(window, cx);
        self.drop_toast(true);
        self.finish_removal(cx);
        let (id, parent) = (self.cards[card].id.clone(), self.cards[card].parent.clone());
        let mut gone = self.branch(card);
        gone.sort();
        let ids: Vec<String> = gone.iter().map(|card| self.cards[*card].id.clone()).collect();
        let Some(Ok(documents)) = self.canvas.as_mut().map(|canvas| canvas.take(&ids)) else { return };
        let current = self.current.clone();
        let removal = Removal {
            root: id,
            documents,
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

    /// Takes cards off the canvas view. `gone` is in ascending order.
    pub(super) fn take_cards(&mut self, gone: &[usize]) -> Vec<(usize, Card)> {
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
        self.around.clear();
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
        let (Some(removal), Some(canvas)) = (self.removal.take(), &mut self.canvas) else { return };
        let ids: Vec<String> = removal.documents.iter().map(|(_, document)| document.id.clone()).collect();
        canvas.put_back(removal.documents);
        let places: Vec<usize> = removal.cards.iter().map(|(at, _)| *at).collect();
        let stay: Vec<Option<usize>> = (0..self.cards.len() + places.len()).filter(|at| !places.contains(at)).map(Some).collect();
        self.move_indices(&stay);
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
        // An agent may have written here in the meantime, and a layout that was not done when the branch went away was given up.
        ids.iter().for_each(|id| self.sync_card(id, cx));
        self.show_agent_work(cx);
        // An answer may have asked for the web in the meantime, or the person may have allowed it for all.
        if Access::of(cx).allows(Kind::Search) {
            self.go_on_with_web(cx);
        }
        ids.iter().for_each(|id| self.show_wish(id, cx));
        // The answer above the branch may have come while it was away.
        self.ask_ready(cx);
        if self.current != removal.current && self.index_of(&removal.current).is_some() {
            self.set_current(&removal.current, window, cx);
            if self.reader.is_shown {
                self.open_in_reader(&removal.current, window, cx);
            }
        }
        self.tell_about_wishes(cx);
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Works on the whole canvas, with a branch that can still come back.
    pub(super) fn with_removed(&mut self, work: impl FnOnce(&mut Canvas)) {
        if let Some(mut canvas) = self.lend_canvas() {
            work(&mut canvas);
            self.take_canvas_back(canvas);
        }
    }

    /// Gives the whole canvas to an agent for a moment. A branch that can still come back is in it, because its answers must not get lost.
    pub(super) fn lend_canvas(&mut self) -> Option<Canvas> {
        self.note_live();
        if let (Some(removal), Some(canvas)) = (&mut self.removal, &mut self.canvas) {
            canvas.put_back(std::mem::take(&mut removal.documents));
        }
        self.canvas.take()
    }

    /// Writes into the canvas what only the window knows.
    pub(super) fn note_live(&mut self) {
        let (heights, busy) = (self.cards.iter().map(|card| (card.id.clone(), card.open_height())).collect(), self.busy_cards());
        let answering = self.running.keys().cloned().collect();
        if let Some(canvas) = &mut self.canvas {
            (canvas.live.heights, canvas.live.busy, canvas.live.answering) = (heights, busy, answering);
        }
    }

    /// The cards that the person writes in or holds now. An agent must not change them.
    fn busy_cards(&self) -> HashSet<String> {
        let held = if let Drag::Cards { origins, .. } = &self.drag { origins.iter().map(|(card, ..)| *card).collect() } else { vec![] };
        let corner = if let Drag::Corner { card, .. } | Drag::Window { card, .. } = &self.drag { Some(*card) } else { None };
        let held = held.into_iter().chain(corner).map(|card| self.cards[card].id.clone());
        held.chain(self.card_in_writing()).chain(self.renaming.as_ref().map(|renaming| renaming.card().to_string())).collect()
    }

    pub(super) fn take_canvas_back(&mut self, mut canvas: Canvas) {
        if let Some(removal) = &mut self.removal {
            // What the agent added below the branch goes with it.
            let mut gone = vec![removal.root.clone()];
            let mut next = 0;
            while let Some(id) = gone.get(next) {
                gone.extend(canvas.children(id).map(|child| child.id.clone()).collect::<Vec<_>>());
                next += 1;
            }
            removal.documents = canvas.take(&gone).expect("the starting document cannot be removed");
        }
        self.canvas = Some(canvas);
    }

    /// The branch is gone for good, and so are the files that only it needed.
    pub(super) fn finish_removal(&mut self, cx: &mut Context<Self>) {
        let (Some(mut removal), Some(canvas)) = (self.removal.take(), &mut self.canvas) else { return };
        removal.running.values().for_each(Running::stop);
        let ids: Vec<String> = removal.documents.iter().map(|(_, document)| document.id.clone()).collect();
        // Pictures that only an earlier state of a card had go too.
        removal.documents.extend(canvas.forget_deleted(&removal.documents, &ids::now()));
        let orphaned = canvas.orphaned_assets(&removal.documents);
        self.delete_assets(&orphaned);
        if let Some(canvas) = &mut self.canvas {
            canvas.forget_gone(&ids);
            canvas.forget_words(&ids);
        }
        self.tell_agent_removed(&ids, cx);
        self.save_soon(false, cx);
        // Later, because this may run while another message takes the place of this one, or before the person leaves the canvas.
        let canvas_view = cx.entity();
        cx.defer(move |cx| canvas_view.update(cx, |canvas_view, cx| canvas_view.tell_about_wishes(cx)));
    }

    /// A file that cannot be deleted only takes up space.
    pub(super) fn delete_assets(&self, names: &[String]) {
        let Some(canvas) = &self.canvas else { return };
        for name in names {
            let _ = self.store.delete_asset(&canvas.id, name);
        }
    }
}

#[test]
fn what_stays_moves_together() {
    assert_eq!(closed_up(5, &[1, 3]), [Some(0), None, Some(1), None, Some(2)]);
}
