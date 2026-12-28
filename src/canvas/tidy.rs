//! Puts all cards in order: answers about a passage beside their source, and follow-ups below it.

use super::{
    Canvas,
    camera::Rect,
    card::Card,
    place::{BETWEEN, FROM_PARENT},
};
use crate::book::Update;
use gpui::Context;

/// Moves every card below `root` to its place, and returns which cards these are. Other cards stay where they are.
fn arrange(root: usize, frames: &mut [Rect], children: &[Vec<usize>], is_followup: &[bool]) -> Vec<usize> {
    /// Places a card with everything below it and returns the space they take. `placed` gets the cards one branch after another.
    fn place(card: usize, x: f32, y: f32, frames: &mut [Rect], children: &[Vec<usize>], is_followup: &[bool], placed: &mut Vec<usize>) -> Rect {
        placed.push(card);
        (frames[card].x, frames[card].y) = (x, y);
        let own = frames[card];
        let (mut all, mut beside) = (own, None::<Rect>);
        let mut next = own.y;
        for &child in children[card].iter().filter(|child| !is_followup[**child]) {
            let branch = place(child, own.right() + FROM_PARENT, next, frames, children, is_followup, placed);
            beside = Some(beside.map_or(branch, |beside| beside.union(&branch)));
            all = all.union(&branch);
            next = branch.bottom() + BETWEEN;
        }
        let mut next = own.bottom() + FROM_PARENT;
        for &child in children[card].iter().filter(|child| is_followup[**child]) {
            let first = placed.len();
            let mut branch = place(child, own.x, next, frames, children, is_followup, placed);
            // A wide branch below would run into the ones beside the card, so it goes under all of them.
            if let Some(beside) = beside.filter(|beside| beside.intersects(&branch)) {
                let down = beside.bottom() + BETWEEN - branch.y;
                placed[first..].iter().for_each(|moved| frames[*moved].y += down);
                branch.y += down;
            }
            all = all.union(&branch);
            next = branch.bottom() + BETWEEN;
        }
        all
    }
    let mut placed = vec![];
    place(root, 0., 0., frames, children, is_followup, &mut placed);
    placed
}

impl Canvas {
    pub(super) fn tidy(&mut self, is_instant: bool, cx: &mut Context<Self>) {
        let Some(root) = self.cards.iter().position(|card| card.is_root) else { return };
        let Some(book) = &mut self.book else { return };
        // A stack that opens later must not take the cards back to where they were before.
        super::fold::forget_stacks(book);
        let mut frames: Vec<Rect> = self.cards.iter().map(Card::frame).collect();
        let is_followup: Vec<bool> = self.cards.iter().map(|card| card.is_followup).collect();
        let children: Vec<Vec<usize>> = self.children.iter().map(|children| children.iter().copied().filter(|child| !self.cards[*child].is_docked).collect()).collect();
        for card in arrange(root, &mut frames, &children, &is_followup) {
            let (x, y) = (frames[card].x, frames[card].y);
            (self.cards[card].x, self.cards[card].y) = (x, y);
            book.update(&self.cards[card].id, Update { position: Some((x.into(), y.into())), ..Default::default() });
        }
        self.save_soon(false, cx);
        self.show_all(is_instant, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // The expected places come from running the original's tidy.js on this tree.
    #[test]
    fn every_card_goes_where_the_original_puts_it() {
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
