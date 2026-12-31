//! Where the canvas view is on the screen. A point of the canvas view is shown at `point * scale + (x, y)`.

pub use crate::book::layout::Rect;
use gpui::{Bounds, Pixels, Point, bounds, point, px, size};

pub const MIN_SCALE: f32 = 0.15;
pub const MAX_SCALE: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

impl Camera {
    pub fn to_canvas_view(self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.x) / self.scale, (y - self.y) / self.scale)
    }

    /// Where a point of the canvas view is in the window.
    pub fn place(self, x: f32, y: f32) -> Point<Pixels> {
        point(px(x * self.scale + self.x), px(y * self.scale + self.y))
    }

    pub fn place_rect(self, rect: Rect) -> Bounds<Pixels> {
        bounds(self.place(rect.x, rect.y), size(px(rect.w * self.scale), px(rect.h * self.scale)))
    }

    /// Changes the scale and keeps the canvas view point under (`x`, `y`) where it is.
    pub fn zoom_at(&mut self, x: f32, y: f32, factor: f32) {
        let under = self.to_canvas_view(x, y);
        self.scale = (self.scale * factor).clamp(MIN_SCALE, MAX_SCALE);
        (self.x, self.y) = (x - under.0 * self.scale, y - under.1 * self.scale);
    }

    /// Shows all of `content` in a view of `w` by `h`.
    pub fn framing(content: Rect, w: f32, h: f32) -> Camera {
        const PADDING: f32 = 100.;
        let scale = ((w - PADDING) / content.w).min((h - PADDING) / content.h).min(1.2).clamp(MIN_SCALE, MAX_SCALE);
        Self::centered(content, w, h, scale)
    }

    pub(super) fn minimap(content: Rect, w: f32, h: f32) -> Camera {
        Self::centered(content, w, h, (w / content.w).min(h / content.h))
    }

    fn centered(content: Rect, w: f32, h: f32, scale: f32) -> Camera {
        let (x, y) = content.center();
        Camera { x: w / 2. - x * scale, y: h / 2. - y * scale, scale }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_keeps_the_point_under_the_pointer() {
        let mut camera = Camera { x: 12., y: -8., scale: 0.7 };
        let before = camera.to_canvas_view(300., 200.);
        camera.zoom_at(300., 200., 1.8);
        let after = camera.to_canvas_view(300., 200.);
        assert!((before.0 - after.0).abs() < 0.001 && (before.1 - after.1).abs() < 0.001);
        assert!((camera.scale - 1.26).abs() < 0.001);
    }

    #[test]
    fn zoom_stops_at_the_limits_without_moving_the_canvas_view() {
        let mut camera = Camera { x: 40., y: 30., scale: MAX_SCALE };
        camera.zoom_at(300., 200., 2.);
        assert_eq!((camera.scale, (camera.x * 10.).round(), (camera.y * 10.).round()), (MAX_SCALE, 400., 300.));
    }

    #[test]
    fn framing_centers_the_content_and_never_zooms_past_the_limit() {
        let camera = Camera::framing(Rect { x: 100., y: 100., w: 50., h: 50. }, 1000., 800.);
        assert_eq!((camera.scale, camera.x + 125. * 1.2, camera.y + 125. * 1.2), (1.2, 500., 400.));
    }
}

#[test]
fn minimap_fits_a_distant_card_and_the_visible_area_at_the_same_scale() {
    let card = Rect { x: -3000., y: 0., w: 600., h: 400. };
    let visible = Rect { x: 0., y: -200., w: 1000., h: 800. };
    let map = Camera::minimap(card.union(&visible), 200., 100.);
    assert_eq!(map.place_rect(card), bounds(point(px(0.), px(40.)), size(px(30.), px(20.))));
    assert_eq!(map.place_rect(visible), bounds(point(px(150.), px(30.)), size(px(50.), px(40.))));
}
