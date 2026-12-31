//! Collapses branches that the person has read and left behind, if the settings ask for it.
//!
//! A branch collapses only when nothing in it waits to be read or is in use, and when the person has been busy elsewhere in the canvas view for a while.

use super::{CanvasView, Drag, card::Card, fold};
use crate::settings;
use gpui::{Context, Task, Window};
use serde_json::json;
use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const SWEEP: Duration = Duration::from_secs(5);
/// How long a card takes to reach its place in the stack.
pub(super) const SLIDE: Duration = Duration::from_millis(320);

#[derive(Default)]
pub(super) struct AutoCollapse {
    /// How long a branch may be left alone before it collapses. None collapses nothing.
    grace: Option<Duration>,
    /// The card that the person touched last.
    warm: String,
    /// Since when each branch beside the way to that card is left alone, by its first card.
    cold_since: HashMap<String, Instant>,
    /// Time away from the canvas view does not count.
    paused_at: Option<Instant>,
    sweeping: Option<Task<()>>,
}

impl AutoCollapse {
    fn now(&self) -> Instant {
        self.paused_at.unwrap_or_else(Instant::now)
    }

    /// As if everything had been left alone for longer.
    #[cfg(test)]
    pub fn age(&mut self, time: Duration) {
        self.cold_since.values_mut().for_each(|since| *since = since.checked_sub(time).expect("the Mac has been on for longer"));
    }

    /// Starts to count for branches that have just been left. Branches that were left before keep their time.
    fn retime(&mut self, branches: &[String], now: Instant) {
        let before = std::mem::take(&mut self.cold_since);
        self.cold_since = branches.iter().map(|id| (id.clone(), before.get(id).copied().unwrap_or(now))).collect();
    }

    fn set_paused(&mut self, is_paused: bool, now: Instant) {
        if is_paused {
            self.paused_at.get_or_insert(now);
        } else if let Some(paused_at) = self.paused_at.take() {
            self.cold_since.values_mut().for_each(|since| *since += now - paused_at);
        }
    }
}

/// The first cards of all branches beside the way from the start of the tree to `warm`.
fn side_branches(warm: usize, parents: &[Option<usize>], children: &[Vec<usize>], is_docked: impl Fn(usize) -> bool) -> Vec<usize> {
    let mut way = vec![warm];
    while let Some(parent) = parents[way[way.len() - 1]].filter(|parent| !way.contains(parent)) {
        way.push(parent);
    }
    way.iter().rev().flat_map(|card| &children[*card]).copied().filter(|child| !way.contains(child) && !is_docked(*child)).collect()
}

/// Whether anything in a branch must stay in sight.
fn is_busy(first: usize, children: &[Vec<usize>], is_docked: impl Fn(usize) -> bool, is_needed: impl Fn(usize) -> bool) -> bool {
    let mut pending = vec![first];
    while let Some(card) = pending.pop() {
        if is_docked(card) {
            continue;
        }
        if is_needed(card) {
            return true;
        }
        pending.extend(&children[card]);
    }
    false
}

impl CanvasView {
    /// Takes over the preference when a canvas opens and when the settings change.
    pub(super) fn read_auto_collapse(&mut self, cx: &mut Context<Self>) {
        let (is_on, seconds) = settings::auto_collapse(&self.store);
        let grace = is_on.then(|| Duration::from_secs(seconds.into()));
        let was_on = std::mem::replace(&mut self.auto_collapse.grace, grace).is_some();
        if grace.is_none() {
            self.auto_collapse.sweeping = None;
        } else if !was_on {
            // Nothing collapses before the person has had one whole wait to look around.
            self.auto_collapse.cold_since.clear();
            self.start_clocks(true);
            self.auto_collapse.sweeping = Some(cx.spawn(async move |canvas_view, cx| {
                loop {
                    cx.background_executor().timer(SWEEP).await;
                    if canvas_view.update(cx, |canvas_view, cx| canvas_view.sweep(cx)).is_err() {
                        return;
                    }
                }
            }));
        }
    }

    fn start_clocks(&mut self, counts_collapsed: bool) {
        let warm = self.index_of(&self.auto_collapse.warm).or_else(|| self.cards.iter().position(|card| card.is_root));
        let Some(warm) = warm else { return };
        self.auto_collapse.warm = self.cards[warm].id.clone();
        let known = &self.auto_collapse.cold_since;
        // A branch that the person collapsed has no clock of its own until it is touched.
        let branches = side_branches(warm, &self.parents, &self.children, |card| self.cards[card].is_docked).into_iter();
        let branches = branches.filter(|card| counts_collapsed || known.contains_key(&self.cards[*card].id) || !self.cards[*card].is_collapsed);
        let branches: Vec<String> = branches.map(|card| self.cards[card].id.clone()).collect();
        let now = self.auto_collapse.now();
        self.auto_collapse.retime(&branches, now);
    }

    /// The person clicked a card, scrolled it, selected in it or opened it. Moving the pointer over it is not enough.
    pub(super) fn engage(&mut self, card: usize, cx: &mut Context<Self>) {
        self.cards[card].slide = None;
        let id = self.cards[card].id.clone();
        if let Some(canvas) = &mut self.canvas
            && canvas.document(&id).is_some_and(|document| document.needs_reading())
        {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |time| time.as_millis() as u64);
            canvas.set_extension(&id, "attention", json!({ "seen_at": now }));
            self.save_soon(false, cx);
        }
        self.warm(id);
    }

    /// The branches beside the way to this card are the ones that are left alone from now on.
    pub(super) fn warm(&mut self, id: String) {
        self.auto_collapse.warm = id;
        self.start_clocks(true);
    }

    /// Stops the clocks while the person is in another app or in the reader.
    pub(super) fn pause_auto_collapse(&mut self, window: &Window) {
        // Scripts play in a window behind the others.
        let is_away = !window.is_window_active() && cfg!(not(feature = "bench"));
        self.auto_collapse.set_paused(self.reader.is_shown || is_away, Instant::now());
    }

    fn sweep(&mut self, cx: &mut Context<Self>) {
        let Some(grace) = self.auto_collapse.grace else { return };
        if self.auto_collapse.paused_at.is_some() || !matches!(self.drag, Drag::None) || self.setup.is_open() {
            return;
        }
        self.start_clocks(false);
        let is_docked = |card: usize| self.cards[card].is_docked;
        let is_needed = |card: usize| {
            let shown = &self.cards[card];
            let document = self.canvas.as_ref().and_then(|canvas| canvas.document(&shown.id));
            document.is_none_or(|document| document.needs_reading() || document.is_pending) || shown.pin.is_some() || self.hovered == Some(card) || self.has_draft(&shown.id)
        };
        let is_due = |card: &usize| {
            let since = self.auto_collapse.cold_since.get(&self.cards[*card].id);
            !self.cards[*card].is_collapsed && since.is_some_and(|since| since.elapsed() >= grace) && !is_busy(*card, &self.children, is_docked, is_needed)
        };
        let ids: Vec<usize> = self.auto_collapse.cold_since.keys().filter_map(|id| self.index_of(id)).filter(is_due).collect();
        for card in ids {
            self.fold_with_a_slide(card, cx);
            self.auto_collapse.cold_since.remove(&self.cards[card].id);
        }
    }

    fn fold_with_a_slide(&mut self, card: usize, cx: &mut Context<Self>) {
        let before: Vec<(usize, f32, f32)> = self.branch(card).into_iter().map(|card| (card, self.cards[card].x, self.cards[card].y)).collect();
        let Some(canvas) = &mut self.canvas else { return };
        fold::set_collapsed(canvas, &self.cards[card].id, fold::Scope::Branch, true);
        self.show_collapsed();
        if !cx.reduce_motion() {
            for (card, x, y) in before {
                let Card { x: to_x, y: to_y, .. } = self.cards[card];
                self.cards[card].slide = Some((x - to_x, y - to_y, Instant::now()));
            }
            self.cards_move_for(SLIDE);
        }
        self.save_soon(false, cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0 has the branches 1 and 2, 1 has 3 and 4, and 2 has 5. 6 is a note on 0 that has no card.
    fn tree() -> (Vec<Option<usize>>, Vec<Vec<usize>>) {
        let parents = vec![None, Some(0), Some(0), Some(1), Some(1), Some(2), Some(0)];
        let children = (0..parents.len()).map(|card| (0..parents.len()).filter(|child| parents[*child] == Some(card)).collect()).collect();
        (parents, children)
    }

    #[test]
    fn only_branches_beside_the_way_to_the_last_card_can_collapse() {
        let (parents, children) = tree();
        let branches = |warm| side_branches(warm, &parents, &children, |card| card == 6);
        assert_eq!(branches(3), [2, 4]);
        assert_eq!(branches(0), [1, 2]);
        assert_eq!(branches(2), [1, 5]);
    }

    #[test]
    fn one_card_in_use_keeps_the_whole_branch_open() {
        let (_, children) = tree();
        assert!(is_busy(1, &children, |_| false, |card| card == 4));
        assert!(!is_busy(1, &children, |_| false, |card| card == 5));
        assert!(!is_busy(0, &children, |card| card == 6, |card| card == 6), "a docked note keeps nothing open");
    }

    #[test]
    fn a_branch_keeps_its_time_and_time_away_does_not_count() {
        let (start, second) = (Instant::now(), Duration::from_secs(1));
        let mut collapse = AutoCollapse::default();
        collapse.retime(&["a".into(), "b".into()], start);
        collapse.retime(&["b".into(), "c".into()], start + 10 * second);
        assert_eq!((collapse.cold_since.len(), collapse.cold_since["b"], collapse.cold_since["c"]), (2, start, start + 10 * second));
        collapse.set_paused(true, start + 20 * second);
        collapse.set_paused(true, start + 30 * second);
        collapse.set_paused(false, start + 60 * second);
        assert_eq!(collapse.cold_since["b"], start + 40 * second);
    }
}
