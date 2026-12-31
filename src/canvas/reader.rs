//! The reader: the documents from the start of the tree to the one a person reads, beside each other.

use super::{
    CanvasView, Drag,
    camera::Rect,
    attached::ROW,
    card::{self, em_for, plain},
    view::TextView,
};
use crate::{
    composer::Composer,
    book::Document,
    settings::questions,
    motion::Fade,
    text::{
        layout::{Paint, Room, Shape, TextLayout, lay_out},
        markdown::{BODY, ParsedText, Face, Ink, Style, Weight},
    },
    trail::{Frame, Stage},
};
use gpui::{App, Bounds, Context, FocusHandle, Entity, MouseDownEvent, Pixels, Point, ScrollEvent, Subscription, Window, WindowTextSystem, bounds, point, px, size};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// The size of a document's text in the reader.
pub(super) const EM: f32 = 17.;
/// The widest a text gets.
const COLUMN: f32 = 800.;
/// The space above the reader for the buttons of the window.
pub(super) const TOP: f32 = 62.;
/// The bar at the top of a pane.
pub(super) const BAR: f32 = 44.;
/// Below the bar there is the line at the top of the reader and the space before a text, or before the question above it.
const BELOW_BAR: f32 = 9.;
const BEFORE_STRIP: f32 = 13.;
/// The space above and below the words of the question, beside its line.
const STRIP_PAD: f32 = 2.;
/// The space above the field at the end of a document, and below it.
const FOOT: (f32, f32) = (48., 36.);
/// The room for the scroll bar at the right of a text.
pub(super) const GUTTER: f32 = 10.;
/// The question is cut after this many lines.
const STRIP_LINES: usize = 4;
const GLIDE: Duration = Duration::from_millis(240);
const RISE: Duration = Duration::from_millis(200);
const SETTLE: Duration = Duration::from_millis(160);
/// The reader is this much smaller where its movement starts and ends.
const LIFTED: f32 = 0.965;
pub(super) const LEAVE: Duration = Duration::from_millis(160);
const BAR_FADE: Duration = Duration::from_millis(120);

/// One document in the reader.
pub(super) struct Pane {
    pub id: String,
    pub layout: Arc<TextLayout>,
    pub width: f32,
    pub em: f32,
    /// Where the document came from: the passage and the question.
    pub strip: Option<Arc<TextLayout>>,
    /// The files of the pictures below the question.
    pub attached: Vec<String>,
    pub is_strip_open: bool,
    pub scroll: f32,
    pub shifts: Vec<f32>,
    /// The widths that the person gave to images.
    pub resized: HashMap<usize, f32>,
    pub opened_at: Instant,
    /// The ground of the bar, which hides the text that passes below it.
    pub ground: Fade,
    /// The title in the bar.
    pub heading: Fade,
    /// Whether it is the document the person is in, and whether the pointer is over it. The others are a little pale.
    pub front: Fade,
    pub pointed: Fade,
    /// The keyboard on the tab.
    pub tab: FocusHandle,
}

/// The reader rises out of its card, or settles back into it.
pub(super) struct Flight {
    /// The middle of the card in the window.
    from: Point<Pixels>,
    since: Instant,
}

/// A text that moves to a place on its own.
struct Glide {
    pane: String,
    from: f32,
    to: f32,
    since: Instant,
}

pub(super) struct Reader {
    pub is_shown: bool,
    /// The trail, from the start of the tree.
    pub panes: Vec<Pane>,
    pub stage: Stage,
    pub hovered: Option<usize>,
    /// The question at the top of this pane is under the pointer.
    pub hovered_strip: Option<usize>,
    /// The field for questions about the current document.
    pub composer: Option<(Entity<Composer>, Subscription)>,
    /// How far documents that are not open were read, by their id.
    places: HashMap<String, f32>,
    glide: Option<Glide>,
    /// The passage that the keyboard has reached, by the card that is about it.
    pub mark: Option<usize>,
    /// How tall the field for questions is now.
    pub field_height: f32,
    /// The reader is appearing or going away.
    pub flight: Option<Flight>,
    /// Panes that were closed and fade away where they were.
    pub leaving: Vec<(Pane, Frame, Instant)>,
}

impl Reader {
    pub fn new() -> Reader {
        Reader { is_shown: false, panes: vec![], stage: Stage::new(1280.), hovered: None, hovered_strip: None, composer: None, places: HashMap::new(), glide: None, mark: None, field_height: 80., flight: None, leaving: vec![] }
    }

    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.panes.iter().position(|pane| pane.id == id)
    }

    fn column(&self) -> f32 {
        COLUMN.min((self.stage.pane_width() - 180.).max(self.stage.metrics.column))
    }
}

impl Pane {
    pub fn layout_width(&self) -> f32 {
        self.width
    }

    /// The height of the question above the text, with the space around it.
    fn strip_height(&self) -> f32 {
        self.strip.as_ref().map_or(0., |strip| 2. * STRIP_PAD + self.strip_shown(strip) + if self.is_cut() { 18. } else { 0. } + if self.attached.is_empty() { 0. } else { ROW } + 26.)
    }

    /// Whether the question is longer than what is shown at first.
    pub fn is_cut(&self) -> bool {
        self.strip.as_ref().is_some_and(|strip| strip.lines.len() > STRIP_LINES)
    }

    pub fn strip_shown(&self, strip: &TextLayout) -> f32 {
        if self.is_strip_open { strip.height } else { strip.lines.iter().take(STRIP_LINES).map(|line| line.height).sum() }
    }

    /// Where the text starts, from the top of the pane before it is scrolled.
    pub fn text_top(&self) -> f32 {
        BAR + if self.strip.is_some() { BEFORE_STRIP } else { BELOW_BAR } + self.strip_height()
    }
}

impl CanvasView {
    /// The panes on the screen, without the space above them.
    pub(super) fn reader_area(&self) -> Bounds<Pixels> {
        let top = px(TOP).min(self.area.size.height);
        bounds(self.area.origin + point(px(0.), top), size(self.area.size.width, self.area.size.height - top))
    }

    pub(super) fn pane_area(&self, frame: &Frame) -> Bounds<Pixels> {
        let area = self.reader_area();
        let (scale, _) = self.flight();
        let area = bounds(area.origin + point(px(frame.x), px(0.)), size(px(frame.width), area.size.height));
        bounds(self.in_flight(area.origin), size(area.size.width * scale, area.size.height * scale))
    }

    /// How large the reader is and how much of it can be seen while it rises out of its card or settles back into it.
    pub(super) fn flight(&self) -> (f32, f32) {
        let Some(flight) = &self.reader.flight else { return (1., if self.reader.is_shown { 1. } else { 0. }) };
        let share = |time: Duration| crate::motion::flight(flight.since.elapsed().as_secs_f32() / time.as_secs_f32());
        let seen = if self.reader.is_shown { share(RISE) } else { 1. - share(SETTLE) };
        (LIFTED + (1. - LIFTED) * seen, seen)
    }

    /// Where a point of the reader is while the reader moves.
    pub(super) fn in_flight(&self, at: Point<Pixels>) -> Point<Pixels> {
        let (scale, _) = self.flight();
        self.reader.flight.as_ref().map_or(at, |flight| flight.from + (at - flight.from) * scale)
    }

    fn rise(&mut self, card: Option<Bounds<Pixels>>, cx: &Context<Self>) {
        let area = self.area;
        // A card that cannot be seen has no place to rise from. Then it is the middle of the window.
        let from = card.unwrap_or(area).center();
        let from = point(from.x.clamp(area.left(), area.right()), from.y.clamp(area.top(), area.bottom()));
        self.reader.flight = (!cx.reduce_motion()).then(|| Flight { from, since: Instant::now() });
    }

    fn card_area(&self, card: usize) -> Bounds<Pixels> {
        self.camera_of(card).place_rect(self.cards[card].live().frame())
    }

    /// The text of a document in the reader.
    pub(super) fn pane_view(&self, index: usize) -> TextView<'_> {
        let pane = &self.reader.panes[index];
        self.view_of(pane, &self.reader.stage.frames()[index])
    }

    pub(super) fn view_of<'a>(&self, pane: &'a Pane, frame: &Frame) -> TextView<'a> {
        let (area, (scale, _)) = (self.pane_area(frame), self.flight());
        let left = (frame.width - self.gutter(&pane.id, pane.strip.is_some()) - pane.width) / 2.;
        let origin = area.origin + point(px(left * scale), px((pane.text_top() - pane.scroll) * scale));
        TextView { layout: &pane.layout, shifts: &pane.shifts, origin, scale, clip: area }
    }

    /// Where the column of a pane starts in the window: above the question.
    pub(super) fn column_top(&self, index: usize) -> Pixels {
        self.pane_view(index).origin.y - px(self.reader.panes[index].strip_height())
    }

    pub(super) fn tail_height(&self, id: &str) -> f32 {
        self.index_of(id).map_or(0., |card| self.cards[card].tail.height(self.cards[card].is_empty()))
    }

    fn is_pdf_pane(&self, index: usize) -> bool {
        self.index_of(&self.reader.panes[index].id).is_some_and(|card| self.cards[card].is_pdf)
    }

    /// The room for the scroll bar beside a text. The pages of a PDF that fill the pane have their own.
    pub(super) fn gutter(&self, id: &str, has_strip: bool) -> f32 {
        let is_pdf = self.index_of(id).is_some_and(|card| self.cards[card].is_pdf);
        if is_pdf && !has_strip { 0. } else { GUTTER }
    }

    /// Whether a PDF takes the whole pane. Under the question it was opened for, it has only the rest.
    pub(super) fn fills_pane(&self, index: usize) -> bool {
        self.is_pdf_pane(index) && self.reader.panes[index].strip.is_none()
    }

    /// The part of a pane that shows the pages of a PDF, above the field for questions.
    pub(super) fn pdf_pane(&self, index: usize) -> Bounds<Pixels> {
        let area = self.pane_area(&self.reader.stage.frames()[index]);
        let above = if self.fills_pane(index) { px(0.) } else { px(self.reader.panes[index].text_top()) };
        let height = (px(self.foot_top(index)) - px(10.) - above).max(px(0.));
        bounds(area.origin + point(px(0.), above), size(area.size.width, height))
    }

    /// Where the field for questions stands in a pane that is scrolled. Below a PDF it stays at the bottom.
    pub(super) fn foot_top(&self, index: usize) -> f32 {
        let pane = &self.reader.panes[index];
        if self.is_pdf_pane(index) {
            return f32::from(self.reader_area().size.height) - self.reader.field_height - 14.;
        }
        pane.text_top() + pane.layout.height + self.tail_height(&pane.id) + FOOT.0 - pane.scroll
    }

    fn overflow_of(&self, index: usize, cx: &Context<Self>) -> f32 {
        let field = self.reader.composer.as_ref().map_or(80., |(composer, _)| f32::from(composer.read(cx).height).max(72.));
        let height = self.foot_top(index) + self.reader.panes[index].scroll + field + FOOT.1;
        (height - f32::from(self.reader_area().size.height)).max(0.)
    }

    pub(super) fn scroll_pane(&mut self, index: usize, by: f32, cx: &mut Context<Self>) -> bool {
        let overflow = self.overflow_of(index, cx);
        let pane = &mut self.reader.panes[index];
        let before = pane.scroll;
        pane.scroll = (pane.scroll + by).clamp(0., overflow);
        pane.scroll != before
    }

    fn current_pane(&self) -> Option<usize> {
        self.reader.index_of(&self.current)
    }

    /// Opens a document in the reader. If it is on the trail, the trail moves to it. Otherwise the way to it becomes the trail.
    pub(super) fn open_in_reader(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.index_of(id).is_none_or(|card| self.cards[card].is_docked) {
            return;
        }
        let was_shown = self.reader.is_shown;
        self.reader.is_shown = true;
        self.popup = None;
        self.reader.stage.reduces_motion = cx.reduce_motion();
        self.reader.stage.resize(self.area.size.width.into(), self.current_pane().unwrap_or(0));
        self.prune_trail(cx);
        if self.reader.stage.is_alone {
            self.reader.stage.set_alone(false, 0);
        }
        self.show_in_trail(id, None, !was_shown, window, cx);
        self.set_current(id, window, cx);
        if let Some(card) = self.index_of(id) {
            self.engage(card, cx);
        }
        if !was_shown {
            if let Some(card) = self.index_of(id) {
                self.engage(card, cx);
            }
            // Every document opens where its card was read to.
            for index in 0..self.reader.panes.len() {
                if let Some(card) = self.index_of(&self.reader.panes[index].id) {
                    let card = &self.cards[card];
                    let place = card.layout.place_at(card.scroll);
                    let pane = &mut self.reader.panes[index];
                    pane.scroll = if card.scroll > 0. { pane.text_top() - BAR + pane.layout.height_of(place) } else { 0. };
                }
                self.scroll_pane(index, 0., cx);
            }
            let card = self.index_of(id).map(|card| self.card_area(card));
            self.rise(card, cx);
        }
        self.save_soon(true, cx);
        cx.notify();
    }

    /// Goes back to the canvas view, which shows every card where its document was read to.
    pub(super) fn close_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.reader.is_shown, false) {
            return;
        }
        (self.popup, self.selection) = (None, None);
        for pane in &self.reader.panes {
            if let Some(card) = self.cards.iter_mut().find(|card| card.id == pane.id) {
                let above = pane.scroll - (pane.text_top() - BAR);
                card.scroll = if above > 0. { card.layout.height_of(pane.layout.place_at(above)) } else { 0. };
                card.scroll_by(0.);
            }
        }
        self.reader.leaving.clear();
        let card = self.index_of(&self.current);
        if let Some(card) = card {
            self.raise(card);
            // The person may have moved on to another card. The canvas view goes there now, while the reader still covers it.
            if !self.can_be_seen(card) {
                (self.camera, self.glide) = (self.camera_for(card), None);
            }
            self.flash = Some((card, Instant::now() + if cx.reduce_motion() { Duration::ZERO } else { SETTLE }));
        }
        self.warm(self.current.clone());
        self.rise(card.map(|card| self.card_area(card)), cx);
        window.focus(&self.focus, cx);
        self.save_soon(true, cx);
        cx.notify();
    }

    /// Whether enough of a card is in the window to find it.
    fn can_be_seen(&self, card: usize) -> bool {
        let area = self.camera.place_rect(self.cards[card].frame());
        let seen = area.intersect(&self.area).size;
        let (all, seen) = (f32::from(area.size.width) * f32::from(area.size.height), f32::from(seen.width).max(0.) * f32::from(seen.height).max(0.));
        seen / all >= 0.3
    }

    /// Shows a new answer beside its source, which stays where it is.
    pub(super) fn open_beside(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let parent = self.index_of(id).and_then(|card| self.cards[card].parent.clone()).filter(|parent| self.reader.is_shown && self.reader.index_of(parent).is_some());
        let Some(parent) = parent else { return };
        if self.reader.stage.is_alone {
            self.reader.stage.set_alone(false, 0);
        }
        self.show_in_trail(id, Some(&parent), false, window, cx);
        // In a narrow window the answer waits as a tab, and the person stays with the source.
        let current = if self.reader.stage.open_count() > 1 { id } else { &parent };
        self.set_current(current, window, cx);
    }

    fn show_in_trail(&mut self, id: &str, keep: Option<&str>, is_instant: bool, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.reader.index_of(id);
        if known.is_none() {
            let trail = self.canvas.as_ref().map_or(vec![], |canvas| canvas.trail(id).iter().map(|document| document.id.clone()).collect());
            self.set_trail(trail, window, cx);
        }
        let (Some(index), stage) = (self.reader.index_of(id), &self.reader.stage) else { return };
        let open = stage.open_count();
        let mut p = if known.is_none() { (index + 1).saturating_sub(open) as f32 } else { crate::trail::reveal(index, stage.position(), self.reader.panes.len(), open) };
        // An answer that opens never pushes its source out of view.
        if let Some(keep) = keep.and_then(|keep| self.reader.index_of(keep)) {
            p = p.min(keep as f32);
        }
        self.reader.stage.move_to(p, is_instant);
    }

    /// Makes `ids` the trail. Panes that stay keep everything.
    fn set_trail(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let shared = ids.iter().zip(&self.reader.panes).take_while(|(id, pane)| **id == pane.id).count();
        self.drop_panes(shared, !cx.reduce_motion());
        self.reader.stage.set_count(ids.len());
        // The width of a pane follows from how many there are.
        let position = self.reader.stage.position();
        self.reader.stage.move_to(position, false);
        let system = window.text_system().clone();
        for id in ids.into_iter().skip(shared) {
            if let Some(pane) = self.make_pane(&id, &system, cx) {
                self.reader.panes.push(pane);
            }
        }
        cx.notify();
    }

    fn drop_panes(&mut self, from: usize, moves: bool) {
        let frames = self.reader.stage.frames();
        for (pane, frame) in self.reader.panes.drain(from.min(self.reader.panes.len())..).zip(frames.into_iter().skip(from)) {
            self.reader.places.insert(pane.id.clone(), pane.scroll);
            if moves && self.reader.is_shown {
                self.reader.leaving.push((pane, frame, Instant::now()));
            }
        }
        self.reader.stage.set_count(self.reader.panes.len());
    }

    fn make_pane(&self, id: &str, system: &WindowTextSystem, cx: &App) -> Option<Pane> {
        let document = self.canvas.as_ref()?.document(id)?;
        let (width, em) = (self.reader.column(), em_for(EM, document.font_scale));
        let layout = Arc::new(lay_out(self.cards[self.index_of(id)?].parsed.clone(), Room { width, em, sizes: Some(&self.content.pictures.sizes), resized: None }, system));
        Some(Pane {
            id: id.to_string(),
            shifts: vec![0.; layout.wides.len()],
            resized: HashMap::new(),
            layout,
            width,
            em,
            strip: strip(document, width, em, system),
            attached: card::attached(document),
            is_strip_open: false,
            scroll: self.reader.places.get(id).copied().unwrap_or(0.),
            opened_at: Instant::now(),
            ground: Fade::new(false, BAR_FADE),
            heading: Fade::new(false, BAR_FADE),
            front: Fade::new(id == self.current, BAR_FADE),
            pointed: Fade::new(false, BAR_FADE),
            tab: cx.focus_handle(),
        })
    }

    /// Removes documents that no longer exist from the trail.
    pub(super) fn prune_trail(&mut self, cx: &mut Context<Self>) {
        let gone = self.reader.panes.iter().position(|pane| !self.cards.iter().any(|card| card.id == pane.id));
        if let Some(gone) = gone {
            self.drop_panes(gone, !cx.reduce_motion());
            let position = self.reader.stage.position();
            self.reader.stage.move_to(position, false);
            cx.notify();
        }
    }

    /// Lays out panes again whose width, text size or text has changed. The line at the top stays at the top.
    pub(super) fn fit_panes(&mut self, window: &Window) {
        let column = self.reader.column();
        let system = window.text_system().clone();
        for index in 0..self.reader.panes.len() {
            let Some(card) = self.index_of(&self.reader.panes[index].id) else { continue };
            let (parsed, em) = (&self.cards[card].parsed, em_for(EM, self.cards[card].text_scale));
            let pane = &mut self.reader.panes[index];
            if pane.width == column && pane.em == em && Arc::ptr_eq(&pane.layout.parsed, parsed) {
                continue;
            }
            let layout = Arc::new(lay_out(parsed.clone(), Room { width: column, em, sizes: Some(&self.content.pictures.sizes), resized: Some(&pane.resized) }, &system));
            let document = self.canvas.as_ref().and_then(|canvas| canvas.document(&pane.id));
            if (pane.width, pane.em) != (column, em) {
                pane.set_strip(document.and_then(|document| strip(document, column, em, &system)));
            }
            pane.set_layout(layout, column, em);
        }
    }

    /// Shows another question and another text in a pane. The text itself is laid out with the next frame.
    pub(super) fn refresh_pane(&mut self, id: &str, system: &WindowTextSystem) {
        let (Some(index), Some(document)) = (self.reader.index_of(id), self.canvas.as_ref().and_then(|canvas| canvas.document(id))) else { return };
        let pane = &mut self.reader.panes[index];
        (pane.strip, pane.attached, pane.is_strip_open) = (strip(document, pane.width, pane.em, system), card::attached(document), false);
        if document.is_pending {
            pane.scroll = 0.;
        }
    }

    pub(super) fn set_current(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.current != id {
            (self.current, self.reader.mark) = (id.to_string(), None);
            self.save_soon(true, cx);
        }
        if self.reader.is_shown && self.popup.is_none() {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// Closes a pane and everything after it.
    pub(super) fn close_pane(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == 0 || index >= self.reader.panes.len() {
            return;
        }
        let was_current = self.current_pane().is_none_or(|current| current >= index);
        self.drop_panes(index, !cx.reduce_motion());
        let position = self.reader.stage.position();
        self.reader.stage.move_to(position, false);
        if was_current {
            let id = self.reader.panes[index - 1].id.clone();
            self.set_current(&id, window, cx);
        }
        self.save_soon(true, cx);
        cx.notify();
    }

    /// Shows one document without the others, or the trail again.
    pub(super) fn toggle_alone(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let is_alone = !self.reader.stage.is_alone;
        if index >= self.reader.panes.len() || (is_alone && self.reader.panes.len() < 2) {
            return;
        }
        let id = self.reader.panes[index].id.clone();
        self.set_current(&id, window, cx);
        self.reader.stage.set_alone(is_alone, index);
        self.save_soon(true, cx);
    }

    pub(super) fn reveal_pane(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.reader.panes[index].id.clone();
        self.reader.stage.reveal(index);
        self.set_current(&id, window, cx);
        self.save_soon(true, cx);
    }

    /// Escape in the reader always returns to the canvas view. In the canvas view it puts away a tool, or else leaves the selected card.
    pub(super) fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_tool = self.stop_area(cx) | self.stop_selecting(cx);
        if self.reader.is_shown {
            self.close_reader(window, cx);
        } else if !had_tool {
            self.selected_card = None;
            cx.notify();
        }
    }

    pub(super) fn step_pane(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.current_pane().and_then(|current| current.checked_add_signed(by)).filter(|next| *next < self.reader.panes.len());
        if let Some(next) = next {
            self.reveal_pane(next, window, cx);
        }
    }

    /// The branches of a card that are about a passage, in the order of the text.
    pub(super) fn marks_of(&self, card: usize) -> Vec<(usize, usize)> {
        if self.cards[card].is_pdf {
            return self.pdf_marks(card).into_iter().enumerate().collect();
        }
        let mut marks: Vec<(usize, usize)> = self.children[card].iter().filter_map(|child| Some((self.cards[*child].anchor.as_ref()?.range.start, *child))).collect();
        marks.sort();
        marks
    }

    pub(super) fn step_mark(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(card) = self.index_of(&self.current) else { return };
        let marks = self.marks_of(card);
        let Some(last) = marks.len().checked_sub(1) else { return };
        let at = self.reader.mark.and_then(|mark| marks.iter().position(|(_, child)| *child == mark));
        let next = at.map_or(if by > 0 { 0 } else { last }, |at| at.saturating_add_signed(by).min(last));
        self.reader.mark = Some(marks[next].1);
        self.scroll_to_mark(marks[next].1, 0.42, true, cx);
        cx.notify();
    }

    /// Scrolls the pane of a card's parent until the passage the card is about stands at a share of its height.
    fn scroll_to_mark(&mut self, card: usize, share: f32, is_instant: bool, cx: &mut Context<Self>) {
        let Some(index) = self.cards[card].parent.as_deref().and_then(|parent| self.reader.index_of(parent)) else { return };
        if self.is_pdf_pane(index) {
            return self.show_pdf_mark(card, share.into(), is_instant || self.reader.stage.reduces_motion, cx);
        }
        let Some((_, y, ..)) = self.cards[card].anchor.as_ref().and_then(|anchor| self.reader.panes[index].layout.area(&anchor.range)) else { return };
        let pane = &self.reader.panes[index];
        let to = (pane.text_top() + y - f32::from(self.reader_area().size.height) * share).clamp(0., self.overflow_of(index, cx));
        if is_instant || self.reader.stage.reduces_motion {
            self.reader.panes[index].scroll = to;
        } else {
            self.reader.glide = Some(Glide { pane: pane.id.clone(), from: pane.scroll, to, since: Instant::now() });
        }
    }

    /// Goes to the passage that a document is about.
    pub(super) fn jump_to_source(&mut self, id: &str, is_instant: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.index_of(id) else { return };
        let Some(parent) = self.cards[card].parent.clone() else { return };
        match self.reader.index_of(&parent) {
            Some(index) => self.reveal_pane(index, window, cx),
            None => self.open_in_reader(&parent, window, cx),
        }
        self.scroll_to_mark(card, 0.38, is_instant, cx);
        self.flash = Some((card, Instant::now()));
    }

    /// Moves everything that moves on its own. Returns whether another frame is needed.
    pub(super) fn step_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        // A tab with the keyboard leans open as one under the pointer does.
        let keyed = self.reader.panes.iter().position(|pane| pane.tab.is_focused(window) && window.last_input_was_keyboard());
        self.reader.stage.reach(keyed);
        self.reader.stage.reduces_motion = cx.reduce_motion();
        let was_moving = self.reader.stage.is_moving();
        let mut is_moving = self.reader.stage.step(now);
        if was_moving && !is_moving {
            self.settle(window, cx);
        }
        if let Some(glide) = &self.reader.glide {
            let share = glide.since.elapsed().as_secs_f32() / GLIDE.as_secs_f32();
            if let Some(index) = self.reader.index_of(&glide.pane) {
                self.reader.panes[index].scroll = glide.from + (glide.to - glide.from) * crate::motion::ease_out(share);
            }
            if share >= 1. {
                self.reader.glide = None;
            }
            is_moving = true;
        }
        let time = if self.reader.is_shown { RISE } else { SETTLE };
        self.reader.flight = self.reader.flight.take().filter(|flight| flight.since.elapsed() < time);
        self.reader.leaving.retain(|(.., since)| since.elapsed() < LEAVE);
        for (index, pane) in self.reader.panes.iter_mut().enumerate() {
            let states = [pane.scroll > 4., pane.scroll > 64., pane.id == self.current, self.reader.hovered == Some(index)];
            for (fade, is_on) in [&mut pane.ground, &mut pane.heading, &mut pane.front, &mut pane.pointed].into_iter().zip(states) {
                fade.set(is_on, !cx.reduce_motion());
                is_moving |= fade.is_moving();
            }
        }
        is_moving || self.reader.flight.is_some() || !self.reader.leaving.is_empty()
    }

    /// A swipe may have moved the current document out of view. Then the closest open one becomes current.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let frames = self.reader.stage.frames();
        let current = self.current_pane().unwrap_or(0);
        if !frames.get(current).is_some_and(Frame::is_open) {
            let closest = (0..frames.len()).filter(|index| frames[*index].is_open()).min_by_key(|index| index.abs_diff(current));
            if let Some(closest) = closest {
                let id = self.reader.panes[closest].id.clone();
                self.set_current(&id, window, cx);
            }
        }
        self.save_soon(true, cx);
    }

    /// The part of the tail of a pane that can be clicked, in the window.
    pub(super) fn tail_button(&self, index: usize) -> Option<Bounds<Pixels>> {
        let card = self.index_of(&self.reader.panes[index].id)?;
        let view = self.pane_view(index);
        let tail = &self.cards[card].tail;
        let Rect { x, y, w, h } = tail.button()?;
        let top = view.layout.height + tail.above(self.cards[card].is_empty());
        Some(bounds(view.origin + point(px(x), px(top + y)), size(px(w), px(h))))
    }

    pub(super) fn pane_pressed(&mut self, index: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        (self.popup, self.reader.glide) = (None, None);
        if self.click_question_twice(event.click_count, window, cx) {
            return;
        }
        let id = self.reader.panes[index].id.clone();
        self.set_current(&id, window, cx);
        window.focus(&self.focus, cx);
        let Some(card) = self.index_of(&id) else { return };
        if self.tail_button(index).is_some_and(|button| button.contains(&event.position)) {
            return self.retry(&id, window, cx);
        }
        if let Some((strip, more)) = strip_place(&self.reader.panes[index], &self.pane_view(index)) {
            let pane = &mut self.reader.panes[index];
            if pane.is_cut() && more.contains(&event.position) {
                pane.is_strip_open = !pane.is_strip_open;
                return cx.notify();
            }
            if strip.contains(&event.position) {
                return self.click_question(&id, window, cx);
            }
        }
        if self.press_margin(card, event, window, cx) || self.press_figure(card, event, window, cx) {
            return cx.notify();
        }
        if self.cards[card].is_pdf {
            return self.pdf_pressed(card, event, window, cx);
        }
        if event.click_count == 2 && self.edit_answer_at(card, event.position, window, cx) {
            return;
        }
        self.start_selection(card, event);
        self.drag = Drag::Select;
        cx.notify();
    }

    /// Two fingers zoom the pages of a PDF. Text has a size of its own.
    pub(super) fn pane_pinched(&mut self, index: usize, at: Point<Pixels>, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        if let Some(card) = self.index_of(&self.reader.panes[index].id).filter(|card| self.cards[*card].is_pdf) {
            self.pdf_pinched(card, at, factor, cx);
        }
    }

    pub(super) fn pane_scrolled(&mut self, index: usize, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        self.reader.glide = None;
        let (dx, dy) = super::distance(event);
        if self.is_pdf_pane(index) {
            let Some(card) = self.index_of(&self.reader.panes[index].id) else { return };
            if event.modifiers.control {
                return self.pane_pinched(index, event.position, (dy * 0.01).exp(), window, cx);
            }
            if self.reader.stage.swiped(-dx, -dy, Instant::now(), self.pdf_has_room(card, -dx)) {
                return cx.notify();
            }
            self.pdf_scrolled(card, super::pdf::Surface::Reader, (dx, dy), cx);
            return;
        }
        let wide = self.pane_view(index).wide_at(event.position);
        let has_room = |wide: usize| {
            let pane = &self.reader.panes[index];
            if dx < 0. { pane.shifts[wide] < pane.layout.wides[wide].overflow } else { pane.shifts[wide] > 0. }
        };
        let scrolls_wide = wide.filter(|wide| has_room(*wide));
        if self.reader.stage.swiped(-dx, -dy, Instant::now(), scrolls_wide.is_some()) {
            return cx.notify();
        }
        let pane = &mut self.reader.panes[index];
        let has_moved = match scrolls_wide.filter(|_| dx.abs() > dy.abs()) {
            Some(wide) => {
                pane.shifts[wide] = (pane.shifts[wide] - dx).clamp(0., pane.layout.wides[wide].overflow);
                true
            }
            None => self.scroll_pane(index, -dy, cx),
        };
        if has_moved {
            self.save_soon(true, cx);
            cx.notify();
        }
    }

    /// Scrolls the current document with the keyboard.
    pub(super) fn scroll_current(&mut self, by: f32, cx: &mut Context<Self>) {
        self.reader.glide = None;
        if let Some(card) = self.index_of(&self.current).filter(|card| self.cards[*card].is_pdf) {
            self.pdf_scrolled(card, super::pdf::Surface::Reader, (0., -by), cx);
        } else if let Some(index) = self.current_pane()
            && self.scroll_pane(index, by, cx)
        {
            self.save_soon(true, cx);
            cx.notify();
        }
    }

    /// Whether a point of a pane can be clicked.
    pub(super) fn is_pane_button(&self, index: usize, at: Point<Pixels>) -> bool {
        self.tail_button(index).is_some_and(|button| button.contains(&at))
            || strip_place(&self.reader.panes[index], &self.pane_view(index)).is_some_and(|(strip, more)| strip.contains(&at) || (self.reader.panes[index].is_cut() && more.contains(&at)))
    }

    /// The reader's part of where the person was.
    pub(super) fn reader_state(&self, state: &mut Value) {
        let mut places: HashMap<&str, f32> = self.reader.places.iter().map(|(id, place)| (id.as_str(), *place)).collect();
        places.extend(self.reader.panes.iter().map(|pane| (pane.id.as_str(), pane.scroll)));
        places.retain(|id, place| *place > 0. && self.cards.iter().any(|card| card.id == *id));
        state["mode"] = if self.reader.is_shown { "reader" } else { "canvas" }.into();
        state["scroll"] = places.get(self.current.as_str()).copied().unwrap_or(0.).into();
        if !self.reader.panes.is_empty() {
            let trail: Vec<&str> = self.reader.panes.iter().map(|pane| pane.id.as_str()).collect();
            state["reader"] = json!({ "trail": trail, "position": self.reader.stage.position(), "focused": self.reader.stage.is_alone });
        }
        let pdf_places = self.pdf_places();
        if !pdf_places.is_empty() {
            state["pdf"] = Value::Object(pdf_places);
        }
        if !places.is_empty() {
            state["scrolls"] = json!(places);
        }
    }

    /// Puts the reader back as it was. What no longer exists ends the trail.
    pub(super) fn restore_reader(&mut self, state: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.reader = Reader::new();
        self.restore_pdfs(&state["pdf"]);
        self.reader.places = state["scrolls"].as_object().into_iter().flatten().filter_map(|(id, place)| Some((id.clone(), place.as_f64()? as f32))).collect();
        self.reader.stage = Stage::new(window.viewport_size().width.into());
        let mut trail: Vec<String> = vec![];
        for id in state["reader"]["trail"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            let Some(card) = self.index_of(id).filter(|card| !self.cards[*card].is_docked && self.cards[*card].parent.as_ref() == trail.last()) else { break };
            trail.push(self.cards[card].id.clone());
        }
        let Some(last) = trail.last().cloned() else { return };
        if !trail.contains(&self.current) && state["mode"] == "reader" {
            self.current = last;
        }
        self.reader.stage.is_alone = state["reader"]["focused"] == true;
        self.set_trail(trail, window, cx);
        self.reader.stage.move_to(state["reader"]["position"].as_f64().unwrap_or(0.) as f32, true);
        self.reader.is_shown = state["mode"] == "reader";
    }
}

/// Where the question's text is in the window, and the word that shows all of it.
pub(super) fn strip_place(pane: &Pane, view: &TextView) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
    let shown = pane.strip_shown(pane.strip.as_ref()?);
    let place = |x: f32, y: f32, w: f32, h: f32| bounds(view.origin + point(px(x * view.scale), px(y * view.scale)), size(px(w * view.scale), px(h * view.scale)));
    let top = STRIP_PAD - pane.strip_height();
    Some((place(0., top, pane.width, shown), place(14., top + shown, 60., 18.)))
}

impl Pane {
    /// Replaces the question above the text. The text stays where it is in a pane that is scrolled down.
    fn set_strip(&mut self, strip: Option<Arc<TextLayout>>) {
        let before = self.text_top();
        self.strip = strip;
        if self.scroll > before - BAR {
            self.scroll += self.text_top() - before;
        }
    }

    pub fn set_layout(&mut self, layout: Arc<TextLayout>, width: f32, em: f32) {
        let above = self.scroll - (self.text_top() - BAR);
        // While an answer grows, its lines stay where they are anyway.
        if above > 0. && (self.width, self.em) != (width, em) {
            self.scroll = self.text_top() - BAR + layout.height_of(self.layout.place_at(above));
        }
        self.shifts.resize(layout.wides.len(), 0.);
        (self.layout, self.width, self.em) = (layout, width, em);
    }
}

/// `From “passage” — question` or `Follow-up question`, in one paragraph. A passage with a quick question shows only its name.
fn strip(document: &Document, width: f32, em: f32, system: &WindowTextSystem) -> Option<Arc<TextLayout>> {
    let selected = document.origin["selected_text"].as_str().unwrap_or_default();
    let words = Style { face: Face::Ui, ink: Ink::Dim, ..BODY };
    let label = Style { size: 0.8, tracking: 0.08, ..words };
    let badge = Style { size: 0.76, weight: Weight::Semibold, ink: Ink::Link, tracking: 0.07, ..words };
    // The name of a quick question stands in a pill, with room at both ends. These spaces never break.
    let quick = questions::quick(document).map(|name| (format!("\u{2007}\u{202f}{}\u{2007}\u{202f}", name.to_uppercase()), badge));
    let typed = questions::typed(document).or_else(|| card::words_for_pictures(document).filter(|_| quick.is_none())).map(|question| (question.to_string(), words));
    let mut parts: Vec<(String, Style)> = vec![];
    if !selected.is_empty() {
        parts.extend([("FROM  ".into(), label), (format!("“{}”", crate::book::shorten(selected, 200)), words)]);
        if let Some(asked) = quick.or(typed) {
            parts.extend([(" — ".into(), words), asked]);
        }
        // Nor do these, so the arrow stays beside the last word.
        parts.push(("\u{a0}\u{a0}→".into(), Style { ink: Ink::Faint, ..label }));
    } else if quick.is_some() || typed.is_some() {
        parts.push(("FOLLOW-UP  ".into(), label));
        let between = (quick.is_some() && typed.is_some()).then(|| (" ".to_string(), words));
        parts.extend(quick.into_iter().chain(between).chain(typed));
    } else {
        return None;
    }
    let (mut parsed, mut pill) = (ParsedText::default(), None);
    for (text, style) in parts {
        let start = parsed.text.len();
        // A question may have several lines, and here it is one paragraph.
        parsed.text += &text.replace(['\n', '\r'], " ");
        parsed.runs.push((start..parsed.text.len(), style));
        pill = pill.or((style == badge).then_some(start..parsed.text.len()));
    }
    let letters = em / EM;
    let size = 12.5 * letters;
    let mut layout = plain(parsed, size, width - 14., system);
    if let Some(pill) = pill
        && let (Some((x, y, w, _)), Some(line)) = (layout.area(&pill), layout.line_of(pill.start))
    {
        let h = 17. * letters;
        // The middle of the capitals in it.
        let middle = layout.spans[line.spans.start].baseline - 0.35 * badge.size * size;
        layout.shapes.push(Shape { x, y: y + middle - h / 2., w, h, paint: Paint::Pill, wide: None });
    }
    Some(Arc::new(layout))
}

#[gpui::test]
fn the_lines_of_a_question_are_even_and_the_arrow_never_stands_alone(cx: &mut gpui::TestAppContext) {
    let mut canvas = crate::book::Canvas::new("Root", "Rivers slow down in the delta.", None);
    let root = canvas.root_id.clone();
    let words = "delta, where they are slow and wide";
    for (id, question, quick_question) in [("typed", "Why is it there, and what does it mean?", None), ("quick", "", Some("explain"))] {
        let ask = crate::book::Ask { document_id: id.into(), parent_id: Some(root.clone()), question: question.into(), quick_question: quick_question.map(String::from), selected_text: words.into(), ..Default::default() };
        canvas.ask(ask, "now").unwrap();
    }
    let system = WindowTextSystem::new(cx.update(|cx| cx.text_system().clone()));
    for (id, end) in [("typed", "mean?"), ("quick", "EXPLAIN")] {
        for width in 200..500 {
            let strip = strip(canvas.document(id).unwrap(), width as f32, EM, &system).unwrap();
            let last = &strip.parsed.text[strip.lines.last().unwrap().range.clone()];
            assert!(last.contains(end), "{last:?} at {width}");
            // The name of a quick question is small too, and can have a line of its own.
            assert!(id == "quick" || strip.spans.iter().all(|span| span.baseline == strip.spans[0].baseline), "the small label does not lift its line");
        }
    }
}
