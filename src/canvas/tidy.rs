//! Puts all cards in order: answers about a passage beside their source, and follow-ups below it.

use super::{
    CanvasView,
    camera::Rect,
    card::Card,
};
use crate::book::{Update, fold::forget_stacks, layout::arrange};
use gpui::Context;

impl CanvasView {
    pub(super) fn tidy(&mut self, is_instant: bool, cx: &mut Context<Self>) {
        let Some(root) = self.cards.iter().position(|card| card.is_root) else { return };
        let Some(canvas) = &mut self.canvas else { return };
        // A stack that opens later must not take the cards back to where they were before.
        forget_stacks(canvas);
        let mut frames: Vec<Rect> = self.cards.iter().map(Card::frame).collect();
        let is_followup: Vec<bool> = self.cards.iter().map(|card| card.is_followup).collect();
        let children: Vec<Vec<usize>> = self.children.iter().map(|children| children.iter().copied().filter(|child| !self.cards[*child].is_docked).collect()).collect();
        for card in arrange(root, &mut frames, &children, &is_followup) {
            let (x, y) = (frames[card].x, frames[card].y);
            (self.cards[card].x, self.cards[card].y) = (x, y);
            canvas.update(&self.cards[card].id, Update { position: Some((x.into(), y.into())), ..Default::default() });
        }
        self.save_soon(false, cx);
        self.show_all(is_instant, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_goes_to_its_place() {
        let parents = [None, Some(0), Some(0), Some(0), Some(1), Some(1), Some(0), Some(3), Some(6), Some(2)];
        let is_followup = [false, false, false, true, false, true, true, false, false, false];
        let sizes = [(480., 580.), (420., 300.), (420., 120.), (700., 200.), (420., 460.), (420., 90.), (420., 460.), (300., 250.), (420., 36.), (420., 800.), (400., 180.)];
        let mut frames: Vec<Rect> = sizes.iter().map(|(w, h)| Rect { x: 7., y: 3., w: *w, h: *h }).collect();
        let children: Vec<Vec<usize>> = (0..sizes.len()).map(|card| (0..parents.len()).filter(|child| parents[*child] == Some(card)).collect()).collect();
        let is_followup: Vec<bool> = is_followup.into_iter().chain([false]).collect();
        assert_eq!(arrange(0, &mut frames, &children, &is_followup).len(), 10);
        let places: Vec<(f32, f32)> = frames.iter().map(|frame| (frame.x, frame.y)).collect();
        let expected = [(0., 0.), (550., 0.), (550., 490.), (0., 1320.), (1040., 0.), (550., 370.), (0., 1600.), (770., 1320.), (490., 1600.), (1040., 490.), (7., 3.)];
        assert_eq!(places, expected, "the last card is a note of its own and stays");
    }
}
