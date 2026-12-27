//! A text on the screen, in a card or in the reader. Both are painted, selected and asked about in the same way.

use crate::text::layout::TextLayout;
use gpui::{Bounds, Pixels, Point, bounds, point, px, size};
use std::ops::Range;

pub(super) struct TextView<'a> {
    pub layout: &'a TextLayout,
    /// How far each code block or table is scrolled sideways.
    pub shifts: &'a [f32],
    /// Where the text starts in the window.
    pub origin: Point<Pixels>,
    pub scale: f32,
    /// The part of the window in which the text can be seen.
    pub clip: Bounds<Pixels>,
}

impl TextView<'_> {
    /// A point of the window in the text.
    pub fn to_text(&self, at: Point<Pixels>) -> (f32, f32) {
        (f32::from(at.x - self.origin.x) / self.scale, f32::from(at.y - self.origin.y) / self.scale)
    }

    /// The space a passage takes up in the window.
    pub fn passage(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let (x, y, w, h) = self.layout.area(range)?;
        Some(bounds(self.origin + point(px(x * self.scale), px(y * self.scale)), size(px(w * self.scale), px(h * self.scale))))
    }

    /// Whether a point of the window is on a passage.
    pub fn is_on(&self, range: &Range<usize>, at: Point<Pixels>) -> bool {
        let (x, y) = self.to_text(at);
        self.layout.is_on(range, x, y, self.shifts)
    }

    pub fn link_at(&self, at: Point<Pixels>) -> Option<&str> {
        let (x, y) = self.to_text(at);
        self.layout.link_at(x, y, self.shifts).filter(|link| link.contains(':'))
    }

    /// The code block or table under a point that is wider than the text.
    pub fn wide_at(&self, at: Point<Pixels>) -> Option<usize> {
        let (_, y) = self.to_text(at);
        self.layout.wides.iter().position(|wide| wide.overflow > 0. && y >= wide.y && y < wide.y + wide.height)
    }
}
