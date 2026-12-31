//! Shows PDFs on their cards, in pinned windows and in the reader: the pages, the text and areas a person selects, and the marks of branches.

#[cfg(test)]
mod tests;
mod text;

use super::{
    CanvasView, Drag, ZOOM_REST,
    asking::Passage,
    paint::{Look, Wash, paint_icon},
    tail::TailPainter,
    taskbar,
};
use crate::{
    book::anchor,
    motion::ease_out,
    pdf::{
        Source,
        draw::{Drawer, Tile},
        page::{Point as PagePoint, Quad, around},
        script,
        select::{self, Pieces, Spot},
        view::{Place, View},
    },
    theme::{MEDIUM, Theme, between},
};
use futures::StreamExt;
use gpui::{
    AnyElement, App, BorderStyle, Bounds, BoxShadow, ContentMask, Context, Corners, CursorStyle, Hsla, IntoElement, MouseDownEvent, ParentElement, PathBuilder, Pixels,
    Point, RenderImage, SharedString, StatefulInteractiveElement, Styled, Task, TextRun, Window, black, bounds, div, fill, font, point, prelude::FluentBuilder, px, quad, size, svg, white,
};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, rc::Rc, sync::Arc, time::Instant};

/// The side of the pictures that a page is drawn in, in pixels of the screen.
const TILE: f64 = 1024.;
/// An area that is smaller than this was a slip of the hand.
const SMALLEST: f64 = 8.;
/// How long the pages move to a mark.
const GLIDE: f32 = 0.24;

/// Where a PDF is shown. Each has its own scroll place and zoom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Surface {
    Card,
    Window,
    Reader,
}

/// The name under which the place where a person was on a surface is kept.
fn place_key(id: &str, surface: Surface) -> String {
    format!("{id}:{}", if surface == Surface::Reader { "reader" } else { "canvas" })
}

/// A picture of a part of a page: the scale it is drawn at, the page by its index, the column and the row.
type TileName = (u64, usize, usize, usize);

struct Shown {
    view: View,
    drawer: Drawer<TileName>,
    pictures: HashMap<TileName, Arc<RenderImage>>,
    /// The scale of the pictures that belong on the screen now, in pixels for a point of the page.
    scales: Vec<f64>,
    /// The scale of the first page in the last frame, and since when it is the same.
    scale: (f64, Option<Instant>),
    /// The pages move from one scroll place to another since then.
    glide: Option<(f64, f64, Instant)>,
    _drawn: Task<()>,
}

type PageQuads = Vec<(usize, Vec<Quad>)>;

struct Selected {
    surface: Surface,
    /// The word or letter where the selection started.
    anchor: (Spot, Spot),
    range: (Spot, Spot),
}

/// One open PDF.
struct Pdf {
    source: Source,
    shown: HashMap<Surface, Shown>,
    /// The text of each page that was seen. None while it is being read.
    pieces: HashMap<usize, Option<Rc<PageText>>>,
    reading: Option<(std::sync::mpsc::Sender<usize>, Task<()>)>,
    selected: Option<Selected>,
    /// The surface on which the pointer draws an area now.
    draws_area: Option<Surface>,
    has_failed: bool,
}

struct PageText {
    pieces: Pieces,
    links: Vec<script::Link>,
}

/// Every PDF of the open canvas.
#[derive(Default)]
pub(super) struct Pdfs {
    open: HashMap<String, Pdf>,
    /// Where the person was in each, by the names from `place_key`.
    places: HashMap<String, Place>,
    /// The widths of the words on the bar, long and short.
    widths: Option<[[f32; 2]; 2]>,
    transcribing: HashMap<String, text::Transcribing>,
    /// Whether an agent has this canvas, and then whether it is away. The agent writes texts instead of the model.
    pub agent: Option<bool>,
    reader: text::Reader,
    /// The space between the other bars at the top of the window.
    room: Bounds<Pixels>,
}

/// Something selected on the pages, for the field that asks about it.
#[derive(Clone, Debug)]
pub(super) struct PagePassage {
    pub surface: Surface,
    /// As the document stores it.
    pub anchor: Value,
    pub text: String,
    /// Where it is, by the index of each page.
    areas: Vec<(usize, [f64; 4])>,
}

impl PagePassage {
    /// The area it is about, if it is one and not text.
    pub fn area(&self, surface: Surface) -> Option<(usize, [f64; 4])> {
        self.areas.first().copied().filter(|_| self.surface == surface && self.anchor["kind"] == "region")
    }
}

/// What the pointer does on the pages while it is down.
#[derive(Clone, Copy, Debug)]
pub(super) enum Act {
    Select { from: Point<Pixels>, start: Option<Spot>, has_moved: bool },
    /// An area of a page as it is seen, from corner to corner, in points.
    Area { page: usize, from: PagePoint, to: PagePoint },
}

/// The places in a PDF that a card is about: pages by their number, and the corners of the marked areas.
#[derive(Clone, Debug, PartialEq)]
pub struct Marks(Vec<(u64, Vec<Quad>)>);

impl Marks {
    pub fn read(anchor: &Value) -> Option<Marks> {
        let corner = |point: &Value| Some([point[0].as_f64()?, point[1].as_f64()?]);
        let quad = |quad: &Value| -> Option<Quad> { quad.as_array()?.iter().map(corner).collect::<Option<Vec<_>>>()?.try_into().ok() };
        let fragment = |fragment: &Value| Some((fragment["page"].as_f64()? as u64, fragment["quads"].as_array()?.iter().filter_map(quad).collect()));
        anchor["fragments"].as_array().map(|fragments| Marks(fragments.iter().filter_map(fragment).collect()))
    }
}

/// A button on the bar above the pages.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    Area,
    Smaller,
    Whole,
    Larger,
    Text,
    /// Ends the writing of the text.
    Cancel,
}

impl Press {
    fn icon(self) -> &'static str {
        match self {
            Press::Area => "area-select",
            Press::Smaller => "zoom-out",
            Press::Larger => "zoom-in",
            Press::Text => "file-text",
            Press::Whole | Press::Cancel => "",
        }
    }
}

const WORDS: [[&str; 2]; 2] = [["Ask about an area", "Area"], ["Create transcription", "Transcription"]];

/// Places given in the unscaled units of a surface, in the window.
#[derive(Clone, Copy)]
struct Ground {
    /// The part of the window that shows the pages.
    area: Bounds<Pixels>,
    scale: f32,
}

impl Ground {
    fn place(&self, [x, y]: PagePoint) -> Point<Pixels> {
        self.area.origin + point(px(x as f32 * self.scale), px(y as f32 * self.scale))
    }

    fn at(&self, point: Point<Pixels>) -> PagePoint {
        [point.x - self.area.left(), point.y - self.area.top()].map(|part| f64::from(f32::from(part) / self.scale))
    }

    fn size(&self) -> (f64, f64) {
        (f64::from(f32::from(self.area.size.width) / self.scale), f64::from(f32::from(self.area.size.height) / self.scale))
    }
}

impl Pdf {
    fn text(&self, page: usize) -> Option<&PageText> {
        self.pieces.get(&page)?.as_deref()
    }

    /// The text at a point of a surface, or the closest text to it on the closest page.
    fn spot(&self, surface: Surface, at: PagePoint, is_near: bool) -> Option<Spot> {
        let view = &self.shown.get(&surface)?.view;
        let page = view.at(at).map(|(page, _)| page).or_else(|| view.nearest(at).filter(|_| is_near))?;
        let (pieces, point) = (&self.text(page)?.pieces, view.on_page(page, at));
        if is_near { select::spot_near(pieces, &view.pages[page], page, point) } else { select::spot_on(pieces, &view.pages[page], page, point) }
    }

    /// The selected text, and its corners on each page.
    fn selection(&self) -> Option<(String, PageQuads)> {
        let (from, to) = self.selected.as_ref()?.range;
        let pages = (from.page..=to.page).filter_map(|page| Some((page, &self.text(page)?.pieces)));
        let (texts, quads): (Vec<String>, Vec<_>) = pages.map(|(page, pieces)| (select::text(pieces, page, from, to), (page, select::quads(pieces, page, from, to)))).unzip();
        Some((texts.join("\n").trim().to_string(), quads.into_iter().filter(|(_, quads)| !quads.is_empty()).collect()))
    }

    fn passage(&self, surface: Surface, kind: &str, text: String, quads: PageQuads) -> PagePassage {
        let fragments: Vec<Value> = quads.iter().map(|(page, quads)| json!({ "page": self.source.pages[*page].number, "quads": quads })).collect();
        let pdf = json!({ "version": 2, "source_sha256": self.source.sha256, "kind": kind, "fragments": fragments });
        let areas = quads.into_iter().filter_map(|(page, quads)| Some((page, around(quads.into_iter().flatten())?))).collect();
        PagePassage { surface, anchor: anchor::normalize_pdf(&pdf).unwrap_or_default(), text, areas }
    }
}

impl CanvasView {
    /// Which card or window shows a card in the canvas view.
    pub(super) fn pdf_surface(&self, card: usize) -> Surface {
        if self.reader.is_shown {
            Surface::Reader
        } else if self.cards[card].pin.is_some() {
            Surface::Window
        } else {
            Surface::Card
        }
    }

    /// Where the pages of a card are in the window. None if they are not shown there.
    fn pdf_ground(&self, card: usize, surface: Surface) -> Option<Ground> {
        if surface == Surface::Reader {
            let index = self.reader.index_of(&self.cards[card].id)?;
            return Some(Ground { area: self.pdf_pane(index), scale: self.flight().0 });
        }
        let is_window = surface == Surface::Window;
        if self.cards[card].is_docked || self.cards[card].pin.is_some() != is_window {
            return None;
        }
        let (shown, camera) = (self.cards[card].live(), self.camera_of(card));
        let body = shown.body();
        (!shown.is_collapsed && body.h > 0.).then(|| Ground { area: camera.place_rect(body), scale: camera.scale })
    }

    /// The part of the window that belongs to a PDF where the person sees it now, and its scale. The bar on a card is in it.
    pub(super) fn pdf_host(&self, card: usize) -> Option<(Bounds<Pixels>, f32)> {
        let surface = self.pdf_surface(card);
        let Ground { mut area, scale } = self.pdf_ground(card, surface)?;
        if surface != Surface::Reader {
            area = Bounds::from_corners(area.origin - point(px(0.), px(self.cards[card].bar() * scale)), area.bottom_right());
        }
        Some((area, scale))
    }

    /// Opens and closes PDFs as documents come and go, and keeps their pictures ready for the next frame.
    pub(super) fn prepare_pdfs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards.iter().all(|card| !card.is_pdf) {
            self.pdfs.open.clear();
            return;
        }
        let cards: Vec<usize> = (0..self.cards.len()).filter(|card| self.cards[*card].is_pdf).collect();
        self.pdfs.open.retain(|id, _| cards.iter().any(|card| self.cards[*card].id == *id));
        self.measure_words(window);
        if cards.iter().any(|card| self.can_transcribe(*card)) {
            self.check_page_reader(cx);
        }
        for card in cards {
            let id = self.cards[card].id.clone();
            if !self.pdfs.open.contains_key(&id) {
                let Some(source) = self.canvas.as_ref().and_then(|canvas| canvas.document(&id)).and_then(Source::shown) else { continue };
                self.pdfs.open.insert(id.clone(), Pdf { source, shown: HashMap::new(), pieces: HashMap::new(), reading: None, selected: None, draws_area: None, has_failed: false });
            }
            for surface in [Surface::Card, Surface::Window, Surface::Reader] {
                let is_in_reader = surface == Surface::Reader;
                let ground = self.pdf_ground(card, surface).filter(|ground| ground.area.intersects(&self.area) && (is_in_reader == self.reader.is_shown || self.reader.flight.is_some()));
                match ground {
                    Some(ground) => self.prepare_pages(&id, surface, ground, window, cx),
                    None => drop(self.pdfs.open.get(&id).and_then(|pdf| pdf.shown.get(&surface)).map(|shown| shown.drawer.want(vec![]))),
                }
            }
        }
    }

    fn prepare_pages(&mut self, id: &str, surface: Surface, ground: Ground, window: &mut Window, cx: &mut Context<Self>) {
        let place = self.pdfs.places.get(&place_key(id, surface)).copied();
        let Some(canvas) = &self.canvas else { return };
        let path = self.store.asset(&canvas.id, &self.pdfs.open[id].source.asset);
        let pdf = self.pdfs.open.get_mut(id).expect("it is open");
        let Ok(path) = path else { return pdf.has_failed = true };
        let shown = pdf.shown.entry(surface).or_insert_with(|| {
            let (sender, mut drawn) = futures::channel::mpsc::unbounded();
            let drawer = Drawer::start(path.clone(), move |picture| drop(sender.unbounded_send(picture)));
            let id = id.to_string();
            let drawn = cx.spawn(async move |canvas_view, cx| {
                while let Some(picture) = drawn.next().await {
                    let put = canvas_view.update(cx, |canvas_view: &mut CanvasView, cx| {
                        let Some(pdf) = canvas_view.pdfs.open.get_mut(&id) else { return };
                        match (picture, pdf.shown.get_mut(&surface)) {
                            (Some((name, picture)), Some(shown)) => drop(shown.pictures.insert(name, picture)),
                            _ => pdf.has_failed = true,
                        }
                        cx.notify();
                    });
                    if put.is_err() {
                        return;
                    }
                }
            });
            Shown { view: View::new(pdf.source.pages.clone(), surface == Surface::Reader, place), drawer, pictures: HashMap::new(), scales: vec![], scale: (0., None), glide: None, _drawn: drawn }
        });
        shown.view.resize(ground.size());
        if let Some((from, to, since)) = shown.glide {
            let share = since.elapsed().as_secs_f32() / GLIDE;
            shown.view.scroll.1 = from + (to - from) * f64::from(ease_out(share.min(1.)));
            shown.glide = shown.glide.filter(|_| share < 1.);
            window.request_animation_frame();
        }
        // While the size changes, the pictures are only stretched.
        let screen = f64::from(window.scale_factor() * if surface == Surface::Reader { 1. } else { ground.scale });
        let scale = shown.view.scale(&shown.view.pages[0]) * screen;
        if shown.scale.0 != scale {
            shown.scale = (scale, Some(Instant::now()));
        }
        if shown.scales.is_empty() || shown.scale.1.is_none_or(|since| since.elapsed() >= ZOOM_REST) {
            shown.scales = shown.view.pages.iter().map(|page| shown.view.scale(page) * screen).collect();
            let wanted = tiles(&shown.view, &shown.scales, screen);
            let is_complete = wanted.iter().all(|tile| shown.pictures.contains_key(&tile.name));
            if is_complete {
                let is_needed = |name: &TileName| wanted.iter().any(|tile| tile.name == *name);
                for (_, old) in shown.pictures.extract_if(|name, _| !is_needed(name)) {
                    let _ = window.drop_image(old);
                }
            }
            shown.drawer.want(wanted.into_iter().filter(|tile| !shown.pictures.contains_key(&tile.name)).collect());
        } else {
            window.request_animation_frame();
        }
        let pages: Vec<usize> = shown.view.visible(0.5).filter(|page| !pdf.pieces.contains_key(page)).collect();
        for page in pages {
            let (ask, _) = pdf.reading.get_or_insert_with(|| {
                let (sender, mut read) = futures::channel::mpsc::unbounded();
                let ask = script::read_pages(path.clone(), move |page, items, links| drop(sender.unbounded_send((page, select::read(&items), links))));
                let id = id.to_string();
                let reading = cx.spawn(async move |canvas_view, cx| {
                    while let Some((number, pieces, links)) = read.next().await {
                        let put = canvas_view.update(cx, |canvas_view: &mut CanvasView, cx| {
                            if let Some(pdf) = canvas_view.pdfs.open.get_mut(&id)
                                && let Some(page) = pdf.source.pages.iter().position(|page| page.number == number as u64)
                            {
                                pdf.pieces.insert(page, Some(Rc::new(PageText { pieces, links })));
                                cx.notify();
                            }
                        });
                        if put.is_err() {
                            return;
                        }
                    }
                });
                (ask, reading)
            });
            let _ = ask.send(pdf.source.pages[page].number as usize);
            pdf.pieces.insert(page, None);
        }
    }

    // ---- What the pointer does ----

    /// The point of the pages under the pointer, if it is on them.
    fn pdf_point(&self, card: usize, surface: Surface, at: Point<Pixels>) -> Option<PagePoint> {
        let ground = self.pdf_ground(card, surface)?;
        ground.area.contains(&at).then(|| ground.at(at))
    }

    fn pdf_view(&self, card: usize, surface: Surface) -> Option<&View> {
        Some(&self.pdfs.open.get(&self.cards[card].id)?.shown.get(&surface)?.view)
    }

    pub(super) fn pdf_pressed(&mut self, card: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let surface = self.pdf_surface(card);
        self.selection = None;
        let Some(at) = self.pdf_point(card, surface, event.position) else { return };
        let id = self.cards[card].id.clone();
        self.pdfs.open.iter_mut().filter(|(other, _)| **other != id).for_each(|(_, pdf)| pdf.selected = None);
        let Some(pdf) = self.pdfs.open.get_mut(&id) else { return };
        let Some(shown) = pdf.shown.get_mut(&surface) else { return };
        shown.glide = None;
        if pdf.draws_area == Some(surface) {
            if let Some((page, point)) = shown.view.at(at) {
                let from = shown.view.pages[page].seen(point);
                self.drag = Drag::Page { card, surface, act: Act::Area { page, from, to: from } };
            }
            return cx.notify();
        }
        let on_text = pdf.spot(surface, at, false);
        if event.click_count > 1 {
            let unit = on_text.and_then(|spot| select::unit(&pdf.text(spot.page)?.pieces, spot, event.click_count == 2));
            if let Some(unit) = unit {
                pdf.selected = Some(Selected { surface, anchor: unit, range: unit });
                self.open_page_popup(card, window, cx);
            }
            return cx.notify();
        }
        let start = pdf.spot(surface, at, true).filter(|_| shown_page(pdf, surface, at));
        if !event.modifiers.shift {
            pdf.selected = None;
        }
        self.drag = Drag::Page { card, surface, act: Act::Select { from: event.position, start, has_moved: false } };
        cx.notify();
    }

    pub(super) fn pdf_dragged(&mut self, card: usize, surface: Surface, act: Act, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(ground) = self.pdf_ground(card, surface) else { return };
        let point = ground.at(at);
        let Some(pdf) = self.pdfs.open.get_mut(&self.cards[card].id) else { return };
        let act = match act {
            Act::Area { page, from, .. } => {
                let Some(shown) = pdf.shown.get(&surface) else { return };
                let to = shown.view.pages[page].seen(shown.view.on_page(page, point));
                Act::Area { page, from, to }
            }
            Act::Select { from, start, has_moved } => {
                let moved = at - from;
                if !has_moved && moved.magnitude() <= super::STILL {
                    return;
                }
                // Past the edge, the pages move towards the pointer.
                let past = (at.y - ground.area.top()).min(px(0.)) + (at.y - ground.area.bottom()).max(px(0.));
                if let Some(shown) = pdf.shown.get_mut(&surface) {
                    shown.view.scroll_by(0., f64::from(f32::from(past) * 0.2 / ground.scale));
                }
                let known = pdf.selected.as_ref().filter(|selected| selected.surface == surface).map(|selected| selected.anchor);
                let anchor = known.or(start.map(|start| (start, start)));
                if let (Some(anchor), Some(spot)) = (anchor, pdf.spot(surface, point, true)) {
                    pdf.selected = Some(Selected { surface, anchor, range: (anchor.0.min(spot), anchor.1.max(spot)) });
                }
                Act::Select { from, start, has_moved: true }
            }
        };
        self.drag = Drag::Page { card, surface, act };
        cx.notify();
    }

    pub(super) fn pdf_released(&mut self, card: usize, surface: Surface, act: Act, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::Select { has_moved: true, .. } => self.open_page_popup(card, window, cx),
            Act::Select { .. } => {
                if let Some(link) = self.pdf_link(card, surface, at).cloned() {
                    self.follow(card, surface, link, cx);
                } else if let Some(mark) = self.pdf_mark_at(card, at).filter(|mark| !self.cards[*mark].is_docked) {
                    let id = self.cards[mark].id.clone();
                    if surface == Surface::Reader { self.open_in_reader(&id, window, cx) } else { self.dive_to(mark, false, cx) }
                }
            }
            Act::Area { page, from, to } => {
                let Some(pdf) = self.pdfs.open.get_mut(&self.cards[card].id) else { return };
                let Some(shown) = pdf.shown.get(&surface) else { return };
                let [x0, y0, x1, y1] = around([from, to]).expect("there are two points");
                let scale = shown.view.scale(&shown.view.pages[page]);
                if (x1 - x0) * scale < SMALLEST || (y1 - y0) * scale < SMALLEST {
                    return cx.notify();
                }
                let area = pdf.source.pages[page].quad(x0, y0, x1, y1);
                let text = pdf.text(page).map(|text| select::text_inside(&text.pieces, &area)).unwrap_or_default();
                (pdf.draws_area, pdf.selected) = (None, None);
                let passage = pdf.passage(surface, "region", text, vec![(page, vec![area])]);
                self.show_popup(card, Passage::Page(passage), window, cx);
            }
        }
    }

    /// Opens the field at the selected text.
    fn open_page_popup(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdfs.open.get(&self.cards[card].id) else { return };
        if let Some(((text, quads), selected)) = pdf.selection().zip(pdf.selected.as_ref()).filter(|((text, quads), _)| !text.is_empty() && !quads.is_empty()) {
            let passage = pdf.passage(selected.surface, "text", text, quads);
            self.show_popup(card, Passage::Page(passage), window, cx);
        }
    }

    pub(super) fn clear_page_selection(&mut self) {
        self.pdfs.open.values_mut().for_each(|pdf| pdf.selected = None);
    }

    /// Takes back the wish to draw an area. Returns whether there was one.
    pub(super) fn stop_area(&mut self, cx: &mut Context<Self>) -> bool {
        let had_one = self.pdfs.open.values_mut().fold(false, |any, pdf| pdf.draws_area.take().is_some() | any);
        if had_one {
            if matches!(self.drag, Drag::Page { act: Act::Area { .. }, .. }) {
                self.drag = Drag::None;
            }
            cx.notify();
        }
        had_one
    }

    pub(super) fn selected_page_text(&self) -> Option<String> {
        self.pdfs.open.values().find_map(Pdf::selection).map(|(text, _)| text).filter(|text| !text.is_empty())
    }

    /// Scrolls the pages under the pointer, or zooms them. The pages take every scroll above them.
    pub(super) fn pdf_scrolled(&mut self, card: usize, surface: Surface, (x, y): (f32, f32), cx: &mut Context<Self>) -> bool {
        let scale = self.pdf_ground(card, surface).map_or(1., |ground| ground.scale);
        let id = self.cards[card].id.clone();
        let Some(shown) = self.pdfs.open.get_mut(&id).and_then(|pdf| pdf.shown.get_mut(&surface)) else { return false };
        shown.glide = None;
        let has_moved = shown.view.scroll_by(f64::from(-x / scale), f64::from(-y / scale));
        if has_moved {
            self.keep_place(&id, surface, cx);
        }
        has_moved
    }

    /// Zooms the pages under the pointer. Returns whether there are any.
    pub(super) fn pdf_pinched(&mut self, card: usize, at: Point<Pixels>, factor: f32, cx: &mut Context<Self>) -> bool {
        let surface = self.pdf_surface(card);
        let (Some(at), Some(zoom)) = (self.pdf_point(card, surface, at), self.pdf_view(card, surface).map(|view| view.zoom)) else { return false };
        self.zoom_pdf(card, surface, zoom * f64::from(factor), Some(at), cx);
        true
    }

    /// The same in the canvas view, where the zoom belongs to the canvas view everywhere but on the pages of a selected card.
    pub(super) fn pdf_zoomed(&mut self, at: Point<Pixels>, factor: f32, cx: &mut Context<Self>) -> bool {
        matches!(self.hit(at), Some((card, super::Part::Body)) if self.cards[card].is_pdf && self.is_active(card) && self.pdf_pinched(card, at, factor, cx))
    }

    /// Whether the pages in the reader can still move sideways.
    pub(super) fn pdf_has_room(&self, card: usize, by: f32) -> bool {
        self.pdf_view(card, Surface::Reader).is_some_and(|view| if by > 0. { view.scroll.0 < view.overflow().0 } else { view.scroll.0 > 0. })
    }

    fn zoom_pdf(&mut self, card: usize, surface: Surface, zoom: f64, around: Option<PagePoint>, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        let Some(shown) = self.pdfs.open.get_mut(&id).and_then(|pdf| pdf.shown.get_mut(&surface)) else { return };
        shown.glide = None;
        if shown.view.zoom_to(zoom, around) {
            self.keep_place(&id, surface, cx);
        }
    }

    fn keep_place(&mut self, id: &str, surface: Surface, cx: &mut Context<Self>) {
        let place = self.pdfs.open.get(id).and_then(|pdf| pdf.shown.get(&surface)?.view.place());
        if let Some(place) = place {
            self.pdfs.places.insert(place_key(id, surface), place);
            self.save_soon(true, cx);
        }
        cx.notify();
    }

    pub(super) fn pdf_places(&self) -> Map<String, Value> {
        self.pdfs.places.iter().map(|(key, place)| (key.clone(), place.write())).collect()
    }

    /// Forgets the PDFs of the last document and takes the places of the next one.
    pub(super) fn restore_pdfs(&mut self, places: &Value) {
        let places = places.as_object().into_iter().flatten().filter_map(|(key, place)| Some((key.clone(), Place::read(place)?)));
        self.pdfs = Pdfs { places: places.collect(), widths: self.pdfs.widths, room: self.pdfs.room, ..Default::default() };
    }

    // ---- Marks and links ----

    /// The branches of a card with marks on the pages, from the top of the first page to the end of the last.
    pub(super) fn pdf_marks(&self, card: usize) -> Vec<usize> {
        let mut marks: Vec<usize> = self.children[card].iter().copied().filter(|child| self.cards[*child].marks.is_some()).collect();
        let pages = self.pdfs.open.get(&self.cards[card].id).map_or(&[][..], |pdf| &pdf.source.pages);
        let place = |child: usize| {
            let (number, quads) = self.cards[child].marks.as_ref()?.0.first()?;
            let page = pages.iter().find(|page| page.number == *number)?;
            Some((*number, page.seen_bounds(around(quads.first().copied()?)?)[1]))
        };
        marks.sort_by(|a, b| place(*a).partial_cmp(&place(*b)).unwrap_or(std::cmp::Ordering::Equal));
        marks
    }

    pub(super) fn pdf_mark_at(&self, card: usize, at: Point<Pixels>) -> Option<usize> {
        let surface = self.pdf_surface(card);
        let (point, view) = (self.pdf_point(card, surface, at)?, self.pdf_view(card, surface)?);
        let (index, place) = view.at(point)?;
        let page = &view.pages[index];
        // The smallest mark at the point wins, so that one inside another can be reached.
        let size = |child: &usize| {
            let quads = self.cards[*child].marks.iter().flat_map(|marks| &marks.0).filter(|(number, _)| *number == page.number).flat_map(|(_, quads)| quads);
            let on = quads.filter_map(|quad| around(*quad)).filter(|[x0, y0, x1, y1]| (*x0..=*x1).contains(&place[0]) && (*y0..=*y1).contains(&place[1]));
            on.map(|[x0, y0, x1, y1]| (x1 - x0) * (y1 - y0)).min_by(f64::total_cmp)
        };
        let marks = self.children[card].iter().filter_map(|child| Some((*child, size(child)?)));
        marks.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(child, _)| child)
    }

    /// Where the first mark of a branch is on the pages of its source, in the window.
    pub(super) fn pdf_mark_place(&self, child: usize) -> Option<Bounds<Pixels>> {
        let card = self.parents[child]?;
        let surface = self.pdf_surface(card);
        let (view, ground) = (self.pdf_view(card, surface)?, self.pdf_ground(card, surface)?);
        let (number, quads) = self.cards[child].marks.as_ref()?.0.first()?;
        let page = view.pages.iter().position(|page| page.number == *number)?;
        Some(on_ground(view, &ground, page, around(quads.iter().flatten().copied())?))
    }

    /// Scrolls the pages in the reader until a mark stands at a share of their height.
    pub(super) fn show_pdf_mark(&mut self, child: usize, share: f64, is_instant: bool, cx: &mut Context<Self>) {
        let Some(card) = self.parents[child] else { return };
        let Some(marks) = self.cards[child].marks.clone() else { return };
        let id = self.cards[card].id.clone();
        let Some(shown) = self.pdfs.open.get_mut(&id).and_then(|pdf| pdf.shown.get_mut(&Surface::Reader)) else { return };
        let first = marks.0.first().and_then(|(number, quads)| Some((shown.view.pages.iter().position(|page| page.number == *number)?, around(quads.first().copied()?)?)));
        let Some((page, [x0, y0, x1, y1])) = first else { return };
        let top = shown.view.on_view(page, [x0, y0])[1].min(shown.view.on_view(page, [x1, y1])[1]) + shown.view.scroll.1;
        shown.move_to(top - shown.view.size.1 * share, is_instant);
        self.keep_place(&id, Surface::Reader, cx);
    }

    fn pdf_link(&self, card: usize, surface: Surface, at: Point<Pixels>) -> Option<&script::Link> {
        let (point, view) = (self.pdf_point(card, surface, at)?, self.pdf_view(card, surface)?);
        let (page, [x, y]) = view.at(point)?;
        let links = &self.pdfs.open.get(&self.cards[card].id)?.text(page)?.links;
        links.iter().rev().find(|link| x >= link.area[0] && x <= link.area[2] && y >= link.area[1] && y <= link.area[3])
    }

    fn follow(&mut self, card: usize, surface: Surface, link: script::Link, cx: &mut Context<Self>) {
        match link.to {
            script::Target::Web(address) => cx.open_url(&address),
            script::Target::Page { number, top } => {
                let id = self.cards[card].id.clone();
                let Some(shown) = self.pdfs.open.get_mut(&id).and_then(|pdf| pdf.shown.get_mut(&surface)) else { return };
                let Some(page) = shown.view.pages.iter().position(|page| page.number == number) else { return };
                let view = &shown.view;
                let to = top.map_or(view.frames[page].y, |top| view.on_view(page, [view.pages[page].view[0], top])[1] + view.scroll.1);
                shown.move_to(to - 8., cx.reduce_motion());
                self.keep_place(&id, surface, cx);
            }
        }
    }

    pub(super) fn pdf_cursor(&self, card: usize, surface: Surface, at: Point<Pixels>) -> CursorStyle {
        match self.drag {
            Drag::Page { act: Act::Area { .. }, .. } => return CursorStyle::Crosshair,
            Drag::Page { .. } => return CursorStyle::IBeam,
            _ => {}
        }
        let is_on_page = self.pdf_point(card, surface, at).and_then(|point| self.pdf_view(card, surface)?.at(point)).is_some();
        let draws_area = self.pdfs.open.get(&self.cards[card].id).is_some_and(|pdf| pdf.draws_area == Some(surface));
        if is_on_page && draws_area {
            CursorStyle::Crosshair
        } else if self.pdf_link(card, surface, at).is_some() || self.pdf_mark_at(card, at).is_some() || self.dot_at(card, at).is_some() || self.pdf_button_at(card, surface, at).is_some() {
            CursorStyle::PointingHand
        } else if is_on_page {
            CursorStyle::IBeam
        } else {
            CursorStyle::Arrow
        }
    }

    /// Where a passage is in the window, and the part of the window that shows its page.
    pub(super) fn page_passage_place(&self, card: usize, passage: &PagePassage) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let (view, ground) = (self.pdf_view(card, passage.surface)?, self.pdf_ground(card, passage.surface)?);
        let places = passage.areas.iter().map(|(page, area)| on_ground(view, &ground, *page, *area));
        Some((places.reduce(|all, place| all.union(&place))?, ground.area))
    }

    // ---- The bar above the pages ----

    fn measure_words(&mut self, window: &Window) {
        self.pdfs.widths.get_or_insert_with(|| WORDS.map(|words| words.map(|words| text_width(words, window))));
    }

    /// The buttons on the bar of a card and where they are, in unscaled units from the top left of the card's body.
    fn pdf_buttons(&self, card: usize) -> Vec<(Press, crate::canvas::camera::Rect, bool)> {
        let width = self.cards[card].live().body().w;
        let Some(widths) = self.pdfs.widths else { return vec![] };
        let has_failed = self.pdfs.open.get(&self.cards[card].id).is_some_and(|pdf| pdf.has_failed);
        if self.cards[card].is_transcribing {
            return vec![(Press::Cancel, crate::canvas::camera::Rect { x: width - 8. - 56., y: 6., w: 56., h: 22. }, true)];
        }
        let zoom = 26. + 1. + 44. + 1. + 26.;
        let room = (width - 16. - zoom - 12.) / 2.;
        // Without room for its words, a button is only its picture.
        let wide = |words: f32| if 18. + 13. + 5. + words + 2. <= room { (18. + 13. + 5. + words + 2., true) } else { (26., false) };
        let rect = |x: f32, w: f32| crate::canvas::camera::Rect { x, y: 4., w, h: 26. };
        let (area, area_words) = wide(widths[0][0]);
        let mut buttons = vec![(Press::Area, rect(8., area), area_words)];
        let left = (width - zoom) / 2.;
        if !has_failed {
            buttons.extend([(Press::Smaller, rect(left, 26.), false), (Press::Whole, rect(left + 27., 44.), true), (Press::Larger, rect(left + 72., 26.), false)]);
        }
        if self.can_transcribe(card) {
            let (text, text_words) = wide(widths[1][0]);
            buttons.push((Press::Text, rect(width - 8. - text, text), text_words));
        }
        buttons
    }

    fn pdf_button_at(&self, card: usize, surface: Surface, at: Point<Pixels>) -> Option<Press> {
        if surface == Surface::Reader || self.cards[card].bar() == 0. || self.cards[card].live().is_collapsed {
            return None;
        }
        let (body, (x, y)) = (self.cards[card].live().body(), self.camera_of(card).to_canvas_view(at.x.into(), at.y.into()));
        let top = body.y - self.cards[card].bar();
        self.pdf_buttons(card).into_iter().find(|(_, rect, _)| rect.contains(x - body.x, y - top)).map(|(press, ..)| press)
    }

    /// Presses the button on the bar of a card that is under the pointer. Returns whether there is one.
    pub(super) fn press_pdf_button(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some((card, super::Part::Body)) = self.hit(at) else { return false };
        let surface = self.pdf_surface(card);
        let Some(press) = self.pdf_button_at(card, surface, at) else { return false };
        // The field at a selection stays open while the pages are zoomed.
        if matches!(press, Press::Area | Press::Text) {
            self.popup = None;
        }
        self.selected_card = Some(self.cards[card].id.clone());
        self.raise(card);
        self.press_pdf(card, surface, press, cx);
        true
    }

    fn press_pdf(&mut self, card: usize, surface: Surface, press: Press, cx: &mut Context<Self>) {
        let zoom = self.pdf_view(card, surface).map_or(1., |view| view.zoom);
        match press {
            Press::Smaller => self.zoom_pdf(card, surface, zoom * 0.8, None, cx),
            Press::Larger => self.zoom_pdf(card, surface, zoom * 1.25, None, cx),
            Press::Whole => self.zoom_pdf(card, surface, 1., None, cx),
            Press::Area => {
                if let Some(pdf) = self.pdfs.open.get_mut(&self.cards[card].id) {
                    pdf.draws_area = if pdf.draws_area == Some(surface) { None } else { Some(surface) };
                }
            }
            Press::Text => self.start_transcription(card, cx),
            Press::Cancel => self.stop_transcription(card, cx),
        }
        cx.notify();
    }

    /// The bar for the PDF in the reader. It stands between the other bars, above its pane.
    pub(super) fn pdf_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.reader.is_shown {
            return None;
        }
        let theme = *cx.global::<Theme>();
        let frames = self.reader.stage.frames();
        let index = (0..self.reader.panes.len()).find(|index| self.index_of(&self.reader.panes[*index].id).is_some_and(|card| self.cards[card].bar() > 0.) && frames[*index].fold() < 0.5)?;
        let card = self.index_of(&self.reader.panes[index].id)?;
        if let Some(words) = self.transcription_words(card) {
            let cancel = taskbar::button("cancel-text-version", "Cancel", &theme).h(px(22.)).border_1().border_color(theme.border).child("Cancel").on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.stop_transcription(card, cx)));
            let bar = taskbar::pill(&theme).text_size(px(11.)).gap(px(12.)).child(words).child(cancel);
            return Some(div().absolute().top_0().left_0().right_0().flex().justify_center().child(bar).into_any_element());
        }
        let pdf = self.pdfs.open.get(&self.cards[card].id)?;
        let widths = self.pdfs.widths?;
        let zoom = self.pdf_view(card, Surface::Reader).map_or(1., |view| view.zoom);
        let can_transcribe = self.can_transcribe(card);
        let button = |press: Press, label: &'static str, words: Option<SharedString>, color: Hsla| {
            taskbar::button(label, label, &theme)
                .text_color(color)
                .h(px(26.))
                .when(press != Press::Whole, |button| button.child(svg().path(press.icon()).size(px(13.)).text_color(color)))
                .children(words)
                .on_click(cx.listener(move |canvas_view, _, _, cx| {
                    if let Some(card) = canvas_view.reader.panes.get(index).and_then(|pane| canvas_view.index_of(&pane.id)) {
                        canvas_view.press_pdf(card, Surface::Reader, press, cx);
                    }
                }))
        };
        let is_drawing = pdf.draws_area == Some(Surface::Reader);
        let words = |long: f32| 18. + 13. + 5. + long;
        let zoom_width = if pdf.has_failed { 100. } else { 98. };
        let width = 22. + words(widths[0][1]) + 12. + zoom_width + if can_transcribe { words(widths[1][1]) } else { 0. };
        let has_room = f32::from(self.pdfs.room.size.width) >= width;
        let labels = [0, 1].map(|which| has_room.then(|| SharedString::from(WORDS[which][1])));
        let [area_words, text_words] = labels;
        let zooms = if pdf.has_failed {
            div().text_color(theme.warn).child("PDF unavailable")
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(1.))
                .child(button(Press::Smaller, "Zoom PDF out", None, theme.faint))
                .child(button(Press::Whole, "Reset PDF zoom", Some(format!("{:.0}%", zoom * 100.).into()), theme.dim).w(px(44.)))
                .child(button(Press::Larger, "Zoom PDF in", None, theme.faint))
        };
        let bar = taskbar::pill(&theme)
            .text_size(px(11.))
            .gap(px(6.))
            .child(button(Press::Area, "Ask about an area of the PDF", area_words, if is_drawing { theme.accent } else { theme.dim }).when(is_drawing, |button| button.bg(theme.accent.opacity(0.09))))
            .child(zooms)
            .children(can_transcribe.then(|| {
                let color = if !self.has_page_reader() { theme.faint } else if pdf.source.is_scan { theme.accent } else { theme.text };
                button(Press::Text, "Turn every page into clean, searchable text while preserving figures", text_words, color).bg(color.opacity(0.06))
            }));
        let middle = self.pdf_pane(index).center().x - self.pdfs.room.left();
        let left = (middle - px(width / 2.)).min(self.pdfs.room.size.width - px(width)).max(px(0.));
        Some(div().absolute().top_0().left(left).child(bar).into_any_element())
    }

    /// Notes how much space there is between the other bars.
    pub(super) fn pdf_bar_room(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let canvas_view = cx.entity();
        div().relative().flex_1().mx(px(8.)).child(gpui::canvas(move |room, _, cx| canvas_view.update(cx, |canvas_view, cx| {
            if std::mem::replace(&mut canvas_view.pdfs.room, room) != room {
                cx.notify();
            }
        }), |_, _, _, _| {}).absolute().size_full()).children(self.pdf_bar(cx))
    }

    // ---- Painting ----

    /// Paints the bar and the pages on a card or a pinned window.
    pub(super) fn paint_pdf_card(&self, look: &Look, window: &mut Window, cx: &mut App) {
        let (card, theme) = (&self.cards[look.index], &look.theme);
        let surface = if card.pin.is_some() { Surface::Window } else { Surface::Card };
        let (body, scale) = (card.live().body(), look.camera.scale);
        if let Some(ground) = self.pdf_ground(look.index, surface).filter(|_| card.is_pdf) {
            self.paint_pages(look.index, surface, ground, theme, window);
        }
        let bar = look.camera.place_rect(super::camera::Rect { y: body.y - card.bar(), h: card.bar(), ..body });
        let pdf = self.pdfs.open.get(&card.id);
        window.paint_layer(|window| {
            window.paint_quad(fill(bar, theme.card_head));
            window.paint_quad(fill(Bounds { origin: point(bar.left(), bar.bottom() - px(scale.max(0.5))), size: size(bar.size.width, px(scale.max(0.5))) }, theme.border));
            if scale < super::BUTTONS {
                return;
            }
            let painter = TailPainter { origin: bar.origin, width: body.w, scale, theme: *theme };
            let under = self.pdf_button_at(look.index, surface, window.mouse_position()).filter(|_| self.hovered == Some(look.index));
            for (press, rect, has_words) in self.pdf_buttons(look.index) {
                let place = Bounds { origin: bar.origin + point(px(rect.x * scale), px(rect.y * scale)), size: size(px(rect.w * scale), px(rect.h * scale)) };
                if press == Press::Cancel {
                    window.paint_quad(quad(place, px(6. * scale), theme.text.opacity(if under == Some(press) { 0.04 } else { 0. }), px(scale.max(0.5)), theme.border, BorderStyle::Solid));
                    painter.words("Cancel", (rect.x + (rect.w - text_width("Cancel", window)) / 2., rect.y), (MEDIUM, 11., rect.h), theme.dim, window, cx);
                    painter.words(self.transcription_words(look.index).unwrap_or_default(), (12., 4.), (MEDIUM, 11., 26.), theme.dim, window, cx);
                    continue;
                }
                let is_on = press == Press::Area && pdf.is_some_and(|pdf| pdf.draws_area == Some(surface));
                let color = match press {
                    _ if is_on => theme.accent,
                    Press::Text if !self.has_page_reader() => theme.faint,
                    Press::Text if pdf.is_some_and(|pdf| pdf.source.is_scan) => theme.accent,
                    Press::Text => theme.text,
                    _ if under == Some(press) => theme.text,
                    Press::Smaller | Press::Larger => theme.faint,
                    _ => theme.dim,
                };
                let ground = if is_on { 0.09 } else if press == Press::Text || under == Some(press) { 0.05 } else { 0. };
                let edge = if is_on { 0.32 } else if press == Press::Text { 0.12 } else { 0. };
                window.paint_quad(quad(place, px(6. * scale), color.opacity(ground), px(scale.max(0.5)), color.opacity(edge), BorderStyle::Solid));
                let middle = if has_words { rect.x + 9. + 6.5 } else { rect.x + rect.w / 2. };
                if press == Press::Whole {
                    let zoom = self.pdf_view(look.index, surface).map_or(1., |view| view.zoom);
                    let words = format!("{:.0}%", zoom * 100.);
                    let width = text_width(&words, window);
                    painter.words(words, (rect.x + (rect.w - width) / 2., rect.y), (MEDIUM, 11., 26.), color, window, cx);
                    continue;
                }
                paint_icon(press.icon(), bar.origin + point(px(middle * scale), px((rect.y + 13.) * scale)), 13., scale, color, window, cx);
                if has_words {
                    painter.words(WORDS[usize::from(press == Press::Text)][0], (rect.x + 27., rect.y), (MEDIUM, 11., 26.), color, window, cx);
                }
            }
            self.paint_margin(look.index, white(), theme, window, cx);
            if pdf.is_some_and(|pdf| pdf.has_failed) {
                painter.words("PDF unavailable", ((body.w - text_width("PDF unavailable", window)) / 2., 4.), (MEDIUM, 11., 26.), theme.warn, window, cx);
            }
        });
    }

    /// Paints the pages in the reader.
    pub(super) fn paint_pdf_pane(&self, index: usize, theme: &Theme, window: &mut Window) {
        if let Some((card, ground)) = self.index_of(&self.reader.panes[index].id).and_then(|card| Some((card, self.pdf_ground(card, Surface::Reader)?))) {
            self.paint_pages(card, Surface::Reader, ground, theme, window);
        }
    }

    fn paint_pages(&self, card: usize, surface: Surface, ground: Ground, theme: &Theme, window: &mut Window) {
        let Some(pdf) = self.pdfs.open.get(&self.cards[card].id) else { return };
        let Some(shown) = pdf.shown.get(&surface) else { return };
        let (view, scale) = (&shown.view, ground.scale);
        let pages: Vec<(usize, Bounds<Pixels>)> = view.visible(0.).map(|page| (page, page_place(view, &ground, page, window.scale_factor()))).collect();
        window.with_content_mask(Some(ContentMask { bounds: ground.area }), |window| {
            window.paint_layer(|window| {
                let round = if surface == Surface::Reader { px(0.) } else { px(9. * scale) };
                window.paint_quad(fill(ground.area, theme.background).corner_radii(Corners { bottom_left: round, bottom_right: round, ..Default::default() }));
                for (_, place) in &pages {
                    let shadow = BoxShadow { color: theme.shadow, offset: point(px(0.), px(2. * scale)), blur_radius: px(5. * scale), spread_radius: px(0.), inset: false };
                    window.paint_drop_shadows(*place, Corners::default(), &[shadow]);
                    window.paint_quad(fill(*place, white()));
                }
                // Pictures of another size stay below until the new ones are complete.
                let mut names: Vec<&TileName> = shown.pictures.keys().collect();
                names.sort_by_key(|(tile_scale, page, ..)| shown.scales.get(*page).is_some_and(|scale| scale.to_bits() == *tile_scale));
                for name in names {
                    if let Some((_, place)) = pages.iter().find(|(page, _)| *page == name.1) {
                        let (picture, page) = (&shown.pictures[name], &view.pages[name.1]);
                        let stretch = f64::from(f32::from(place.size.width)) / (page.size().0 * f64::from_bits(name.0));
                        let at = |tile: usize| px((tile as f64 * TILE * stretch) as f32);
                        let (w, h) = (picture.size(0).width.0 as f64, picture.size(0).height.0 as f64);
                        let area = bounds(place.origin + point(at(name.2), at(name.3)), size(px((w * stretch) as f32), px((h * stretch) as f32)));
                        let _ = window.paint_image(area, area, Corners::default(), picture.clone(), 0, false);
                    }
                }
            });
            window.paint_layer(|window| {
                for (_, place) in &pages {
                    window.paint_quad(quad(*place, px(0.), theme.border.opacity(0.), px(scale.max(0.5)), theme.border, BorderStyle::Solid));
                }
                let open = self.reader.panes.iter().position(|pane| pane.id == self.cards[card].id).and_then(|index| self.reader.panes.get(index + 1)).map(|pane| pane.id.as_str());
                for child in self.pdf_marks(card) {
                    let mark = &self.cards[child];
                    let is_lit = surface == Surface::Reader && (self.reader.mark == Some(child) || open == Some(mark.id.as_str()));
                    let glow = if is_lit { 1. } else { self.mark_glow(child) };
                    self.paint_mark(child, view, &ground, glow, theme, window);
                }
                if let Some((_, quads)) = pdf.selected.as_ref().filter(|selected| selected.surface == surface).and_then(|_| pdf.selection()) {
                    for (page, quads) in quads {
                        quads.iter().for_each(|quad| paint_quad(view, &ground, page, quad, theme.accent.opacity(0.32), None, window));
                    }
                }
            });
            self.paint_area(card, surface, view, &ground, theme, window);
            window.paint_layer(|window| paint_bars(view, &ground, theme, window));
        });
    }

    fn paint_mark(&self, child: usize, view: &View, ground: &Ground, glow: f32, theme: &Theme, window: &mut Window) {
        let (card, wash) = (&self.cards[child], self.wash_of(child));
        let (inside, edge) = if card.is_note {
            (between(theme.note_highlight, theme.text.opacity(0.15), glow), between(theme.note_ink.opacity(0.48), theme.note_ink, glow))
        } else {
            let share = |calm: f32, lit: f32| theme.accent.opacity(calm + (lit - calm) * glow);
            (share(if wash == Wash::Waiting { 0.09 } else { 0.18 }, 0.3), share(0.32, 0.55))
        };
        let line = (wash != Wash::Reaction).then_some((edge, if wash == Wash::Waiting { BorderStyle::Dashed } else { BorderStyle::Solid }));
        for (number, quads) in &card.marks.as_ref().expect("it has marks").0 {
            if let Some(page) = view.visible(0.).find(|page| view.pages[*page].number == *number) {
                quads.iter().for_each(|quad| paint_quad(view, ground, page, quad, inside, line, window));
            }
        }
    }

    /// The area that is being drawn, or that the open field is about. The rest of its page is darker.
    fn paint_area(&self, card: usize, surface: Surface, view: &View, ground: &Ground, theme: &Theme, window: &mut Window) {
        let drawn = match &self.drag {
            Drag::Page { card: other, surface: on, act: Act::Area { page, from, to } } if *other == card && *on == surface => Some((*page, view.pages[*page].quad(from[0], from[1], to[0], to[1]))),
            _ => None,
        };
        let settled = || self.popup.as_ref().filter(|popup| popup.is_on(&self.cards[card].id)).and_then(|popup| popup.page_area(surface));
        let is_settled = drawn.is_none();
        let Some((page, area)) = drawn.and_then(|(page, quad)| Some((page, around(quad)?))).or_else(settled) else { return };
        let whole = page_place(view, ground, page, window.scale_factor());
        let place = on_ground(view, ground, page, area);
        let dark = black().opacity(if is_settled { 0.14 } else { 0.26 });
        window.paint_layer(|window| {
            let strips = [
                Bounds::from_corners(whole.origin, point(whole.right(), place.top())),
                Bounds::from_corners(point(whole.left(), place.bottom()), whole.bottom_right()),
                Bounds::from_corners(point(whole.left(), place.top()), point(place.left(), place.bottom())),
                Bounds::from_corners(point(place.right(), place.top()), point(whole.right(), place.bottom())),
            ];
            strips.into_iter().for_each(|strip| window.paint_quad(fill(strip, dark)));
            let inside = theme.accent.opacity(if is_settled { 0.08 } else { 0. });
            window.paint_quad(quad(place, px(2.), inside, px(1.5), theme.accent, BorderStyle::Solid));
            // Two corners stand out.
            let (long, thick) = (px(8.), px(2.));
            let (first, last) = (place.origin - point(thick, thick), place.bottom_right() + point(thick, thick));
            for corner in [
                bounds(first, size(long, thick)),
                bounds(first, size(thick, long)),
                Bounds::from_corners(point(last.x - long, last.y - thick), last),
                Bounds::from_corners(point(last.x - thick, last.y - long), last),
            ] {
                window.paint_quad(fill(corner, theme.accent));
            }
        });
    }
}

impl Shown {
    fn move_to(&mut self, y: f64, is_instant: bool) {
        let to = y.clamp(0., self.view.overflow().1);
        if is_instant { self.view.scroll.1 = to } else { self.glide = Some((self.view.scroll.1, to, Instant::now())) }
    }
}

fn shown_page(pdf: &Pdf, surface: Surface, at: PagePoint) -> bool {
    pdf.shown.get(&surface).is_some_and(|shown| shown.view.at(at).is_some())
}

/// The parts of the pages that belong on the screen, the ones in sight first, with a little more above and below.
fn tiles(view: &View, scales: &[f64], screen: f64) -> Vec<Tile<TileName>> {
    let mut tiles = vec![];
    for margin in [0., 0.5] {
        let (top, bottom) = (-margin * view.size.1, (1. + margin) * view.size.1);
        for index in view.visible(margin) {
            let (page, frame, scale) = (&view.pages[index], view.frames[index], scales[index]);
            let (w, h) = page.size();
            let (width, height) = ((w * scale).round().max(1.), (h * scale).round().max(1.));
            let (left, above) = (frame.x - view.scroll.0, frame.y - view.scroll.1);
            let range = |from: f64, to: f64, whole: f64| ((from * screen).clamp(0., whole - 1.) / TILE) as usize..=((to * screen).clamp(0., whole - 1.) / TILE) as usize;
            for row in range(top - above, bottom - above, height) {
                for column in range(-left, view.size.0 - left, width) {
                    let (x, y) = (column as f64 * TILE, row as f64 * TILE);
                    let tile = Tile { name: (scale.to_bits(), index, column, row), page: page.clone(), scale, area: [x, y, TILE.min(width - x), TILE.min(height - y)] };
                    if !tiles.contains(&tile) {
                        tiles.push(tile);
                    }
                }
            }
        }
    }
    tiles
}

/// Where a page is in the window. Its corner is on a whole pixel, so that its letters are sharp.
fn page_place(view: &View, ground: &Ground, page: usize, screen: f32) -> Bounds<Pixels> {
    let frame = view.frames[page];
    let origin = ground.place([frame.x - view.scroll.0, frame.y - view.scroll.1]);
    let whole = |at: Pixels| px((f32::from(at) * screen).round() / screen);
    bounds(point(whole(origin.x), whole(origin.y)), size(px(frame.w as f32 * ground.scale), px(frame.h as f32 * ground.scale)))
}

/// Where an area of a page is in the window.
fn on_ground(view: &View, ground: &Ground, page: usize, [x0, y0, x1, y1]: [f64; 4]) -> Bounds<Pixels> {
    let [left, top, right, bottom] = around([view.on_view(page, [x0, y0]), view.on_view(page, [x1, y1])]).expect("there are two points");
    Bounds::from_corners(ground.place([left, top]), ground.place([right, bottom]))
}

fn paint_quad(view: &View, ground: &Ground, page: usize, corners: &Quad, inside: Hsla, line: Option<(Hsla, BorderStyle)>, window: &mut Window) {
    let is_straight = (0..4).all(|at| {
        let (a, b) = (corners[at], corners[(at + 1) % 4]);
        (a[0] - b[0]).abs() < 0.01 || (a[1] - b[1]).abs() < 0.01
    });
    if is_straight {
        let place = on_ground(view, ground, page, around(*corners).expect("there are four corners"));
        let (color, style) = line.unwrap_or((inside, BorderStyle::Solid));
        return window.paint_quad(quad(place, px(0.), inside, px(if line.is_some() { 0.75 } else { 0. }), color, style));
    }
    let places = corners.map(|corner| ground.place(view.on_view(page, corner)));
    let mut path = PathBuilder::fill();
    path.move_to(places[0]);
    places[1..].iter().for_each(|place| path.line_to(*place));
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, inside);
    }
}

fn paint_bars(view: &View, ground: &Ground, theme: &Theme, window: &mut Window) {
    let ((w, h), overflow) = (ground.size(), view.overflow());
    let bar = |size: f64, overflow: f64, scroll: f64| (overflow > 0.).then(|| {
        let length = (size * size / (size + overflow)).max(24.);
        ((size - length) * scroll / overflow + 2.5, length - 5.)
    });
    let color = theme.text.opacity(0.18);
    let mut paint = |x: f64, y: f64, w: f64, h: f64| {
        let place = Bounds::from_corners(ground.place([x, y]), ground.place([x + w, y + h]));
        window.paint_quad(fill(place, color).corner_radii(px(2.5 * ground.scale)));
    };
    if let Some((at, length)) = bar(h, overflow.1, view.scroll.1) {
        paint(w - 7.5, at, 5., length);
    }
    if let Some((at, length)) = bar(w, overflow.0, view.scroll.0) {
        paint(at, h - 7.5, length, 5.);
    }
}

fn text_width(words: &str, window: &Window) -> f32 {
    let mut face = font(".SystemUIFont");
    face.weight = MEDIUM;
    let run = TextRun { len: words.len(), font: face, color: black(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(words.to_string().into(), px(11.), &[run], None).width().into()
}

