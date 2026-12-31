//! Decides what a scroll moves. The start of a gesture decides, and the choice holds until it ends.

use std::time::{Duration, Instant};

/// A scroll without a phase, such as a wheel or the glide after a swipe, ends after this pause.
const PAUSE: Duration = Duration::from_millis(180);

#[derive(Clone, PartialEq, Debug)]
pub enum Target<Card> {
    CanvasView,
    Card(Card),
}

#[derive(Debug)]
pub struct Scroll<Card> {
    target: Option<Target<Card>>,
    last: Option<Instant>,
    is_touching: bool,
}

impl<Card> Default for Scroll<Card> {
    fn default() -> Self {
        Self { target: None, last: None, is_touching: false }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    /// Fingers touched the trackpad.
    Started,
    Moved,
    /// Fingers left the trackpad. The canvas view may still glide.
    Ended,
}

impl<Card: Clone> Scroll<Card> {
    /// Returns what this event moves. `under` finds the card under the pointer.
    pub fn target(&mut self, phase: Phase, now: Instant, under: impl FnOnce() -> Option<Card>) -> Target<Card> {
        let has_paused = self.last.is_none_or(|last| now - last > PAUSE);
        // Fingers that rest on the trackpad are still in the same gesture, however long they rest.
        let starts = phase == Phase::Started || (has_paused && !self.is_touching);
        self.last = Some(now);
        match phase {
            Phase::Started => self.is_touching = true,
            Phase::Ended => self.is_touching = false,
            Phase::Moved => {}
        }
        if starts || self.target.is_none() {
            self.target = Some(under().map_or(Target::CanvasView, Target::Card));
        }
        self.target.clone().expect("a target was just chosen")
    }

    /// The next scroll chooses again, for example after a pinch.
    pub fn end(&mut self) {
        self.target = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Instant {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *START.get_or_init(Instant::now) + Duration::from_millis(ms)
    }

    #[test]
    fn a_swipe_that_starts_on_a_card_stays_with_it_through_the_glide() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.target(Phase::Started, at(0), || Some(1)), Target::Card(1));
        assert_eq!(scroll.target(Phase::Moved, at(900), || None), Target::Card(1), "resting fingers keep the card");
        assert_eq!(scroll.target(Phase::Ended, at(910), || None), Target::Card(1));
        assert_eq!(scroll.target(Phase::Moved, at(930), || Some(2)), Target::Card(1), "the glide keeps the card");
        assert_eq!(scroll.target(Phase::Moved, at(1200), || Some(2)), Target::Card(2), "a pause ends it");
    }

    #[test]
    fn a_pan_that_starts_in_empty_canvas_view_passes_over_cards() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.target(Phase::Moved, at(0), || None::<i32>), Target::CanvasView);
        assert_eq!(scroll.target(Phase::Moved, at(170), || Some(1)), Target::CanvasView);
        assert_eq!(scroll.target(Phase::Started, at(200), || Some(1)), Target::Card(1), "touching again starts over");
    }
}
