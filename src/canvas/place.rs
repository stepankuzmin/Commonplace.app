//! Where a new card goes, and how cards make room for one that grows.

pub use crate::book::layout::{BETWEEN, Rect, is_above_or_below, place_child};

/// A card that takes up space in the canvas view.
pub struct Block {
    pub frame: Rect,
    /// How tall it was when all cards had their places. None if it has just come back with a version.
    pub was: Option<f32>,
    pub parent: Option<usize>,
    /// The person holds it now, so it stays.
    pub is_held: bool,
}

/// How far down each card has to go, so that cards that have grown do not reach the ones below them. A card takes its branch along.
/// Cards that the person has put on top of each other stay like that, and a smaller gap than usual stays as small.
pub fn make_room(blocks: &[Block]) -> Vec<f32> {
    let is_below = |card: usize, above: usize| std::iter::successors(blocks[card].parent, |parent| blocks[*parent].parent).take(blocks.len()).any(|parent| parent == above);
    let depth = |card: usize| std::iter::successors(blocks[card].parent, |parent| blocks[*parent].parent).take(blocks.len()).count();
    let mut order: Vec<(usize, usize)> = (0..blocks.len()).map(|card| (card, depth(card))).collect();
    // Only cards that come earlier can push a card, so each has its final place when the next one asks for it.
    order.sort_by(|(a, a_depth), (b, b_depth)| blocks[*a].frame.y.total_cmp(&blocks[*b].frame.y).then(a_depth.cmp(b_depth)));
    let mut down = vec![0f32; blocks.len()];
    for (at, (card, _)) in order.iter().enumerate() {
        let Block { frame, was, parent, is_held } = &blocks[*card];
        if *is_held {
            continue;
        }
        let mut by = parent.filter(|parent| blocks[*parent].frame.y <= frame.y).map_or(0., |parent| down[parent]);
        for (other, _) in &order[..at] {
            let above = &blocks[*other];
            let bottom = above.frame.bottom() + down[*other];
            if bottom + BETWEEN <= frame.y + by || !is_above_or_below(&above.frame, frame.x, frame.w) {
                continue;
            }
            let gap = match (above.was, was) {
                (Some(was), Some(_)) => frame.y - above.frame.y - was,
                (None, None) => continue,
                // Nobody has seen these two together yet.
                _ if is_below(*card, *other) || is_below(*other, *card) => continue,
                _ => BETWEEN,
            };
            if gap >= 0. {
                by = by.max(bottom + gap.min(BETWEEN) - frame.y);
            }
        }
        down[*card] = by;
    }
    down
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARENT: Rect = Rect { x: 0., y: 0., w: 480., h: 580. };
    const SIZE: (f32, f32) = (420., 460.);

    #[test]
    fn an_answer_about_a_passage_goes_beside_its_parent_and_a_followup_below() {
        assert_eq!(place_child(PARENT, false, &[], &[], SIZE), (550., 0.));
        assert_eq!(place_child(PARENT, true, &[], &[], SIZE), (0., 650.));
    }

    #[test]
    fn answers_stack_below_each_other() {
        let first = Rect { x: 550., y: 0., w: 420., h: 200. };
        assert_eq!(place_child(PARENT, false, &[first], &[], SIZE), (550., 230.));
    }

    #[test]
    fn a_new_card_moves_below_branches_in_its_way() {
        let below = [Rect { x: 0., y: 650., w: 700., h: 100. }, Rect { x: 0., y: 300., w: 700., h: 200. }];
        assert_eq!(place_child(PARENT, false, &[], &below, SIZE), (550., 780.));
    }

    #[test]
    fn a_new_card_keeps_its_distance_to_a_card_right_above_or_below() {
        let near = [Rect { x: 550., y: 470., w: 420., h: 100. }];
        assert_eq!(place_child(PARENT, false, &[], &near, SIZE), (550., 600.));
    }

    fn block(y: f32, h: f32, was: Option<f32>, parent: Option<usize>) -> Block {
        Block { frame: Rect { x: 0., y, w: 420., h }, was, parent, is_held: false }
    }

    #[test]
    fn a_card_that_grows_pushes_what_is_below_it() {
        // The first card has grown from 100 to 200. The last one is far enough away.
        let mut blocks = vec![block(0., 200., Some(100.), None), block(130., 100., Some(100.), None), block(260., 100., Some(100.), None), block(900., 100., Some(100.), None)];
        assert_eq!(make_room(&blocks), [0., 100., 100., 0.]);
        // A card beside them stays, and one that belongs to a card that moves comes along.
        blocks[2].frame.x = 500.;
        assert_eq!(make_room(&blocks), [0., 100., 0., 0.]);
        blocks[2].parent = Some(1);
        assert_eq!(make_room(&blocks), [0., 100., 100., 0.]);
        blocks[1].is_held = true;
        assert_eq!(make_room(&blocks), [0., 0., 0., 0.]);
    }

    #[test]
    fn cards_stay_as_close_as_the_person_put_them() {
        let blocks = [block(0., 200., Some(100.), None), block(50., 300., Some(300.), None), block(355., 100., Some(100.), None)];
        assert_eq!(make_room(&blocks), [0., 0., 0.], "one on top of the other, and one with a gap of 5");
        let blocks = [block(0., 200., Some(100.), None), block(105., 100., Some(100.), None)];
        assert_eq!(make_room(&blocks), [0., 100.]);
    }

    #[test]
    fn cards_that_come_back_with_a_version_find_room() {
        let back = [block(0., 100., Some(100.), None), block(500., 100., None, Some(0)), block(550., 100., Some(100.), None)];
        assert_eq!(make_room(&back), [0., 0., 80.]);
        assert_eq!(make_room(&[block(0., 100., None, None), block(50., 100., None, None)]), [0., 0.], "a canvas that opens stays as it was");
    }
}
