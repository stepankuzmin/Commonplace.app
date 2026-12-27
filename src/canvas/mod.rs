//! The canvas: what is on it, where it is on the screen, and what the mouse and the trackpad do to it.

mod answers;
mod asking;
pub mod camera;
pub mod card;
pub mod edges;
pub mod gesture;
pub mod letters;
mod paint;
mod place;
mod tail;
mod wake;

use crate::{
    hole::{Hole, Update},
    store::{Saver, Store},
    text::{layout::TextLayout, markdown::Document},
    theme::Theme,
};
use camera::{Camera, Rect};
use card::Card;
use gesture::{Phase, Scroll, Target};
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PinchEvent, Pixels, Point, Render, RenderImage, ScrollDelta, ScrollEvent, Styled, Task, TouchPhase, Window, actions, div,
};
use letters::Letters;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

actions!(canvas, [Copy, SelectAll]);

/// The zoom counts as changing for this long after the last change.
const ZOOM_REST: Duration = Duration::from_millis(120);
/// Letters for other zoom levels are drawn only when nothing has happened for this long.
const IDLE: Duration = Duration::from_millis(200);
/// Changes are saved when nothing has changed for this long.
const SAVE_PAUSE: Duration = Duration::from_millis(400);

/// Selected text. The pointer went down at `anchor`, which is a letter, a word or a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub card: usize,
    anchor: Range<usize>,
    pub range: Range<usize>,
    /// 1 selects letters, 2 words and 3 paragraphs.
    clicks: usize,
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    Pan { from: Point<Pixels>, camera: Camera },
    /// Cards keep their distance to the pointer on the canvas.
    Cards { grab: (f32, f32), origins: Vec<(usize, f32, f32)> },
    Select,
}

/// The part of a card at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Head,
    Body,
    /// The word that stops the answer of the card.
    Stop,
    /// The button that asks again.
    Retry,
}

pub struct Canvas {
    hole: Option<Hole>,
    store: Store,
    saver: Saver,
    /// Waits for a pause in the changes, then saves them.
    saving: Option<Task<()>>,
    /// Whether anything but the view has changed since the last save.
    is_document_changed: bool,
    /// Whether the person has moved the view. Until then, every opening shows all cards.
    has_moved_view: bool,
    pub cards: Vec<Card>,
    /// Cards from back to front.
    order: Vec<usize>,
    /// For each card, the cards that branched from it.
    children: Vec<Vec<usize>>,
    parents: Vec<Option<usize>>,
    pub camera: Camera,
    /// The canvas on the screen.
    area: Bounds<Pixels>,
    drag: Drag,
    scroll: Scroll<usize>,
    pub selection: Option<Selection>,
    hovered: Option<usize>,
    letters: Letters,
    zoomed_at: Option<Instant>,
    active_at: Instant,
    dots: Option<(bool, Arc<RenderImage>)>,
    focus: FocusHandle,
    /// Shows everything once the size of the window is known.
    frames_all: bool,
    /// Whether some cards still show bars although they are readable.
    waits_for_letters: bool,
    /// Answers that are arriving, by the id of their card.
    running: HashMap<String, answers::Running>,
    /// Texts that another thread is laying out, by the id of their card.
    layouts: HashMap<String, Task<()>>,
    popup: Option<asking::Popup>,
    drawers: HashMap<String, asking::Drawer>,
    /// Frames keep coming until then, even when nothing changes.
    awake_until: Option<Instant>,
}

impl Canvas {
    pub fn new(store: Store, saver: Saver, cx: &mut Context<Self>) -> Self {
        Self {
            hole: None,
            store,
            saver,
            saving: None,
            is_document_changed: false,
            has_moved_view: false,
            cards: vec![],
            order: vec![],
            children: vec![],
            parents: vec![],
            camera: Camera { x: 0., y: 0., scale: 1. },
            area: Bounds::default(),
            drag: Drag::None,
            scroll: Scroll::default(),
            selection: None,
            hovered: None,
            letters: Letters::default(),
            zoomed_at: None,
            active_at: Instant::now(),
            dots: None,
            focus: cx.focus_handle(),
            frames_all: false,
            waits_for_letters: false,
            running: HashMap::new(),
            layouts: HashMap::new(),
            popup: None,
            drawers: HashMap::new(),
            awake_until: None,
        }
    }

    /// Replaces everything on the canvas and returns to where the person was.
    pub fn show(&mut self, hole: Hole, cards: Vec<Card>, cx: &mut Context<Self>) {
        self.stop_all_answers();
        self.save();
        self.popup = None;
        self.layouts.clear();
        self.drawers.clear();
        let index: HashMap<&str, usize> = cards.iter().enumerate().map(|(i, card)| (card.id.as_str(), i)).collect();
        self.parents = cards.iter().map(|card| card.parent.as_deref().and_then(|parent| index.get(parent).copied())).collect();
        self.children = vec![vec![]; cards.len()];
        for (child, parent) in self.parents.iter().enumerate() {
            if let Some(parent) = parent {
                self.children[*parent].push(child);
            }
        }
        self.order = (0..cards.len()).filter(|i| !cards[*i].is_docked).collect();
        self.cards = cards;
        let view = &hole.view_state["view"];
        let part = |name: &str| view[name].as_f64().map(|part| part as f32);
        let camera = (|| Some(Camera { x: part("x")?, y: part("y")?, scale: part("scale")? }))();
        self.has_moved_view = camera.is_some();
        self.frames_all = camera.is_none();
        self.camera = camera.unwrap_or(self.camera);
        (self.selection, self.hovered, self.drag) = (None, None, Drag::None);
        self.scroll.end();
        self.hole = Some(hole);
        cx.notify();
    }

    /// Saves after a pause in the changes.
    fn save_soon(&mut self, is_only_view: bool, cx: &mut Context<Self>) {
        self.has_moved_view |= is_only_view;
        // Moving the view does not hold back a change that is waiting to be saved.
        if is_only_view && self.is_document_changed && self.saving.is_some() {
            return;
        }
        self.is_document_changed |= !is_only_view;
        self.saving = Some(cx.spawn(async move |canvas, cx| {
            cx.background_executor().timer(SAVE_PAUSE).await;
            let _ = canvas.update(cx, |canvas, _| canvas.save());
        }));
    }

    /// Hands every change to the thread that writes files.
    fn save(&mut self) {
        if self.saving.take().is_none() {
            return;
        }
        let state = self.view_state();
        let Some(hole) = &mut self.hole else { return };
        hole.set_view_state(&state);
        self.saver.save(hole.clone(), !std::mem::take(&mut self.is_document_changed));
    }

    /// Stops all answers and returns when everything is on disk.
    pub fn close(&mut self) {
        self.stop_all_answers();
        self.save();
        self.saver.flush();
    }

    fn view_state(&self) -> Value {
        let Camera { x, y, scale } = self.camera;
        let cards: Map<String, Value> = self.cards.iter().filter(|card| card.scroll > 0.).map(|card| (card.id.clone(), card.scroll.into())).collect();
        let mut state = json!({ "mode": "canvas", "node_id": self.hole.as_ref().map(|hole| &hole.root_id), "cards": cards });
        if self.has_moved_view {
            state["view"] = json!({ "x": x, "y": y, "scale": scale });
        }
        state
    }

    fn frame_all(&mut self) {
        let frames = self.order.iter().map(|i| self.cards[*i].frame());
        if let Some(content) = frames.reduce(|all, frame| all.union(&frame)) {
            self.camera = Camera::framing(content, self.area.size.width.into(), self.area.size.height.into());
        }
    }

    /// A point of the window on the canvas.
    fn to_canvas(&self, position: Point<Pixels>) -> (f32, f32) {
        let position = position - self.area.origin;
        self.camera.to_canvas(position.x.into(), position.y.into())
    }

    fn visible(&self) -> Rect {
        let (x, y) = self.camera.to_canvas(0., 0.);
        Rect { x, y, w: f32::from(self.area.size.width) / self.camera.scale, h: f32::from(self.area.size.height) / self.camera.scale }
    }

    /// The front card at a point of the canvas, and the part of it that is there.
    fn hit(&self, x: f32, y: f32) -> Option<(usize, Part)> {
        self.order.iter().rev().find_map(|&i| {
            let frame = self.cards[i].frame();
            let is_on = |button: Option<Rect>| button.is_some_and(|button| button.contains(x, y));
            let part = if y < frame.y + card::HEAD || self.cards[i].is_collapsed {
                Part::Head
            } else if is_on(self.cards[i].stop()) {
                Part::Stop
            } else if is_on(self.cards[i].retry()) {
                Part::Retry
            } else {
                Part::Body
            };
            frame.contains(x, y).then_some((i, part))
        })
    }

    fn raise(&mut self, card: usize) {
        if self.order.last() != Some(&card) {
            self.order.retain(|other| *other != card);
            self.order.push(card);
        }
    }

    /// A point of the canvas in the text of a card.
    fn in_text(&self, card: usize, x: f32, y: f32) -> (f32, f32) {
        let origin = self.cards[card].text_origin();
        (x - origin.0, y - origin.1)
    }

    /// The letter, word or paragraph at a point of the canvas.
    fn unit_at(&self, card: usize, x: f32, y: f32, clicks: usize) -> Range<usize> {
        let (x, y) = self.in_text(card, x, y);
        let card = &self.cards[card];
        let index = if clicks < 2 { card.layout.index_at(x, y, &card.shifts) } else { card.layout.letter_at(x, y, &card.shifts) };
        unit_at(&card.document, index, clicks)
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        window.focus(&self.focus, cx);
        self.popup = None;
        self.active_at = Instant::now();
        let (x, y) = self.to_canvas(event.position);
        let Some((card, part)) = self.hit(x, y) else {
            self.selection = None;
            self.drag = Drag::Pan { from: event.position, camera: self.camera };
            return cx.notify();
        };
        self.raise(card);
        match part {
            Part::Head => {
                let moving = if event.modifiers.shift { self.branch(card) } else { vec![card] };
                let origins = moving.into_iter().map(|i| (i, self.cards[i].x, self.cards[i].y)).collect();
                self.drag = Drag::Cards { grab: (x, y), origins };
            }
            Part::Stop => self.running[&self.cards[card].id].stop(),
            Part::Retry => {
                let id = self.cards[card].id.clone();
                self.start_answer(&id, cx);
            }
            Part::Body => {
                let unit = self.unit_at(card, x, y, event.click_count);
                self.selection = match self.selection.take().filter(|selection| event.modifiers.shift && selection.card == card) {
                    Some(selection) => Some(Selection { range: selection.anchor.start.min(unit.start)..selection.anchor.end.max(unit.end), ..selection }),
                    None => Some(Selection { card, anchor: unit.clone(), range: unit, clicks: event.click_count }),
                };
                self.drag = Drag::Select;
            }
        }
        cx.notify();
    }

    /// A card and every card below it.
    fn branch(&self, card: usize) -> Vec<usize> {
        let mut branch = vec![card];
        let mut next = 0;
        while let Some(&card) = branch.get(next) {
            branch.extend(&self.children[card]);
            next += 1;
        }
        branch
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        let (x, y) = self.to_canvas(event.position);
        if !event.dragging() {
            self.drag = Drag::None; // The button may have been released outside the window.
        }
        match &self.drag {
            Drag::None => {
                // The field below a card belongs to it.
                let below = self.hovered.filter(|card| self.below_card(*card, cx).is_some_and(|below| below.contains(x, y)));
                let hovered = below.or_else(|| self.hit(x, y).map(|(card, _)| card));
                let before = std::mem::replace(&mut self.hovered, hovered);
                if before != hovered {
                    if let Some(card) = before {
                        self.left_card(card, window, cx);
                    }
                    cx.notify();
                }
                return;
            }
            Drag::Pan { from, camera } => {
                let moved = event.position - *from;
                self.camera = Camera { x: camera.x + f32::from(moved.x), y: camera.y + f32::from(moved.y), ..*camera };
                self.save_soon(true, cx);
            }
            Drag::Cards { grab, origins } => {
                let (dx, dy) = (x - grab.0, y - grab.1);
                for (card, from_x, from_y) in origins {
                    (self.cards[*card].x, self.cards[*card].y) = (from_x + dx, from_y + dy);
                }
            }
            Drag::Select => self.select_to(x, y),
        }
        self.active_at = Instant::now();
        cx.notify();
    }

    /// Writes where cards were dragged into the document.
    fn keep_positions(&mut self, origins: &[(usize, f32, f32)], cx: &mut Context<Self>) {
        let Some(hole) = &mut self.hole else { return };
        let mut has_moved = false;
        for (card, from_x, from_y) in origins {
            let card = &self.cards[*card];
            if (card.x, card.y) != (*from_x, *from_y) {
                hole.update(&card.id, Update { position: Some((card.x.into(), card.y.into())), ..Default::default() });
                has_moved = true;
            }
        }
        if has_moved {
            self.save_soon(false, cx);
        }
    }

    fn select_to(&mut self, x: f32, y: f32) {
        let Some(selection) = &self.selection else { return };
        let card = selection.card;
        // Dragging past the edge scrolls towards the pointer.
        let body = self.cards[card].body();
        let past = (y - body.y).min(0.) + (y - body.bottom()).max(0.);
        self.cards[card].scroll_by(past * 0.2);
        let unit = self.unit_at(card, x, y, selection.clicks);
        let selection = self.selection.as_mut().expect("there is a selection");
        selection.range = selection.anchor.start.min(unit.start)..selection.anchor.end.max(unit.end);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        if let Drag::Cards { origins, .. } = &drag {
            self.keep_positions(origins, cx);
        }
        let is_click = self.selection.as_ref().is_some_and(|selection| selection.range.is_empty());
        if matches!(drag, Drag::Select) && is_click {
            let card = self.selection.take().expect("there is a selection").card;
            let (x, y) = self.to_canvas(event.position);
            let (x, y) = self.in_text(card, x, y);
            if let Some(link) = self.cards[card].layout.link_at(x, y, &self.cards[card].shifts).filter(|link| link.contains(':')) {
                cx.open_url(link);
            }
        } else if matches!(drag, Drag::Select) {
            self.open_popup(window, cx);
        }
        cx.notify();
    }

    fn scrolled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        self.active_at = Instant::now();
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
            // One line of a wheel moves as far as in a browser.
            ScrollDelta::Lines(lines) => (lines.x * 40., lines.y * 40.),
        };
        if event.modifiers.control {
            self.scroll.end();
            return self.zoom(event.position, (delta.1 * 0.01).exp(), cx);
        }
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended | TouchPhase::Cancelled => Phase::Ended,
        };
        let (x, y) = self.to_canvas(event.position);
        let under = self.hit(x, y).map(|(card, _)| card);
        let has_moved = match self.scroll.target(phase, Instant::now(), || under) {
            Target::Canvas => {
                self.camera.x += delta.0;
                self.camera.y += delta.1;
                delta != (0., 0.)
            }
            Target::Card(card) => self.scroll_card(card, (x, y), delta),
        };
        if has_moved {
            self.save_soon(true, cx);
            cx.notify();
        }
    }

    fn scroll_card(&mut self, card: usize, (x, y): (f32, f32), delta: (f32, f32)) -> bool {
        let (_, text_y) = self.in_text(card, x, y);
        let scale = self.camera.scale;
        let card = &mut self.cards[card];
        // A swipe that is mostly sideways moves the code block or the table under the pointer.
        let wide = card.layout.wides.iter().position(|wide| wide.overflow > 0. && text_y >= wide.y && text_y < wide.y + wide.height);
        if let Some(wide) = wide.filter(|_| delta.0.abs() > delta.1.abs()) {
            let before = card.shifts[wide];
            card.shifts[wide] = (before - delta.0 / scale).clamp(0., card.layout.wides[wide].overflow);
            return card.shifts[wide] != before;
        }
        card.scroll_by(-delta.1 / scale)
    }

    fn pinched(&mut self, event: &PinchEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        self.scroll.end();
        self.zoom(event.position, 1. + event.delta, cx);
    }

    fn zoom(&mut self, at: Point<Pixels>, factor: f32, cx: &mut Context<Self>) {
        let at = at - self.area.origin;
        let before = self.camera;
        self.camera.zoom_at(at.x.into(), at.y.into(), factor.max(0.01));
        (self.zoomed_at, self.active_at) = (Some(Instant::now()), Instant::now());
        if self.camera != before {
            self.save_soon(true, cx);
            cx.notify();
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selection) = self.selection.as_ref().filter(|selection| !selection.range.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(selected_text(&self.cards[selection.card].document, &selection.range)));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selection) = &mut self.selection {
            selection.range = 0..self.cards[selection.card].document.text.len();
            cx.notify();
        }
    }

    fn cursor(&self, position: Point<Pixels>) -> CursorStyle {
        let (x, y) = self.to_canvas(position);
        match (&self.drag, self.hit(x, y)) {
            (Drag::Pan { .. } | Drag::Cards { .. }, _) => CursorStyle::ClosedHand,
            (Drag::Select, _) => CursorStyle::IBeam,
            (Drag::None, Some((card, Part::Body))) => {
                let (x, y) = self.in_text(card, x, y);
                let card = &self.cards[card];
                if card.layout.link_at(x, y, &card.shifts).is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam }
            }
            (Drag::None, Some((_, Part::Stop | Part::Retry))) => CursorStyle::PointingHand,
            _ => CursorStyle::OpenHand,
        }
    }

    fn visible_layouts(&self) -> impl Iterator<Item = &TextLayout> {
        let visible = self.visible();
        self.order.iter().map(|i| &self.cards[*i]).filter(move |card| card.frame().intersects(&visible)).flat_map(|card| [&*card.title, &*card.layout].into_iter().chain(card.question.as_deref()))
    }
}

/// The letter, word or paragraph around a place in the text.
fn unit_at(document: &Document, index: usize, clicks: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    if clicks < 2 {
        return index..index;
    }
    let block = document.blocks.iter().map(|block| &block.range).rfind(|range| range.start <= index && index <= range.end).cloned().unwrap_or(index..index);
    if clicks > 2 {
        return block;
    }
    let words = document.text[block.clone()].split_word_bound_indices();
    words.map(|(at, word)| block.start + at..block.start + at + word.len()).find(|word| word.contains(&index)).unwrap_or(index..index)
}

/// Text as other apps should get it, with line breaks between blocks.
pub fn selected_text(document: &Document, range: &Range<usize>) -> String {
    let parts = document.blocks.iter().filter_map(|block| {
        let part = block.range.start.max(range.start)..block.range.end.min(range.end);
        (part.start < part.end).then(|| &document.text[part])
    });
    parts.collect::<Vec<_>>().join("\n\n")
}

impl Focusable for Canvas {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Canvas {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fields = self.fields(window, cx);
        div()
            .size_full()
            .relative()
            .bg(cx.global::<Theme>().background)
            .key_context("Canvas")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .child(paint::Surface(cx.entity()))
            .children(fields)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::markdown::parse;

    #[test]
    fn a_double_click_takes_a_word_and_a_triple_click_a_paragraph() {
        let document = parse("One two, three\n\nfour");
        assert_eq!(&document.text[unit_at(&document, 5, 2)], "two");
        assert_eq!(&document.text[unit_at(&document, 5, 3)], "One two, three");
        assert_eq!(unit_at(&document, 5, 1), 5..5);
    }

    #[test]
    fn copied_blocks_are_separated() {
        let document = parse("# Title\n\ntext\n\n- a\n- b");
        assert_eq!(selected_text(&document, &(2..document.text.len())), "tle\n\ntext\n\na\n\nb");
    }
}
