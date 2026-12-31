//! What the pointer does to a figure: a click enlarges it, a drag selects words in its picture, and a corner changes the size of an image.

use super::super::{CanvasView, Drag, asking::Passage, paint::TextPainter, view::TextView};
use crate::{
    drawing::{Drawing, raster::Area},
    text::{
        figure::{Figure, Kind, Origin},
        layout::{Placed, Room, TextLayout, lay_out},
        markdown::plain_address,
    },
    theme::Theme,
};
use gpui::{App, BorderStyle, Bounds, Context, FontWeight, MouseDownEvent, Pixels, Point, TextAlign, TextRun, Window, bounds, fill, font, point, px, quad, size};
use std::sync::Arc;

/// Words that are selected in the picture of a diagram or a page: the first and the last letter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::canvas) struct Picked {
    pub card: usize,
    /// An index into the figures of the layout.
    placed: usize,
    from: usize,
    to: usize,
}

/// A press on a figure that may become a click, a selection or another size.
#[derive(Clone, Debug)]
pub(in crate::canvas) struct Press {
    card: usize,
    placed: usize,
    at: Point<Pixels>,
    has_moved: bool,
    /// How far the pointer is from the right edge of the image whose size it changes.
    resizes: Option<f32>,
}

/// An image is no narrower than this.
const NARROWEST: f32 = 120.;
/// The corner of an image that changes its size.
const CORNER: f32 = 15.;
/// The mark with the number of answers about a figure, and its distance from the corner of the box.
const CHIP: f32 = 24.;
const CHIP_EDGE: f32 = 6.;

/// The box of a diagram or a page around its picture.
fn frame_of(view: &TextView, placed: &Placed) -> Bounds<Pixels> {
    let shapes = view.layout.shapes.iter().filter(|shape| shape.paint == crate::text::layout::Paint::Frame);
    let around = shapes.rev().find(|shape| shape.y <= placed.y && shape.y + shape.h >= placed.y + placed.h).map_or((placed.x, placed.y, placed.w, placed.h), |shape| (shape.x, shape.y, shape.w, shape.h));
    view.place(around.0, around.1, around.2, around.3)
}

impl TextView<'_> {
    pub(in crate::canvas) fn place(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        bounds(self.origin + point(px(x * self.scale), px(y * self.scale)), size(px(w * self.scale), px(h * self.scale)))
    }

    /// Where a figure is on the screen, after its box was scrolled sideways.
    pub(super) fn figure(&self, placed: &Placed) -> Bounds<Pixels> {
        let shift = placed.wide.and_then(|wide| self.shifts.get(wide as usize)).copied().unwrap_or(0.);
        self.place(placed.x - shift, placed.y, placed.w, placed.h)
    }
}

impl CanvasView {
    /// The figure at a point of a text. Formulas are part of the text.
    pub(super) fn figure_at(&self, card: usize, at: Point<Pixels>) -> Option<usize> {
        let view = self.text_view(card);
        if !view.clip.contains(&at) {
            return None;
        }
        view.layout.figures.iter().position(|placed| {
            let area = match view.layout.parsed.figures[placed.figure].kind {
                Kind::Math { .. } => return false,
                Kind::Image { .. } => {
                    let area = view.figure(placed);
                    let reach = px(3. * view.scale);
                    Bounds { size: area.size + size(reach, reach), ..area }
                }
                Kind::Show | Kind::Mermaid => frame_of(&view, placed),
            };
            area.contains(&at)
        })
    }

    fn figure<'a>(&self, view: &TextView<'a>, placed: usize) -> (&'a Placed, &'a Figure) {
        let placed = &view.layout.figures[placed];
        (placed, &view.layout.parsed.figures[placed.figure])
    }

    pub(in crate::canvas) fn open_placed(&mut self, card: usize, placed: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(placed) = self.text_view(card).layout.figures.get(placed).copied() else { return };
        self.open_figure(card, placed.figure, placed.key, window, cx);
    }

    fn drawing_of(&self, view: &TextView, placed: usize, theme: &Theme) -> Option<Arc<Drawing>> {
        let (placed, figure) = self.figure(view, placed);
        self.content.pictures.drawing(figure, placed.key, theme)
    }

    /// The link at a point of a diagram or a page: where it is, and where it leads.
    pub(super) fn link_in_figure(&self, view: &TextView, placed: usize, at: Point<Pixels>, theme: &Theme) -> Option<(Bounds<Pixels>, String)> {
        let drawing = self.drawing_of(view, placed, theme)?;
        let links = drawing.links.iter().map(|(area, address)| (self.part_of(view, &drawing, placed, area), address));
        links.into_iter().find(|(area, _)| area.contains(&at)).map(|(area, address)| (area, plain_address(address)))
    }

    /// Whether only one block of the document has this id. Questions about the others could not say which one they mean.
    pub(super) fn is_single_block(&self, card: usize, id: &str) -> bool {
        self.cards[card].parsed.figures.iter().filter(|figure| figure.id.as_deref() == Some(id)).count() == 1
    }

    /// The branches that were asked about words in a block, from the oldest to the newest.
    fn branches_of_block(&self, card: usize, id: &str) -> Vec<usize> {
        let Some(canvas) = &self.canvas else { return vec![] };
        let is_about = |child: &usize| canvas.document(&self.cards[*child].id).is_some_and(|document| document.origin["anchor"]["block"]["block_id"] == id);
        self.children[card].iter().copied().filter(is_about).collect()
    }

    /// The number on a diagram or a page that leads to its latest answer: the answer, where it is and what it says.
    pub(in crate::canvas) fn chip(&self, card: usize, index: usize) -> Option<(usize, Bounds<Pixels>, String)> {
        let view = self.text_view(card);
        let (placed, figure) = self.figure(&view, index);
        let branches = self.branches_of_block(card, figure.id.as_ref()?);
        let words = match branches.len() {
            1 => "Open answer from this visual".to_string(),
            count => format!("Open latest of {count} answers from this visual"),
        };
        Some((*branches.last()?, chip_of(&view, placed), words))
    }

    /// Takes a press on a figure. Returns whether there was one.
    pub(in crate::canvas) fn press_figure(&mut self, card: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.content.picked = None;
        let Some(index) = self.figure_at(card, event.position) else { return false };
        self.selection = None;
        let view = self.text_view(card);
        let (placed, figure) = self.figure(&view, index);
        let area = view.figure(placed);
        let corner = area.bottom_right() - event.position;
        let is_image = matches!(figure.kind, Kind::Image { .. });
        let is_area = matches!(figure.kind, Kind::Image { origin: Origin::Area, .. });
        let is_on_corner = is_image && !is_area && corner.x < px(CORNER * view.scale) && corner.y < px(CORNER * view.scale);
        if is_on_corner && event.click_count == 2 {
            let figure = placed.figure;
            self.resize_image(card, index, figure, None, window);
            cx.notify();
            return true;
        }
        if !is_image
            && let Some(id) = &figure.id
            && chip_of(&view, placed).contains(&event.position)
            && let Some(last) = self.branches_of_block(card, id).last().copied()
        {
            let id = self.cards[last].id.clone();
            if self.reader.is_shown { self.open_in_reader(&id, window, cx) } else { self.dive_to(last, false, cx) }
            return true;
        }
        let resizes = is_on_corner.then(|| f32::from(corner.x) / view.scale);
        self.drag = Drag::Figure(Press { card, placed: index, at: event.position, has_moved: false, resizes });
        cx.notify();
        true
    }

    /// Follows the pointer after a press on a figure.
    pub(in crate::canvas) fn drag_figure(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Drag::Figure(press) = &mut self.drag else { return };
        press.has_moved |= (at - press.at).magnitude() >= 5.;
        let press = press.clone();
        if !press.has_moved || press.placed >= self.text_view(press.card).layout.figures.len() {
            return;
        }
        let view = self.text_view(press.card);
        let (placed, figure) = self.figure(&view, press.placed);
        if let Some(from_edge) = press.resizes {
            let (x, _) = view.to_text(at);
            let (index, middle) = (placed.figure, placed.x + placed.w / 2.);
            // An image stands in the middle after its size was changed, so both of its edges move.
            let is_centered = self.widths_of(press.card).contains_key(&index);
            let width = if is_centered { (x + from_edge - middle) * 2. } else { x + from_edge - placed.x };
            self.resize_image(press.card, press.placed, index, Some(width), window);
        } else if figure.is_boxed() {
            let theme = *cx.global::<Theme>();
            let Some(drawing) = self.drawing_of(&view, press.placed, &theme) else { return };
            let area = view.figure(placed);
            let unit = f32::from(area.size.width) / drawing.areas[0][2];
            let letter = |at: Point<Pixels>| drawing.letters.at(f32::from(at.x - area.left()) / unit, f32::from(at.y - area.top()) / unit);
            self.content.picked = letter(press.at).zip(letter(at)).map(|(from, to)| Picked { card: press.card, placed: press.placed, from, to });
        }
        cx.notify();
    }

    /// Ends a press on a figure: words were selected, or it was clicked.
    pub(in crate::canvas) fn release_figure(&mut self, press: Press, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if press.resizes.is_some() || press.placed >= self.text_view(press.card).layout.figures.len() {
            return;
        }
        let view = self.text_view(press.card);
        let (placed, figure) = self.figure(&view, press.placed);
        let (index, key, id) = (placed.figure, placed.key, figure.id.clone());
        if !press.has_moved {
            return match self.link_in_figure(&view, press.placed, at, cx.global::<Theme>()) {
                Some((_, address)) => cx.open_url(&address),
                None => self.open_figure(press.card, index, key, window, cx),
            };
        }
        let Some((text, place)) = self.picked_words(cx.global::<Theme>()) else { return };
        let Some(block) = id.filter(|id| self.is_single_block(press.card, id) && !self.cards[press.card].is_pending) else { return };
        self.show_popup(press.card, Passage::Block { block, text, place }, window, cx);
    }

    /// The selected words of a picture and where they are.
    pub(in crate::canvas) fn picked_words(&self, theme: &Theme) -> Option<(String, Bounds<Pixels>)> {
        let picked = self.content.picked?;
        let view = self.text_view(picked.card);
        let drawing = self.drawing_of(&view, view.layout.figures.get(picked.placed).map(|_| picked.placed)?, theme)?;
        let (text, lines) = drawing.letters.between(picked.from, picked.to);
        let place = lines.iter().map(|line| self.part_of(&view, &drawing, picked.placed, line)).reduce(|a, b| a.union(&b))?;
        (!text.is_empty()).then_some((text, place))
    }

    fn part_of(&self, view: &TextView, drawing: &Drawing, placed: usize, [x, y, w, h]: &Area) -> Bounds<Pixels> {
        let area = view.figure(&view.layout.figures[placed]);
        let unit = area.size.width / drawing.areas[0][2];
        bounds(area.origin + point(unit * *x, unit * *y), size(unit * *w, unit * *h))
    }

    fn widths_of(&self, card: usize) -> &std::collections::HashMap<usize, f32> {
        match self.reader.index_of(&self.cards[card].id).filter(|_| self.reader.is_shown) {
            Some(pane) => &self.reader.panes[pane].resized,
            None => &self.cards[card].live().resized,
        }
    }

    /// Gives an image another width, or its own. The corner stays under the pointer.
    fn resize_image(&mut self, card: usize, placed: usize, figure: usize, width: Option<f32>, window: &Window) {
        let system = window.text_system().clone();
        let bottom = |layout: &TextLayout| layout.figures.get(placed).map_or(0., |placed| placed.y + placed.h);
        let change = |widths: &mut std::collections::HashMap<usize, f32>, room: f32| match width {
            Some(width) => drop(widths.insert(figure, width.round().min(room).max(NARROWEST))),
            None => drop(widths.remove(&figure)),
        };
        if let Some(pane) = self.reader.index_of(&self.cards[card].id).filter(|_| self.reader.is_shown) {
            let sizes = self.content.pictures.sizes.clone();
            let pane = &mut self.reader.panes[pane];
            change(&mut pane.resized, pane.width);
            let (before, scroll) = (bottom(&pane.layout), pane.scroll);
            let room = Room { width: pane.width, em: pane.em, sizes: Some(&sizes), resized: Some(&pane.resized) };
            let layout = Arc::new(lay_out(pane.layout.parsed.clone(), room, &system));
            pane.set_layout(layout, pane.width, pane.em);
            pane.scroll = (scroll + bottom(&pane.layout) - before).max(0.);
        } else {
            let card = self.cards[card].live_mut();
            let room = card.room().width;
            change(&mut card.resized, room);
            let (before, scroll) = (bottom(&card.layout), card.scroll);
            let layout = Arc::new(lay_out(card.parsed.clone(), card.room(), &system));
            card.set_text(card.parsed.clone(), layout);
            card.scroll = scroll;
            card.scroll_by(bottom(&card.layout) - before);
        }
    }

    /// Paints what lies on top of the pictures of a text: the selected words and the marks with the number of answers.
    pub(in crate::canvas) fn paint_over_figures(&self, card: usize, view: &TextView, theme: &Theme, window: &mut Window, cx: &mut App) {
        if view.layout.figures.is_empty() {
            return;
        }
        // Pictures lie above everything else of their layer.
        window.paint_layer(|window| {
            if let Some(picked) = self.content.picked.filter(|picked| picked.card == card && picked.placed < view.layout.figures.len())
                && let Some(drawing) = self.drawing_of(view, picked.placed, theme)
            {
                for line in drawing.letters.between(picked.from, picked.to).1 {
                    window.paint_quad(fill(self.part_of(view, &drawing, picked.placed, &line), theme.highlight_strong));
                }
            }
            for placed in &view.layout.figures {
                let Some(id) = &view.layout.parsed.figures[placed.figure].id else { continue };
                let count = self.branches_of_block(card, id).len();
                let frame = frame_of(view, placed);
                if count > 0 && frame.intersects(&view.clip) {
                    let edge = px(CHIP_EDGE * view.scale);
                    paint_chip(count, frame.origin + point(edge, edge), view.scale, theme, window, cx);
                }
            }
        });
    }
}

fn paint_chip(count: usize, at: Point<Pixels>, scale: f32, theme: &Theme, window: &mut Window, cx: &mut App) {
    let words = count.to_string();
    let mut face = font(".SystemUIFont");
    face.weight = FontWeight::SEMIBOLD;
    let run = TextRun { len: words.len(), font: face, color: theme.accent, background_color: None, underline: None, strikethrough: None };
    let line = window.text_system().shape_line(words.into(), px(11. * scale), &[run], None);
    let side = px(CHIP * scale);
    let area = bounds(at, size((line.width() + px(14. * scale)).max(side), side));
    window.paint_quad(quad(area, side / 2., theme.card, px(scale.max(0.5)), crate::theme::between(theme.border, theme.accent, 0.42), BorderStyle::Solid));
    let _ = line.paint(point(area.center().x - line.width() / 2., area.top()), side, TextAlign::Left, None, window, cx);
}

impl TextPainter<'_> {
    /// The corner of an image that changes its size.
    pub(super) fn corner(view: &TextView, placed: &Placed) -> Bounds<Pixels> {
        let area = view.figure(placed);
        let (side, past) = (px(CORNER * view.scale), px(3. * view.scale));
        bounds(area.bottom_right() + point(past, past) - point(side, side), size(side, side))
    }

    /// The button that enlarges a diagram or a page. It stands on the corner of a diagram and inside a page.
    pub(super) fn enlarge(view: &TextView, placed: &Placed, is_diagram: bool) -> Bounds<Pixels> {
        let frame = frame_of(view, placed);
        let at = |n: f32| px(n * view.scale);
        let origin = if is_diagram { point(frame.right() - at(15.), frame.top() - at(10.)) } else { point(frame.right() - at(36.), frame.top() + at(6.)) };
        bounds(origin, size(at(30.), at(30.)))
    }
}

/// Where the number on a diagram or a page can be pressed.
fn chip_of(view: &TextView, placed: &Placed) -> Bounds<Pixels> {
    let side = px((CHIP + CHIP_EDGE * 2.) * view.scale);
    bounds(frame_of(view, placed).origin, size(side, side))
}
