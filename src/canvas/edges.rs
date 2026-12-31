//! The curves between a card and the cards that branched from it.

use super::camera::Rect;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Edge {
    pub start: (f32, f32),
    pub start_control: (f32, f32),
    pub end_control: (f32, f32),
    pub end: (f32, f32),
    /// Whether it leaves from the exact text the branch was asked about.
    pub is_anchored: bool,
}

/// The sides an edge leaves from and arrives at, chosen by where the child is.
pub fn sides(parent: &Rect, child: &Rect) -> (Side, Side) {
    let ((px, py), (cx, cy)) = (parent.center(), child.center());
    let (dx, dy) = (cx - px, cy - py);
    let across = dx / ((parent.w + child.w) / 2. + 1.);
    let down = dy / ((parent.h + child.h) / 2. + 1.);
    match (across.abs() >= down.abs(), dx >= 0., dy >= 0.) {
        (true, true, _) => (Side::Right, Side::Left),
        (true, false, _) => (Side::Left, Side::Right),
        (false, _, true) => (Side::Bottom, Side::Top),
        (false, _, false) => (Side::Top, Side::Bottom),
    }
}

/// `mark` is the middle of the highlighted text in the canvas view, already kept inside the visible part of the card.
pub fn route(parent: &Rect, child: &Rect, mark: Option<(f32, f32)>, is_followup: bool) -> Edge {
    let (from, to) = sides(parent, child);
    let (cx, cy) = parent.center();
    let y = mark.map(|m| m.1).or(is_followup.then(|| parent.bottom() - 22.)).unwrap_or(cy);
    let x = mark.map_or(cx, |m| m.0);
    let start = match from {
        Side::Right => (parent.right(), y),
        Side::Left => (parent.x, y),
        Side::Bottom => (x, parent.bottom()),
        Side::Top => (x, parent.y),
    };
    let end = match to {
        Side::Left => (child.x, child.center().1),
        Side::Right => (child.right(), child.center().1),
        Side::Top => (child.center().0, child.y),
        Side::Bottom => (child.center().0, child.bottom()),
    };
    let is_sideways = matches!(from, Side::Left | Side::Right);
    let reach = (if is_sideways { (end.0 - start.0).abs() } else { (end.1 - start.1).abs() } / 2.).max(40.);
    let toward = |point: (f32, f32), side: Side| match side {
        Side::Right => (point.0 + reach, point.1),
        Side::Left => (point.0 - reach, point.1),
        Side::Bottom => (point.0, point.1 + reach),
        Side::Top => (point.0, point.1 - reach),
    };
    Edge { start, start_control: toward(start, from), end_control: toward(end, to), end, is_anchored: mark.is_some() }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PARENT: Rect = Rect { x: 0., y: 0., w: 400., h: 300. };

    #[test]
    fn a_child_on_the_right_is_joined_from_its_highlighted_text() {
        let edge = route(&PARENT, &Rect { x: 500., y: 0., w: 400., h: 200. }, Some((120., 80.)), false);
        assert_eq!((edge.start, edge.start_control), ((400., 80.), (450., 80.)));
        assert_eq!((edge.end_control, edge.end, edge.is_anchored), ((450., 100.), (500., 100.), true));
    }

    #[test]
    fn a_child_below_is_joined_through_the_bottom() {
        let edge = route(&PARENT, &Rect { x: 0., y: 370., w: 400., h: 200. }, None, true);
        assert_eq!((edge.start, edge.end, edge.is_anchored), ((200., 300.), (200., 370.), false));
        assert_eq!(edge.start_control, (200., 340.));
    }

    #[test]
    fn a_follow_up_dragged_to_the_side_leaves_near_the_bottom() {
        assert_eq!(route(&PARENT, &Rect { x: -900., y: 0., w: 400., h: 300. }, None, true).start, (0., 278.));
    }
}
