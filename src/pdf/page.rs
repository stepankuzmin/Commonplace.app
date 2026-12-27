//! One page and its places. A PDF counts from the bottom left and may be turned. The screen counts from the top left.

use serde_json::{Value, json};

pub type Point = [f64; 2];
/// The corners of an area on a page.
pub type Quad = [Point; 4];

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// Pages count from 1.
    pub number: u64,
    /// The visible part of the page: left, bottom, right and top.
    pub view: [f64; 4],
    /// How far the page is turned to the right: 0, 90, 180 or 270.
    pub turn: i64,
    /// How much larger a point of this page is than usual. Large plans need it.
    pub unit: f64,
}

impl Page {
    pub fn read(page: &Value) -> Option<Page> {
        let number = page["n"].as_f64().filter(|n| *n >= 1.)? as u64;
        let view: Vec<f64> = page["view"].as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        let view: [f64; 4] = view.try_into().ok()?;
        let turn = (page["rotate"].as_f64().unwrap_or(0.).round() as i64).rem_euclid(360);
        let unit = page["user_unit"].as_f64().filter(|unit| *unit > 0.).unwrap_or(1.);
        (view[2] > view[0] && view[3] > view[1] && turn % 90 == 0).then_some(Page { number, view, turn, unit })
    }

    /// What `read` reads.
    pub fn write(&self) -> Value {
        json!({ "n": self.number, "view": self.view, "rotate": self.turn, "user_unit": self.unit })
    }

    /// The width and the height as the page is seen.
    pub fn size(&self) -> (f64, f64) {
        let (w, h) = (self.view[2] - self.view[0], self.view[3] - self.view[1]);
        if self.turn % 180 == 0 { (w, h) } else { (h, w) }
    }

    /// A place in the PDF as it is seen, from the top left of the page.
    pub fn seen(&self, [x, y]: Point) -> Point {
        let [left, bottom, right, top] = self.view;
        match self.turn {
            90 => [y - bottom, x - left],
            180 => [right - x, y - bottom],
            270 => [top - y, right - x],
            _ => [x - left, top - y],
        }
    }

    /// The place in the PDF that is seen at a place.
    pub fn place(&self, [x, y]: Point) -> Point {
        let [left, bottom, right, top] = self.view;
        match self.turn {
            90 => [left + y, bottom + x],
            180 => [right - x, bottom + y],
            270 => [right - y, top - x],
            _ => [left + x, top - y],
        }
    }

    /// An area of the page as it is seen: left, top, right and bottom.
    pub fn seen_bounds(&self, [x0, y0, x1, y1]: [f64; 4]) -> [f64; 4] {
        around([[x0, y0], [x1, y1]].map(|point| self.seen(point))).expect("there are two points")
    }

    /// A share of the page as the model gives it, from the top left: x, y, width and height, each up to 1.
    pub fn share(&self, [x, y, w, h]: [f64; 4]) -> [f64; 4] {
        let (width, height) = self.size();
        let cut = |value: f64| value.clamp(0., 1.);
        let (right, bottom) = ((cut(x) + cut(w)).min(1.), (cut(y) + cut(h)).min(1.));
        around([[cut(x) * width, cut(y) * height], [right * width, bottom * height]].map(|point| self.place(point))).expect("there are two points")
    }

    /// The corners of an area that was drawn on the page as it is seen.
    pub fn quad(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Quad {
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|point| self.place(point))
    }

    /// Bounds with space around them, cut at the edges of the page. None if they are outside the page.
    pub fn widen(&self, [x0, y0, x1, y1]: [f64; 4], space: f64) -> Option<[f64; 4]> {
        let [left, bottom, right, top] = self.view;
        let wide = [left.max(x0 - space), bottom.max(y0 - space), right.min(x1 + space), top.min(y1 + space)];
        (wide[2] > wide[0] && wide[3] > wide[1]).then_some(wide)
    }
}

/// The smallest box around some points.
pub fn around(points: impl IntoIterator<Item = Point>) -> Option<[f64; 4]> {
    points.into_iter().fold(None, |bounds, [x, y]| {
        let [x0, y0, x1, y1] = bounds.unwrap_or([x, y, x, y]);
        Some([x.min(x0), y.min(y0), x.max(x1), y.max(y1)])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_page_finds_its_places_again() {
        for turn in [0, 90, 180, 270] {
            let page = Page { number: 1, view: [10., 20., 110., 220.], turn, unit: 1. };
            let (w, h) = page.size();
            assert_eq!((w, h), if turn % 180 == 0 { (100., 200.) } else { (200., 100.) });
            assert_eq!(page.place(page.seen([33., 44.])), [33., 44.]);
            assert_eq!(page.share([0., 0., 1., 1.]), page.view);
            let corner = page.seen(page.place([0., 0.]));
            assert_eq!(corner, [0., 0.]);
        }
        // The top left of the page that a person sees is another corner of the PDF for each turn.
        let corner = |turn| Page { number: 1, view: [0., 0., 100., 200.], turn, unit: 1. }.place([0., 0.]);
        assert_eq!([0, 90, 180, 270].map(corner), [[0., 200.], [0., 0.], [100., 0.], [100., 200.]]);
    }

    #[test]
    fn a_crop_has_space_around_it_and_stays_on_the_page() {
        let page = Page { number: 1, view: [0., 0., 100., 200.], turn: 0, unit: 1. };
        assert_eq!(page.widen([5., 50., 60., 195.], 12.), Some([0., 38., 72., 200.]));
        assert_eq!(page.widen([120., 0., 130., 10.], 12.), None);
    }
}
