//! Where a new card goes. The original's rules, from its src/core/layout.js.

use super::camera::Rect;

pub(super) const FROM_PARENT: f32 = 70.;
pub(super) const BETWEEN: f32 = 30.;

/// Finds a place for a card: beside its parent if it is about a passage, or below it if it follows up on the whole document.
/// `same` are the branches of the parent on that side, and `others` are its remaining branches.
pub fn place_child(parent: Rect, is_followup: bool, same: &[Rect], others: &[Rect], (w, h): (f32, f32)) -> (f32, f32) {
    let (x, mut y) = if is_followup { (parent.x, parent.bottom() + FROM_PARENT) } else { (parent.right() + FROM_PARENT, parent.y) };
    for branch in same {
        y = y.max(branch.bottom() + BETWEEN);
    }
    let mut others = others.to_vec();
    others.sort_by(|a, b| a.y.total_cmp(&b.y).then(a.x.total_cmp(&b.x)));
    // Every step moves the card below another branch, so each branch can move it only once.
    while let Some(other) = others.iter().find(|other| other.intersects(&Rect { x, y, w, h })) {
        y = other.bottom() + BETWEEN;
    }
    (x, y)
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
}
