//! Where a new card goes. The original's rules, from its src/core/layout.js.

use super::camera::Rect;

const FROM_PARENT: f32 = 70.;
const BETWEEN: f32 = 30.;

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

#[test]
fn tidy_moves_the_entire_followup_below_an_overlapping_side_branch() {
    let mut frames = vec![Rect { x: 10., y: 20., w: 480., h: 580. }; 5];
    frames[1].h = 800.;
    let tree = [vec![1, 2], vec![], vec![3], vec![], vec![]];
    tidy(0, &mut frames, &tree, &[false, false, true, false, false]);
    let points: Vec<_> = frames.iter().map(|r| (r.x, r.y)).collect();
    assert_eq!(points, [(0.,0.), (550.,0.), (0.,830.), (550.,830.), (10.,20.)]);
}

/// Only the tree rooted at the document moves. The walk records each subtree
/// consecutively so that a collision moves its descendants by the same amount.
fn tidy(root: usize, frames: &mut [Rect], children: &[Vec<usize>], followup: &[bool]) -> Vec<usize> {
    fn place(i: usize, frames: &mut [Rect], children: &[Vec<usize>], followup: &[bool], visited: &mut Vec<usize>) -> Rect {
        visited.push(i);
        let parent = frames[i];
        let mut bounds = parent;
        let mut side: Option<Rect> = None;
        for below in [false, true] {
            let mut y = if below { parent.bottom() + FROM_PARENT } else { parent.y };
            for &child in children[i].iter().filter(|&&c| followup[c] == below) {
                frames[child].x = if below { parent.x } else { parent.right() + FROM_PARENT };
                frames[child].y = y;
                let start = visited.len();
                let mut branch = place(child, frames, children, followup, visited);
                if !below {
                    side = Some(side.map_or(branch, |s| s.union(&branch)));
                } else if let Some(other) = side.filter(|s| s.intersects(&branch)) {
                    let shift = other.bottom() + BETWEEN - branch.y;
                    for &index in &visited[start..] {
                        frames[index].y += shift;
                    }
                    branch.y += shift;
                }
                bounds = bounds.union(&branch);
                y = branch.bottom() + BETWEEN;
            }
        }
        bounds
    }
    frames[root].x = 0.;
    frames[root].y = 0.;
    let mut visited = vec![];
    place(root, frames, children, followup, &mut visited);
    visited
}

impl super::Canvas {
    pub(super) fn tidy(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(root) = self.cards.iter().position(|card| card.is_root) else { return };
        let Some(hole) = &mut self.hole else { return };
        let mut frames: Vec<_> = self.cards.iter().map(|card| card.frame()).collect();
        let followup: Vec<_> = self.cards.iter().map(|card| card.is_followup).collect();
        let children: Vec<_> = self.children.iter().map(|kids| kids.iter().copied().filter(|&i| !self.cards[i].is_docked).collect()).collect();
        for node in hole.nodes.values_mut() {
            if node.extension("canvas")["collapse_stack"]["version"] == 1 {
                std::sync::Arc::make_mut(node).extensions["canvas"].as_object_mut().unwrap().shift_remove("collapse_stack");
            }
        }
        for i in tidy(root, &mut frames, &children, &followup) {
            let card = &mut self.cards[i];
            (card.x, card.y) = (frames[i].x, frames[i].y);
            hole.update(&card.id, super::Update { position: Some((card.x.into(), card.y.into())), ..Default::default() });
        }
        self.glide = None;
        let before = self.camera;
        self.frame_all();
        if !cx.reduce_motion() {
            self.glide = Some((before, self.camera, std::time::Instant::now()));
            self.camera = before;
        }
        self.has_moved_view = true;
        self.save_soon(false, cx);
        cx.notify();
    }
}
