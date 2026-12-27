//! Where the pages of a PDF stand and how far they are scrolled and zoomed, on a card or in the reader. The numbers are the original's.

use super::page::{Page, Point};
use serde_json::{Value, json};

/// The space around the pages: beside them, above the first, below the last and between them.
const BESIDE: f64 = 12.;
const ABOVE: f64 = 10.;
const BELOW: f64 = 18.;
const BETWEEN: f64 = 18.;
/// The width of a page in the reader at 100 %.
const READER_WIDTH: f64 = 642.;
const ZOOM: (f64, f64) = (0.5, 8.);

/// Where a page stands: left, top, width and height, before scrolling.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where a person was in a PDF. It is the same line of the same page at any size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub page: u64,
    /// How far into the page, as a share of its height.
    offset: f64,
    left: f64,
    zoom: f64,
}

impl Place {
    pub fn read(place: &Value) -> Option<Place> {
        let share = |name: &str| place[name].as_f64().unwrap_or(0.).clamp(0., 1.);
        let page = place["page"].as_f64().filter(|page| *page >= 1.)?;
        Some(Place { page: page as u64, offset: share("offset"), left: share("left"), zoom: place["zoom"].as_f64().filter(|zoom| *zoom != 0.).unwrap_or(1.).clamp(ZOOM.0, ZOOM.1) })
    }

    pub fn write(&self) -> Value {
        json!({ "page": self.page, "offset": self.offset, "left": self.left, "zoom": self.zoom })
    }
}

pub struct View {
    pub pages: Vec<Page>,
    pub frames: Vec<Frame>,
    is_reader: bool,
    /// The size of the part that can be seen.
    pub size: (f64, f64),
    /// The size of all pages with the space around them.
    whole: (f64, f64),
    pub zoom: f64,
    pub scroll: (f64, f64),
    /// The place to open at, while the size is not known yet.
    waiting: Option<Place>,
}

impl View {
    pub fn new(pages: Vec<Page>, is_reader: bool, place: Option<Place>) -> View {
        View { pages, frames: vec![], is_reader, size: (0., 0.), whole: (0., 0.), zoom: place.map_or(1., |place| place.zoom), scroll: (0., 0.), waiting: place }
    }

    /// How large a point of a page is.
    pub fn scale(&self, page: &Page) -> f64 {
        let width = (self.size.0 - 28.).max(240.);
        let width = if self.is_reader { width.min(READER_WIDTH) } else { width };
        (width / page.size().0).min(1.5) * self.zoom
    }

    fn lay_out(&mut self) {
        let sizes: Vec<(f64, f64)> = self.pages.iter().map(|page| (page.size(), self.scale(page))).map(|((w, h), scale)| (w * scale, h * scale)).collect();
        let widest = sizes.iter().fold(0., |widest: f64, (w, _)| widest.max(*w));
        let width = self.size.0.max(widest + 2. * BESIDE);
        let mut y = ABOVE;
        self.frames = sizes.iter().map(|(w, h)| {
            let frame = Frame { x: (width - w) / 2., y, w: *w, h: *h };
            y += h + BETWEEN;
            frame
        }).collect();
        self.whole = (width, y - BETWEEN + BELOW);
    }

    /// Gives the view another size. The person stays at the same line.
    pub fn resize(&mut self, size: (f64, f64)) {
        if self.size == size || size.0 <= 0. || size.1 <= 0. {
            return;
        }
        let place = self.waiting.take().or_else(|| (self.size.1 > 0.).then(|| self.place()).flatten());
        self.size = size;
        self.lay_out();
        if let Some(place) = place {
            self.go_to(&place);
        }
        self.scroll_by(0., 0.);
    }

    /// How far it can be scrolled.
    pub fn overflow(&self) -> (f64, f64) {
        ((self.whole.0 - self.size.0).max(0.), (self.whole.1 - self.size.1).max(0.))
    }

    pub fn scroll_by(&mut self, x: f64, y: f64) -> bool {
        let (before, overflow) = (self.scroll, self.overflow());
        self.scroll = ((before.0 + x).clamp(0., overflow.0), (before.1 + y).clamp(0., overflow.1));
        self.scroll != before
    }

    pub fn place(&self) -> Option<Place> {
        if self.frames.is_empty() {
            return self.waiting;
        }
        let top = self.scroll.1;
        let index = self.frames.iter().rposition(|frame| frame.y <= top).unwrap_or(0);
        let frame = self.frames[index];
        Some(Place { page: self.pages[index].number, offset: (top - frame.y) / frame.h.max(1.), left: self.scroll.0 / self.whole.0.max(1.), zoom: self.zoom })
    }

    fn go_to(&mut self, place: &Place) {
        if let Some(index) = self.pages.iter().position(|page| page.number == place.page) {
            let frame = self.frames[index];
            self.scroll = (place.left * self.whole.0, frame.y + place.offset * frame.h);
        }
    }

    /// Changes the zoom. The point of the view at `around` stays where it is. Without it, the line at the top stays.
    pub fn zoom_to(&mut self, zoom: f64, around: Option<Point>) -> bool {
        let zoom = zoom.clamp(ZOOM.0, ZOOM.1);
        if (zoom - self.zoom).abs() < 0.0001 {
            return false;
        }
        let fixed = around.and_then(|around| Some((around, self.at(around)?)));
        let place = self.place();
        self.zoom = zoom;
        self.lay_out();
        match (fixed, place) {
            (Some((around, (index, point))), _) => {
                let [x, y] = self.on_view(index, point);
                self.scroll = (self.scroll.0 + x - around[0], self.scroll.1 + y - around[1]);
            }
            (None, Some(place)) => self.go_to(&place),
            _ => {}
        }
        self.scroll_by(0., 0.);
        true
    }

    /// The page at a point of the view, and the place in the PDF there.
    pub fn at(&self, [x, y]: Point) -> Option<(usize, Point)> {
        let (x, y) = (x + self.scroll.0, y + self.scroll.1);
        let index = self.frames.iter().position(|frame| x >= frame.x && x <= frame.x + frame.w && y >= frame.y && y <= frame.y + frame.h)?;
        Some((index, self.on_page(index, [x - self.scroll.0, y - self.scroll.1])))
    }

    /// The page closest to a point of the view.
    pub fn nearest(&self, [_, y]: Point) -> Option<usize> {
        let y = y + self.scroll.1;
        let away = |frame: &Frame| (frame.y - y).max(y - frame.y - frame.h).max(0.);
        (0..self.frames.len()).min_by(|a, b| away(&self.frames[*a]).total_cmp(&away(&self.frames[*b])))
    }

    /// The place in the PDF at a point of the view. A point beside the page counts as its edge.
    pub fn on_page(&self, index: usize, [x, y]: Point) -> Point {
        let (page, frame) = (&self.pages[index], self.frames[index]);
        let scale = self.scale(page);
        page.place([(x + self.scroll.0 - frame.x).clamp(0., frame.w) / scale, (y + self.scroll.1 - frame.y).clamp(0., frame.h) / scale])
    }

    /// Where a place in the PDF is in the view.
    pub fn on_view(&self, index: usize, point: Point) -> Point {
        let (page, frame) = (&self.pages[index], self.frames[index]);
        let (scale, [x, y]) = (self.scale(page), page.seen(point));
        [frame.x + x * scale - self.scroll.0, frame.y + y * scale - self.scroll.1]
    }

    /// The pages that can be seen, and those a little further when `margin` is a share of the height.
    pub fn visible(&self, margin: f64) -> impl Iterator<Item = usize> + '_ {
        let (top, bottom) = (self.scroll.1 - margin * self.size.1, self.scroll.1 + (1. + margin) * self.size.1);
        (0..self.frames.len()).filter(move |index| self.frames[*index].y < bottom && self.frames[*index].y + self.frames[*index].h > top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(is_reader: bool) -> View {
        let page = |number| Page { number, view: [0., 0., 600., 800.], turn: 0, unit: 1. };
        View::new((1..=3).map(page).collect(), is_reader, None)
    }

    #[test]
    fn a_page_fits_its_card_and_has_a_comfortable_width_in_the_reader() {
        let mut card = view(false);
        card.resize((480., 500.));
        assert_eq!(card.frames[0], Frame { x: 14., y: 10., w: 452., h: 452. / 600. * 800. });
        let mut reader = view(true);
        reader.resize((1200., 700.));
        assert_eq!(reader.frames[1], Frame { x: 279., y: 10. + 856. + 18., w: 642., h: 856. });
        assert_eq!(reader.overflow(), (0., 10. + 3. * 856. + 2. * 18. + 18. - 700.));
    }

    #[test]
    fn a_place_is_the_same_line_at_another_size_and_after_a_restart() {
        let mut first = view(true);
        first.resize((1200., 700.));
        first.zoom_to(2., None);
        first.scroll_by(30., 10. + 1712. + 18. + 428.);
        let place = first.place().unwrap();
        assert_eq!((place.page, place.offset, place.zoom), (2, 0.25, 2.));
        let mut again = View::new(first.pages.clone(), true, Place::read(&place.write()));
        assert_eq!(again.place(), Some(place), "it is known before the view has a size");
        again.resize((900., 500.));
        let now = again.place().unwrap();
        assert!(now.page == 2 && (now.offset - 0.25).abs() < 1e-9 && again.zoom == 2.);
        assert_eq!(Place::read(&json!({ "page": 0 })), None);
        assert_eq!(Place::read(&json!({ "page": 2, "offset": -1, "zoom": 99 })), Some(Place { page: 2, offset: 0., left: 0., zoom: 8. }));
    }

    #[test]
    fn a_zoom_keeps_the_point_under_the_pointer() {
        let mut view = view(true);
        view.resize((1200., 700.));
        view.scroll_by(0., 500.);
        let pointer = [500., 300.];
        let (page, before) = view.at(pointer).unwrap();
        assert!(view.zoom_to(4., Some(pointer)));
        let [x, y] = view.on_view(page, before);
        assert!((x - pointer[0]).abs() < 1e-6 && (y - pointer[1]).abs() < 1e-6);
        assert!(view.zoom_to(100., None) && view.zoom == 8. && !view.zoom_to(9., None));
        assert_eq!(view.at([0., -9999.]), None);
    }
}
