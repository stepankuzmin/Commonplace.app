//! Carries a card past the edge of the window. While a dragged card is at the edge, the canvas view moves under it.

use super::{CanvasView, Drag, camera::Rect};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

/// The canvas view moves when the pointer is this close to the edge, in points of the window at every zoom.
const BAND: f32 = 16.;
/// Points per second at the edge and beyond it.
const FASTEST: f32 = 400.;
/// The canvas view must not jump after a frame that took long.
const LONGEST_STEP: Duration = Duration::from_millis(64);

/// How fast the view moves along one axis. When both edges are near, the nearer one counts.
fn speed(at: f32, from: f32, to: f32) -> f32 {
    let (near, far) = (at - from, to - at);
    let ramp = |inside: f32| FASTEST * ((BAND - inside) / BAND).clamp(0., 1.);
    if near < BAND && near <= far { -ramp(near) } else { ramp(far) }
}

fn velocity(x: f32, y: f32, area: Rect) -> (f32, f32) {
    if area.w <= 0. || area.h <= 0. { (0., 0.) } else { (speed(x, area.x, area.right()), speed(y, area.y, area.bottom())) }
}

impl CanvasView {
    /// Moves the canvas view under a card that is dragged to the edge. Returns whether it moves.
    pub(super) fn step_edge_scroll(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let is_dragged = match self.drag {
            Drag::Cards { has_moved, .. } => has_moved,
            Drag::Corner { card, has_moved, .. } => has_moved && self.cards[card].pin.is_none(),
            _ => false,
        };
        let at = window.mouse_position();
        let (dx, dy) = if is_dragged { velocity(at.x.into(), at.y.into(), self.clear_area()) } else { (0., 0.) };
        if (dx, dy) == (0., 0.) {
            self.edge_scrolled_at = None;
            return false;
        }
        let now = Instant::now();
        let time = self.edge_scrolled_at.replace(now).map_or(Duration::ZERO, |last| now - last).min(LONGEST_STEP).as_secs_f32();
        self.glide = None;
        (self.camera.x, self.camera.y) = (self.camera.x - dx * time, self.camera.y - dy * time);
        self.drag_to(at, window, cx);
        self.save_soon(true, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_view_moves_faster_the_closer_the_pointer_is_to_the_edge() {
        let area = Rect { x: 0., y: 40., w: 1000., h: 700. };
        assert_eq!(velocity(500., 400., area), (0., 0.));
        assert_eq!(velocity(16., 400., area), (0., 0.));
        assert_eq!(velocity(8., 400., area), (-200., 0.));
        assert_eq!(velocity(1000., 740., area), (400., 400.));
        assert_eq!(velocity(-90., 10., area), (-400., -400.));
        assert_eq!(velocity(4., 5., Rect { x: 0., y: 0., w: 12., h: 10. }).0, -300., "the nearer of two close edges counts");
    }
}
