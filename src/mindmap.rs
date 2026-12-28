//! The canvas and everything people do with it. `board.rs` paints it, `panels.rs` shows the controls and `files.rs` saves it.

use crate::{
    card::{Button, Card, Generation, Rect},
    document::{Document, Record, new_id, string},
    editor::{Editor, EditorEvent},
    files::Files,
    history::History,
    markdown::{Face, Look},
    provider::{self, Cancel, Request},
    settings::{self, Settings},
    text::TextLayout,
};
use futures::StreamExt;
use gpui::{
    App, AppContext, Bounds, Context, CursorStyle, Entity, FocusHandle, Focusable, Pixels, Point, ScrollStrategy, SharedString, Size, Task,
    UniformListScrollHandle, Window, point, px, size,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

/// The canvas counts as still once it has not moved for this long.
pub const STILL_AFTER: Duration = Duration::from_millis(100);
const NEW_IDEA: &str = "New idea";

/// The visible part of the canvas: its top left corner and the zoom.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct View {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
}

pub enum Drag {
    None,
    Pan,
    /// Moves these cards. The first one is under the pointer.
    Cards(Vec<SharedString>),
    Button { card: SharedString, button: Button, inside: bool },
    /// Resizes a card, which had this size when the drag started at this point.
    Resize { card: SharedString, size: (f32, f32), from: Point<Pixels> },
    /// Moves the edge between the document and its branches.
    Divider,
    /// Selects text from here. The number of clicks decides between letters, words and paragraphs.
    Select { card: SharedString, anchor: Range<usize>, clicks: usize },
}

/// A scroll gesture moves one thing from its start to its end, momentum included.
#[derive(Default)]
pub struct Gesture {
    pub card: Option<SharedString>,
    pub last: Option<Instant>,
    pub is_touching: bool,
    pub is_trackpad: bool,
}

pub struct Reading {
    view: View,
    pub scroll: f32,
    pub card: SharedString,
    pub layout: Option<(Arc<TextLayout>, f32, f32)>,
    pub area: Bounds<Pixels>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Popup {
    Import,
    Export,
    Address,
}

pub struct MindMap {
    pub focus: FocusHandle,
    pub root: Record,
    pub cards: Vec<Card>,
    pub edges: Vec<Arc<Record>>,
    /// The positions of the two cards of each edge.
    pub links: Vec<(usize, usize)>,
    index: HashMap<SharedString, usize>,

    pub focused: Option<SharedString>,
    /// The card whose port was clicked, waiting for the other end of the link.
    pub pending: Option<SharedString>,
    pub selected_link: Option<usize>,
    pub view: View,
    pub raster_scale: f32,
    /// The canvas in the window, as of the last frame.
    pub area: Bounds<Pixels>,
    still: Option<Task<()>>,
    pub gesture: Gesture,
    pub drag: Drag,
    pub pointer: Point<Pixels>,
    pub hover: Option<(SharedString, Button, Instant)>,
    /// The cursor as of the last mouse move, to paint again when it changes.
    pub shown_cursor: CursorStyle,
    hover_timer: Option<Task<()>>,
    fade: Option<Task<()>>,

    pub history: History,
    is_recording: bool,
    pub files: Files,
    pub status: Option<String>,

    pub composer: Entity<Editor>,
    /// The card the question box belongs to.
    pub owner: Option<SharedString>,
    pub welcome: Entity<Editor>,
    pub address: Entity<Editor>,
    pub popup: Option<Popup>,
    pub reading: Option<Reading>,
    pub sidebar: bool,
    /// The width of the branches beside a document, once someone has changed it.
    pub branch_width: Option<f32>,
    pub list: UniformListScrollHandle,
}

impl Focusable for MindMap {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl MindMap {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let ui = Look::plain(Face::Ui, 16.);
        let composer = cx.new(|cx| {
            let mut editor = Editor::new(ui.clone(), window, cx);
            editor.submits = true;
            editor.label = "Question".into();
            editor
        });
        let welcome = cx.new(|cx| Editor::field(Look { size: 14., ..ui.clone() }, "Ask a question", window, cx));
        let address = cx.new(|cx| Editor::field(Look { size: 13., ..ui }, "https://example.com", window, cx));
        cx.subscribe_in(&composer, window, |this, _, event, window, cx| match event {
            EditorEvent::Submit => this.submit(None, window, cx),
            EditorEvent::Cancel => this.cancel_composer(window, cx),
            EditorEvent::Changed => cx.notify(),
            EditorEvent::Blurred => {}
        })
        .detach();
        cx.subscribe_in(&welcome, window, |this, _, event, window, cx| match event {
            EditorEvent::Submit => this.begin(window, cx),
            EditorEvent::Changed => cx.notify(),
            _ => {}
        })
        .detach();
        cx.subscribe_in(&address, window, |this, _, event, window, cx| match event {
            EditorEvent::Submit => this.import_webpage(window, cx),
            EditorEvent::Cancel => this.close_popup(window, cx),
            _ => {}
        })
        .detach();
        cx.observe_window_appearance(window, |_, window, cx| {
            settings::apply_theme(window.appearance(), cx);
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| {
            if let Some(frame) = this.owner.as_ref().and_then(|id| this.card(id)).map(|card| card.frame) {
                this.reveal(frame, window, cx);
            }
        })
        .detach();
        cx.observe_global_in::<Settings>(window, |this, window, cx| {
            this.tidy(window, cx);
            cx.notify();
        })
        .detach();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(10)).await;
                if this.update_in(cx, |this, window, cx| this.tidy(window, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            root: Record::new(),
            cards: vec![],
            edges: vec![],
            links: vec![],
            index: HashMap::new(),
            focused: None,
            pending: None,
            selected_link: None,
            view: View { x: 0., y: 0., scale: 1. },
            raster_scale: 1.,
            area: Bounds::default(),
            still: None,
            gesture: Gesture::default(),
            drag: Drag::None,
            pointer: Point::default(),
            hover: None,
            shown_cursor: CursorStyle::Arrow,
            hover_timer: None,
            fade: None,
            history: History::new(cx.global::<Settings>().folder().join("History")),
            is_recording: false,
            files: Files::default(),
            status: None,
            composer,
            owner: None,
            welcome,
            address,
            popup: None,
            reading: None,
            sidebar: false,
            branch_width: None,
            list: UniformListScrollHandle::new(),
        }
    }

    // MARK: Looking up cards

    pub fn position(&self, id: &SharedString) -> Option<usize> {
        self.index.get(id).copied()
    }
    pub fn card(&self, id: &SharedString) -> Option<&Card> {
        self.position(id).map(|i| &self.cards[i])
    }
    pub fn card_mut(&mut self, id: &SharedString) -> Option<&mut Card> {
        self.position(id).map(|i| &mut self.cards[i])
    }
    pub fn focused_card(&self) -> Option<&Card> {
        self.focused.as_ref().and_then(|id| self.card(id))
    }
    fn is_answering(&self) -> bool {
        self.cards.iter().any(Card::is_generating)
    }

    /// The cards that led to this one, from the first to itself.
    pub fn trail(&self, id: &SharedString) -> Vec<usize> {
        let Some(mut current) = self.position(id) else { return vec![] };
        let mut path = vec![current];
        while let Some(&(parent, _)) = self.links.iter().find(|link| link.1 == current) {
            if path.contains(&parent) {
                break;
            }
            path.push(parent);
            current = parent;
        }
        path.reverse();
        path
    }

    /// Finds the cards of every edge and the passages they start from. Call after cards or edges were added, removed or moved in the list.
    fn connect(&mut self) {
        self.index = self.cards.iter().enumerate().map(|(i, card)| (card.id.clone(), i)).collect();
        let find = |edge: &Record, key| string(edge, key).and_then(|id| self.index.get(id).copied()).unwrap_or(0);
        self.links = self.edges.iter().map(|edge| (find(edge, "fromNode"), find(edge, "toNode"))).collect();
        let mut passages = vec![Vec::<String>::new(); self.cards.len()];
        for (edge, link) in self.edges.iter().zip(&self.links) {
            if let Some(quote) = string(edge, "mindMapSelection").filter(|quote| !quote.is_empty())
                && !passages[link.0].iter().any(|p| p == quote)
            {
                passages[link.0].push(quote.into());
            }
        }
        for (card, passages) in self.cards.iter_mut().zip(passages) {
            card.set_passages(passages);
        }
        self.selected_link = None;
    }

    // MARK: The view

    /// The size of the canvas, which ends above the question box.
    pub fn board_size(&self, window: &Window, cx: &mut App) -> (f32, f32) {
        let size: Size<Pixels> = window.viewport_size();
        let reserved = if self.owner.is_some() && self.reading.is_none() { self.composer_height(window, cx) + 24. } else { 0. };
        (size.width.into(), (f32::from(size.height) - reserved).max(1.))
    }

    /// The visible height of the question and the height of the whole box.
    pub fn composer_text_height(&self, window: &Window, cx: &mut App) -> f32 {
        let window_size = window.viewport_size();
        let width = self.composer_width(window) - 76.;
        let needed = self.composer.update(cx, |editor, _| editor.height(width, window)) + 4.;
        needed.max(26.).min(f32::min(132., f32::from(window_size.height) * 0.26))
    }
    /// The question box is as wide as the part of the window it belongs to allows.
    pub fn composer_width(&self, window: &Window) -> f32 {
        let beside = if self.reading.is_some() { self.sidebar_width(window) } else { 0. };
        f32::min(680., f32::from(window.viewport_size().width) - beside - 32.)
    }
    pub fn composer_height(&self, window: &Window, cx: &mut App) -> f32 {
        self.composer_text_height(window, cx) + 99.
    }

    pub fn sidebar_width(&self, window: &Window) -> f32 {
        let width: f32 = window.viewport_size().width.into();
        if self.reading.is_some() {
            self.branch_width.unwrap_or((width * 0.29).floor().min(260.)).max(150.).min(width - 360.)
        } else if self.sidebar {
            (width * 0.36).floor().min(260.)
        } else {
            0.
        }
    }

    pub fn to_canvas(&self, position: Point<Pixels>) -> (f32, f32) {
        let at = position - self.area.origin;
        (self.view.x + f32::from(at.x) / self.view.scale, self.view.y + f32::from(at.y) / self.view.scale)
    }

    /// Call after any change to the visible part of the canvas.
    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Whole pixels keep the text sharp and still while panning.
        let pixels = self.view.scale * window.scale_factor();
        self.view.x = (self.view.x * pixels).round() / pixels;
        self.view.y = (self.view.y * pixels).round() / pixels;
        if self.raster_scale != self.view.scale {
            // Steps of 4% let the frames of a zoom share letters, which are slow to draw at a new size.
            self.raster_scale = 1.04f32.powf(self.view.scale.log(1.04).round());
        }
        self.still = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STILL_AFTER).await;
            let _ = this.update(cx, |this, cx| {
                this.raster_scale = this.view.scale;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn pan(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.view.x -= x / self.view.scale;
        self.view.y -= y / self.view.scale;
        self.moved(window, cx);
    }

    /// Zooms and keeps the canvas under `anchor`, a point in the window, in place.
    pub fn zoom(&mut self, factor: f32, anchor: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.to_canvas(anchor);
        let old = self.view.scale;
        self.view.scale = (old * factor).clamp(0.25, 3.);
        let ratio = old / self.view.scale;
        self.view.x = x + (self.view.x - x) * ratio;
        self.view.y = y + (self.view.y - y) * ratio;
        self.moved(window, cx);
    }

    pub fn zoom_center(&mut self, factor: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom(factor, self.area.center(), window, cx);
    }

    pub fn fit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = self.board_size(window, cx);
        let area = self.cards.iter().map(|card| card.frame).reduce(|a, b| a.union(&b));
        let scale = area.map_or(1., |area| (w / (area.w + 80.)).min((h - 60.) / (area.h + 60.)).min(1.).max(0.25));
        let (x, y) = area.map_or((0., 0.), |area| area.center());
        self.view = View { x: x - w / scale / 2., y: y - (h + 46.) / scale / 2., scale };
        self.moved(window, cx);
        self.raster_scale = scale;
    }

    /// Moves the canvas as little as needed to show an area.
    pub fn reveal(&mut self, area: Rect, window: &mut Window, cx: &mut Context<Self>) {
        let (w, h) = self.board_size(window, cx);
        let scale = self.view.scale;
        let margin = 24. / scale;
        let left = (if self.reading.is_some() { 0. } else { self.sidebar_width(window) } + 18.) / scale;
        self.view.x = (area.x - left).min(self.view.x.max(area.right() + margin - w / scale));
        self.view.y = (area.y - 74. / scale).min(self.view.y.max(area.bottom() + margin - h / scale));
        self.moved(window, cx);
    }

    // MARK: Focus and navigation

    pub fn focus_card(&mut self, id: Option<SharedString>, reveal: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.owner != id {
            self.hide_composer(cx);
        }
        self.selected_link = None;
        if let Some(id) = &id {
            for i in self.trail(id) {
                self.cards[i].last_viewed = Instant::now();
                self.cards[i].hidden = false;
            }
        }
        let changed = self.focused != id;
        self.focused = id;
        if changed && self.reading.is_some() {
            self.show_page(cx);
        }
        if let Some(i) = self.focused.as_ref().and_then(|id| self.position(id)) {
            if self.sidebar && self.reading.is_none() {
                self.list.scroll_to_item(i, ScrollStrategy::Nearest);
            }
            if reveal {
                self.reveal(self.cards[i].frame, window, cx);
            }
        }
        cx.notify();
    }

    pub fn navigate(&mut self, id: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        if id.is_some() {
            window.focus(&self.focus, cx);
            self.focus_card(id, true, window, cx);
        }
    }

    fn navigate_to(&mut self, i: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(i.map(|i| self.cards[i].id.clone()), window, cx);
    }

    pub fn cycle(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards.is_empty() {
            return;
        }
        let current = self.focused.as_ref().and_then(|id| self.position(id)).map(|i| i as isize);
        let from = current.unwrap_or(if step > 0 { -1 } else { 0 });
        self.navigate_to(Some((from + step).rem_euclid(self.cards.len() as isize) as usize), window, cx);
    }

    /// Goes to the closest card in a direction. Cards off to the side count as further away.
    pub fn go(&mut self, dx: f32, dy: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(from) = self.focused_card() else {
            return self.navigate_to(if self.cards.is_empty() { None } else { Some(0) }, window, cx);
        };
        let ((x, y), id) = (from.frame.center(), from.id.clone());
        let distance = |card: &Card| {
            let (cx, cy) = card.frame.center();
            let (x, y) = (cx - x, cy - y);
            let forward = dx * x + dy * y;
            (forward > 0. && card.id != id).then_some(forward + (dy * x - dx * y).abs() * 2.)
        };
        let best = self.cards.iter().filter_map(|card| Some((distance(card)?, card.id.clone()))).min_by(|a, b| a.0.total_cmp(&b.0));
        self.navigate(best.map(|(_, id)| id), window, cx);
    }

    pub fn go_to_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.focused.as_ref().and_then(|id| self.position(id));
        let parent = self.links.iter().find(|link| Some(link.1) == current).map(|link| link.0);
        self.navigate_to(parent, window, cx);
    }
    pub fn go_to_child(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.focused.as_ref().and_then(|id| self.position(id));
        let child = self.links.iter().find(|link| Some(link.0) == current).map(|link| link.1);
        self.navigate_to(child, window, cx);
    }

    // MARK: Changing the canvas

    pub fn document(&self) -> Document {
        Document { root: self.root.clone(), nodes: self.cards.iter().map(|card| card.data.clone()).collect(), edges: self.edges.clone() }
    }

    /// Call after a finished change. It becomes a step in the history.
    pub fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_soon(window, cx);
        self.record_soon(cx);
        cx.notify();
    }

    /// Records after the current event, so an action that changes several things is one step.
    pub fn record_soon(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.is_recording, true) {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.is_recording = false;
                    this.record(cx);
                });
            })
            .detach();
        }
    }

    pub fn record(&mut self, cx: &mut Context<Self>) {
        let (nodes, edges) = if self.is_answering() {
            // An answer that is still arriving becomes one step when it is finished.
            let old: HashMap<&str, &Arc<Record>> = self.history.nodes().iter().filter_map(|n| Some((string(n, "id")?, n))).collect();
            let current = |card: &Card| if card.is_generating() { old.get(card.id.as_ref()).map(|n| (*n).clone()) } else { Some(card.data.clone()) };
            let nodes: Vec<_> = self.cards.iter().filter_map(current).collect();
            let ids: HashSet<&str> = nodes.iter().filter_map(|n| string(n, "id")).collect();
            let known = |edge: &Record, key| string(edge, key).is_some_and(|id| ids.contains(id));
            let edges = self.edges.iter().filter(|e| known(e, "fromNode") && known(e, "toNode")).cloned().collect();
            (nodes, edges)
        } else {
            (self.cards.iter().map(|card| card.data.clone()).collect(), self.edges.clone())
        };
        self.history.record(nodes, edges);
        if let Some(problem) = self.history.take_problem() {
            self.report(problem, cx);
        }
    }

    pub fn travel(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if forward && self.is_answering() {
            return;
        }
        self.cards.iter_mut().for_each(Card::stop);
        self.record(cx);
        if let Some((nodes, edges)) = self.history.travel(forward) {
            self.show(nodes, edges, window, cx);
        }
    }

    /// Makes the canvas match these records. Cards that stay the same keep their state.
    fn show(&mut self, nodes: Vec<Arc<Record>>, edges: Vec<Arc<Record>>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.focus_card(None, false, window, cx);
        self.pending = None;
        self.drag = Drag::None;
        let mut old: HashMap<SharedString, Card> = self.cards.drain(..).map(|card| (card.id.clone(), card)).collect();
        let mut changed = None;
        for node in nodes {
            let id = string(&node, "id").unwrap_or_default();
            let card = match old.remove(id) {
                Some(card) if card.data == node => card,
                other => {
                    let card = match other {
                        Some(mut card) => {
                            card.restore(node);
                            card
                        }
                        None => Card::new(node),
                    };
                    changed.get_or_insert(card.id.clone());
                    card
                }
            };
            self.cards.push(card);
        }
        old.values_mut().for_each(Card::stop);
        self.edges = edges;
        self.connect();
        self.tidy(window, cx); // Shows folded branches that lost their parent.
        self.changed(window, cx);
        self.navigate(changed, window, cx);
        if self.reading.is_some() && self.focused.is_none() {
            self.leave_reading(window, cx);
        }
    }

    /// Replaces the canvas with a document that was just read.
    pub fn load(&mut self, document: Document, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reading(window, cx);
        self.hide_composer(cx);
        self.pending = None;
        self.drag = Drag::None;
        self.gesture = Gesture::default();
        self.hover = None;
        self.popup = None;
        self.cards.iter_mut().for_each(Card::stop);
        self.history.reset(document.nodes.clone(), document.edges.clone());
        self.root = document.root;
        self.edges = document.edges;
        self.cards = document.nodes.into_iter().map(Card::new).collect();
        self.connect();
        self.welcome.update(cx, |editor, cx| editor.set_text("", cx));
        self.fit(window, cx);
        let first = self.cards.first().map(|card| card.id.clone());
        let focus = if first.is_some() { self.focus.clone() } else { self.welcome.focus_handle(cx) };
        window.focus(&focus, cx);
        self.focus_card(first, false, window, cx);
    }

    /// Deletes the selected link, or the selected card with its links.
    pub fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let card = self.focused.as_ref().and_then(|id| self.position(id));
        let line = self.selected_link;
        if card.is_none() && line.is_none() {
            return;
        }
        if let Some(i) = card {
            self.cards[i].stop();
        }
        self.record(cx);
        let nodes = self.cards.iter().enumerate().filter(|(i, _)| Some(*i) != card).map(|(_, c)| c.data.clone()).collect();
        let keeps = |i: &usize| Some(*i) != line && Some(self.links[*i].0) != card && Some(self.links[*i].1) != card;
        let edges = (0..self.edges.len()).filter(keeps).map(|i| self.edges[i].clone()).collect();
        self.show(nodes, edges, window, cx);
    }

    fn insert(&mut self, card: Value, at_back: bool) -> SharedString {
        let Value::Object(data) = card else { return "".into() };
        let card = Card::new(Arc::new(data));
        let id = card.id.clone();
        // Groups go behind the other cards.
        self.cards.insert(if at_back { 0 } else { self.cards.len() }, card);
        self.connect();
        id
    }

    /// Adds a card around a point of the canvas and starts editing it.
    pub fn add(&mut self, x: f32, y: f32, kind: &str, window: &mut Window, cx: &mut Context<Self>) -> SharedString {
        self.leave_reading(window, cx);
        self.record(cx);
        let (w, h, field, text) = match kind {
            "group" => (500, 320, "label", "Group"),
            "file" => (248, 100, "file", "Note.md"),
            "link" => (248, 100, "url", "https://"),
            _ => (420, 460, "text", NEW_IDEA),
        };
        let card = json!({"type": kind, "id": new_id(), "x": x as i64 - w / 2, "y": y as i64 - h / 2, "width": w, "height": h, field: text});
        let id = self.insert(card, kind == "group");
        self.focus_card(Some(id.clone()), true, window, cx);
        self.edit(&id, window, cx);
        if let Some(editor) = self.card(&id).and_then(|card| card.editor.clone()) {
            editor.update(cx, |editor, cx| editor.select_all(cx));
        }
        self.changed(window, cx);
        id
    }

    /// Adds a text card beside the selected one, where there is room.
    pub fn add_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> SharedString {
        self.leave_reading(window, cx);
        let (mut x, mut y) = self.to_canvas(self.area.center());
        if let Some(card) = self.focused_card() {
            (x, y) = (card.frame.right() + 274., card.frame.y + 230.);
        }
        while let Some(other) = self.first_card_in(Rect::new(x - 210., y - 230., 420., 460.)) {
            y = other.bottom() + 262.;
        }
        self.add(x, y, "text", window, cx)
    }

    fn first_card_in(&self, area: Rect) -> Option<Rect> {
        self.cards.iter().find(|card| !card.is_group() && card.frame.intersects(&area)).map(|card| card.frame)
    }

    pub fn import(&mut self, markdown: &str, window: &mut Window, cx: &mut Context<Self>) {
        if markdown.trim().is_empty() {
            return self.report("No readable text to import.", cx);
        }
        let id = self.add_card(window, cx);
        self.finish_editing(&id, window, cx);
        if let Some(card) = self.card_mut(&id) {
            card.set_raw(markdown);
        }
        self.changed(window, cx);
    }

    fn branch(&mut self, parent: &SharedString, question: &str, quote: &str, window: &mut Window, cx: &mut Context<Self>) -> Option<SharedString> {
        self.record(cx);
        let from = self.card(parent)?.frame;
        let mut area = Rect::new(from.right() + 64., from.y, 410., 440.);
        while let Some(other) = self.first_card_in(area) {
            area.y = other.bottom() + 32.;
        }
        let child = self.insert(
            json!({"id": new_id(), "type": "text", "x": area.x as i64, "y": area.y as i64, "width": 410, "height": 440,
                   "text": format!("# {question}\n\n…"), "mindMapQuestion": question}),
            false,
        );
        let mut edge = json!({"id": new_id(), "fromNode": parent.as_ref(), "toNode": child.as_ref(),
                              "fromSide": "right", "toSide": "left", "label": question});
        if !quote.is_empty() {
            edge["mindMapSelection"] = quote.into();
        }
        self.add_edge(edge);
        self.navigate(Some(child.clone()), window, cx);
        self.changed(window, cx);
        Some(child)
    }

    fn add_edge(&mut self, edge: Value) {
        if let Value::Object(edge) = edge {
            self.edges.push(Arc::new(edge));
            self.connect();
        }
    }

    /// The first call picks one end of a new link, the second one the other end.
    pub fn choose(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(source) = self.pending.take() else {
            self.pending = Some(id.clone());
            return;
        };
        let (Some(a), Some(b)) = (self.position(&source), self.position(id)) else { return };
        if a != b && !self.links.iter().any(|&link| link == (a, b) || link == (b, a)) {
            self.add_edge(json!({"id": new_id(), "fromNode": source.as_ref(), "toNode": id.as_ref()}));
            self.changed(window, cx);
        }
    }

    pub fn move_cards(&mut self, ids: &[SharedString], dx: f32, dy: f32, window: &mut Window, cx: &mut Context<Self>) {
        for id in ids {
            let scale = self.view.scale;
            let Some(card) = self.card_mut(id) else { continue };
            card.frame.x += dx / scale;
            card.frame.y += dy / scale;
            let (x, y) = (card.frame.x.round() as i64, card.frame.y.round() as i64);
            card.set("x", Some(x.into()));
            card.set("y", Some(y.into()));
        }
        self.save_soon(window, cx);
        cx.notify();
    }

    /// Collapses a card to its header, or brings it back.
    pub fn toggle_collapse(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.position(id) {
            self.set_collapsed(!self.cards[i].is_collapsed(), &[i], window, cx);
        }
    }

    /// Does the same to a card and everything that follows from it.
    pub fn toggle_branch(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let mut branch: Vec<usize> = self.position(id).into_iter().collect();
        let mut next = 0;
        while let Some(&current) = branch.get(next) {
            next += 1;
            for link in self.links.iter().filter(|link| link.0 == current) {
                if !branch.contains(&link.1) {
                    branch.push(link.1);
                }
            }
        }
        let collapses = branch.iter().any(|&i| !self.cards[i].is_collapsed());
        self.set_collapsed(collapses, &branch, window, cx);
    }

    fn set_collapsed(&mut self, value: bool, cards: &[usize], window: &mut Window, cx: &mut Context<Self>) {
        self.record(cx);
        for &i in cards {
            if value && self.owner.as_ref() == Some(&self.cards[i].id) {
                self.hide_composer(cx);
            }
            let card = &mut self.cards[i];
            if value && let Some(editor) = card.editor.take() {
                if editor.read(cx).is_focused(window) {
                    window.focus(&self.focus, cx);
                }
                card.changed();
            }
            card.set_collapsed(value);
        }
        self.changed(window, cx);
    }

    pub fn open_document(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.hide_composer(cx);
        self.focus_card(Some(id.clone()), false, window, cx);
        self.toggle_reading(window, cx);
    }

    /// Changes the text size of the selected card, or resets it.
    pub fn resize_text(&mut self, change: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.focused.clone().and_then(|id| self.position(&id)).map(|i| &mut self.cards[i]) else { return };
        if card.editor.is_some() || !card.is_text() {
            return;
        }
        let value = crate::document::integer(card.data.get("mindMapReadingSize")).unwrap_or(100);
        card.set("mindMapReadingSize", Some(change.map_or(100, |change| (value + change).clamp(60, 200)).into()));
        self.changed(window, cx);
    }

    // MARK: Editing

    pub fn edit(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.owner.as_ref() == Some(id) {
            self.hide_composer(cx);
        }
        if self.card(id).is_some_and(|card| card.is_collapsed() && !card.is_generating()) {
            self.toggle_collapse(id, window, cx);
        }
        let Some(card) = self.card(id).filter(|card| !card.is_generating()) else { return };
        let editor = match &card.editor {
            Some(editor) => editor.clone(),
            None => {
                let (raw, is_text, name, scroll) = (card.raw().to_string(), card.is_text(), card.name.clone(), card.scroll);
                let look = if is_text { Look::plain(Face::Mono, 14.) } else { Look::plain(Face::Ui, 15.) };
                let editor = cx.new(|cx| {
                    let mut editor = Editor::new(look, window, cx);
                    editor.set_text(&raw, cx);
                    editor.inset = point(crate::card::TEXT_INSET.0, crate::card::TEXT_INSET.1);
                    editor.label = name;
                    editor.scrolls = false;
                    editor.shares_undo = true;
                    editor.scroll.y = scroll;
                    editor
                });
                let id = id.clone();
                cx.subscribe_in(&editor, window, move |this, editor, event, window, cx| this.edited(&id, editor, event, window, cx)).detach();
                editor
            }
        };
        if let Some(card) = self.card_mut(id) {
            card.editor = Some(editor.clone());
            card.selection = 0..0;
            card.changed();
        }
        self.focus_card(Some(id.clone()), false, window, cx);
        window.focus(&editor.focus_handle(cx), cx);
    }

    fn edited(&mut self, id: &SharedString, editor: &Entity<Editor>, event: &EditorEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card(id).filter(|card| card.editor.as_ref() == Some(editor)) else { return };
        let is_text = card.is_text();
        match event {
            EditorEvent::Changed => {
                let text = editor.read(cx).text().to_string();
                if let Some(card) = self.card_mut(id) {
                    card.set("mindMapUnfinished", None);
                    card.set_raw(&text);
                }
                self.save_soon(window, cx);
                cx.notify();
            }
            EditorEvent::Cancel if self.owner.is_some() => self.cancel_composer(window, cx),
            EditorEvent::Cancel => self.finish_editing(id, window, cx),
            // From here on the whole edit is one step in the history.
            EditorEvent::Blurred => {
                editor.update(cx, |editor, _| editor.forget_undo());
                self.record_soon(cx);
                if !is_text && let Some(card) = self.card_mut(id) {
                    card.editor = None;
                    card.changed();
                    cx.notify();
                }
            }
            EditorEvent::Submit => {}
        }
    }

    pub fn finish_editing(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card_mut(id) else { return };
        if let Some(editor) = card.editor.take() {
            card.scroll = editor.read(cx).scroll.y;
        }
        card.changed();
        self.record_soon(cx);
        self.navigate(Some(id.clone()), window, cx);
    }

    pub fn edit_focused(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.focused.clone() {
            self.edit(&id, window, cx);
        }
    }

    // MARK: Asking

    pub fn press(&mut self, id: &SharedString, button: Button, window: &mut Window, cx: &mut Context<Self>) {
        match button {
            Button::Port => self.choose(id, window, cx),
            Button::Expand => self.open_document(id, window, cx),
            Button::Collapse => self.toggle_collapse(id, window, cx),
            Button::Ask => self.show_question(id, true, window, cx),
            Button::Retry => self.retry(id, window, cx),
            Button::Edit if self.card(id).is_some_and(|card| card.editor.is_some()) => self.finish_editing(id, window, cx),
            Button::Edit => self.edit(id, window, cx),
        }
    }

    /// The Ask or Stop command: opens the question box, moves the caret into it, or sends the question.
    pub fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.focused_card().filter(|card| card.is_text()) else { return };
        let id = card.id.clone();
        if card.is_generating() {
            return self.show_question(&id, true, window, cx); // Stops the answer.
        }
        if self.owner.as_ref() != Some(&id) {
            self.show_question(&id, true, window, cx);
        } else if self.composer.read(cx).is_focused(window) {
            self.submit(None, window, cx);
        } else {
            window.focus(&self.composer.focus_handle(cx), cx);
        }
    }

    /// Opens the question box for a card, or stops the answer that is arriving in it.
    pub fn show_question(&mut self, id: &SharedString, takes_focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card_mut(id) else { return };
        if card.is_generating() {
            card.stop();
            card.failure = Some("Stopped.".into());
            card.changed();
            return self.changed(window, cx);
        }
        card.quote = String::new();
        if card.raw() != NEW_IDEA && card.editor.is_none() && !card.selection.is_empty() {
            let rich = card.rich();
            card.quote = rich.text.get(card.selection.clone()).unwrap_or_default().into();
        }
        if self.owner.as_ref() == Some(id) {
            let draft = self.composer.read(cx).text().to_string();
            if let Some(card) = self.card_mut(id) {
                card.draft = draft;
            }
        } else {
            self.hide_composer(cx);
        }
        self.owner = Some(id.clone());
        self.focus_card(Some(id.clone()), false, window, cx);
        let Some(card) = self.card(id) else { return };
        let (draft, frame) = (card.draft.clone(), card.frame);
        let hint = if card.quote.is_empty() { "Ask a follow-up question" } else { "Explain this passage" };
        self.composer.update(cx, |editor, cx| {
            editor.placeholder = hint.into();
            editor.set_text(&draft, cx);
        });
        if takes_focus {
            window.focus(&self.composer.focus_handle(cx), cx);
        }
        if self.reading.is_none() {
            self.reveal(frame, window, cx);
        }
    }

    pub fn hide_composer(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.owner.take() else { return };
        let draft = self.composer.read(cx).text().to_string();
        if let Some(card) = self.card_mut(&id) {
            card.draft = draft;
        }
        cx.notify();
    }

    pub fn cancel_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return self.leave_reading(window, cx);
        }
        let card = self.owner.clone();
        self.hide_composer(cx);
        window.focus(&self.focus, cx);
        self.focus_card(card, false, window, cx);
    }

    /// Sends one of the three quick questions.
    pub fn ask_preset(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let question = cx.global::<Settings>().question(index, self.owner_quote().is_empty());
        self.submit(Some(question), window, cx);
    }

    pub fn owner_quote(&self) -> &str {
        self.owner.as_ref().and_then(|id| self.card(id)).map_or("", |card| &card.quote)
    }

    pub fn submit(&mut self, preset: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.owner.clone().filter(|id| self.card(id).is_some_and(|card| !card.is_generating())) else { return };
        let quote = self.owner_quote().to_string();
        let is_preset = preset.is_some();
        let mut question = preset.unwrap_or_else(|| self.composer.read(cx).text().trim().to_string());
        if question.is_empty() && !quote.is_empty() {
            question = "Explain this passage".into();
        }
        if question.is_empty() {
            return;
        }
        self.hide_composer(cx);
        let Some(card) = self.card_mut(&id) else { return };
        if !is_preset {
            card.draft.clear();
        }
        let source = if card.raw() == NEW_IDEA { String::new() } else { card.raw().to_string() };
        if source.is_empty() {
            card.set_raw(&question);
        }
        if card.editor.take().is_some() {
            card.changed();
        }
        if let Some(child) = self.branch(&id, &question, &quote, window, cx) {
            self.generate(&child, question, source, quote, window, cx);
        }
    }

    pub fn save_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.owner.clone() else { return };
        let body = self.composer.read(cx).text().trim().to_string();
        if body.is_empty() {
            return;
        }
        let quote = self.owner_quote().to_string();
        self.hide_composer(cx);
        if let Some(card) = self.card_mut(&id) {
            card.draft.clear();
        }
        let child = self.branch(&id, "Note", &quote, window, cx);
        if let Some(card) = child.and_then(|child| self.position(&child)).map(|i| &mut self.cards[i]) {
            card.set("mindMapQuestion", None);
            card.set_raw(&body);
        }
        self.changed(window, cx);
    }

    pub fn rate(&mut self, value: i64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.owner.clone() else { return };
        if let Some(card) = self.card_mut(&id) {
            let same = crate::document::integer(card.data.get("mindMapRating")) == Some(value);
            card.set("mindMapRating", (!same).then(|| value.into()));
        }
        self.changed(window, cx);
    }

    /// Asks the question typed on an empty canvas.
    pub fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.welcome.read(cx).text().trim().to_string();
        if question.is_empty() {
            return;
        }
        self.welcome.update(cx, |editor, cx| editor.set_text("", cx));
        let (x, y) = self.to_canvas(self.area.center());
        let id = self.add(x, y, "text", window, cx);
        if let Some(card) = self.card_mut(&id) {
            card.set("mindMapQuestion", Some(question.as_str().into()));
            card.set_raw(&format!("# {question}\n\n…"));
        }
        self.finish_editing(&id, window, cx);
        self.generate(&id, question, String::new(), String::new(), window, cx);
    }

    pub fn retry(&mut self, id: &SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let Some(i) = self.position(id) else { return };
        let Some(question) = string(&self.cards[i].data, "mindMapQuestion").filter(|_| self.cards[i].can_retry()) else { return };
        let question = question.to_string();
        let link = self.links.iter().position(|link| link.1 == i);
        let source = link.map(|l| self.cards[self.links[l].0].raw().to_string()).unwrap_or_default();
        let quote = link.and_then(|l| string(&self.edges[l], "mindMapSelection")).unwrap_or_default().to_string();
        self.generate(id, question, source, quote, window, cx);
    }

    fn generate(&mut self, id: &SharedString, question: String, source: String, selection: String, window: &mut Window, cx: &mut Context<Self>) {
        let settings = cx.global::<Settings>();
        let provider = settings.text("provider");
        let request = Request {
            key: if provider == "OpenRouter" { settings.key() } else { None },
            provider,
            model: settings.text("model"),
            endpoint: provider::endpoint(),
            question: question.clone(),
            source,
            selection,
        };
        let cancel = Cancel::default();
        let (sender, mut parts) = futures::channel::mpsc::unbounded::<Result<String, String>>();
        let stop = cancel.clone();
        std::thread::spawn(move || {
            let result = provider::answer(&request, &stop, |part| {
                let _ = sender.unbounded_send(Ok(part.into()));
            });
            if let Err(error) = result {
                let _ = sender.unbounded_send(Err(error.to_string()));
            }
        });
        let Some(card) = self.card_mut(id) else { return };
        card.failure = None;
        card.attempt += 1;
        card.set("mindMapUnfinished", Some(true.into()));
        let (attempt, card_id) = (card.attempt, id.clone());
        let task = cx.spawn_in(window, async move |this, cx| {
            let mut body = String::new();
            let mut problem = None;
            let mut shown: Option<Instant> = None;
            while let Some(part) = parts.next().await {
                match part {
                    Ok(part) => body.push_str(&part),
                    Err(error) => problem = Some(error),
                }
                if problem.is_none() && shown.is_none_or(|at| at.elapsed() > Duration::from_millis(80)) {
                    shown = Some(Instant::now());
                    let _ = this.update_in(cx, |this, window, cx| this.show_answer(&card_id, attempt, &question, &body, window, cx));
                }
            }
            let _ = this.update_in(cx, |this, window, cx| {
                if problem.is_none() || !body.is_empty() {
                    this.show_answer(&card_id, attempt, &question, &body, window, cx);
                }
                let Some(card) = this.card_mut(&card_id).filter(|card| card.attempt == attempt) else { return };
                if problem.is_none() {
                    card.set("mindMapUnfinished", None);
                }
                card.failure = problem;
                // Dropping the task here ends it, and nothing is left to do.
                card.generation = None;
                card.changed();
                this.changed(window, cx);
            });
        });
        card.generation = Some(Generation { cancel, _task: task });
        card.changed();
        self.changed(window, cx);
    }

    fn show_answer(&mut self, id: &SharedString, attempt: usize, question: &str, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card_mut(id).filter(|card| card.attempt == attempt) else { return };
        card.set_raw(&format!("# {question}\n\n{body}"));
        self.save_soon(window, cx);
        cx.notify();
    }

    // MARK: Reading mode, the sidebar and tidying

    pub fn toggle_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return self.leave_reading(window, cx);
        }
        let Some(card) = self.focused_card().or(self.cards.first()) else { return };
        let id = card.id.clone();
        if card.editor.is_some() {
            self.finish_editing(&id, window, cx);
        }
        self.reading = Some(Reading { view: self.view, scroll: 0., card: id.clone(), layout: None, area: Bounds::default() });
        window.focus(&self.focus, cx);
        self.focus_card(Some(id), false, window, cx);
        self.show_page(cx);
        self.update_menus(cx);
    }

    pub fn leave_reading(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(reading) = self.reading.take() {
            self.hide_composer(cx);
            if self.composer.read(cx).is_focused(window) {
                window.focus(&self.focus, cx);
            }
            self.drag = Drag::None;
            self.view = reading.view;
            self.moved(window, cx);
            self.raster_scale = self.view.scale;
            self.update_menus(cx);
        }
    }

    fn show_page(&mut self, cx: &mut Context<Self>) {
        if let (Some(reading), Some(id)) = (self.reading.as_mut(), self.focused.clone()) {
            (reading.card, reading.scroll, reading.layout) = (id, 0., None);
            self.list.scroll_to_item(0, ScrollStrategy::Top);
            self.offer_question(cx);
            cx.notify();
        }
    }

    /// A document always has the question box below it.
    fn offer_question(&mut self, cx: &mut Context<Self>) {
        self.hide_composer(cx);
        let Some(id) = self.focused.clone() else { return };
        let Some(card) = self.card_mut(&id).filter(|card| card.is_text()) else { return };
        card.quote.clear();
        let draft = card.draft.clone();
        self.owner = Some(id);
        self.composer.update(cx, |editor, cx| {
            editor.placeholder = "Ask a follow-up question".into();
            editor.set_text(&draft, cx);
        });
    }

    pub fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_reading(window, cx);
        self.sidebar = !self.sidebar;
        self.update_menus(cx);
        if let Some(frame) = self.focused_card().map(|card| card.frame) {
            self.reveal(frame, window, cx);
        }
        cx.notify();
    }

    fn update_menus(&self, cx: &mut Context<Self>) {
        crate::actions::install_menus(self.reading.is_some(), self.sidebar, cx);
    }

    /// The cards the list beside the text or the canvas shows.
    pub fn listed(&self) -> Vec<usize> {
        if self.reading.is_none() {
            return (0..self.cards.len()).collect();
        }
        let current = self.focused.as_ref().and_then(|id| self.position(id));
        self.links.iter().filter(|link| Some(link.0) == current).map(|link| link.1).collect()
    }

    /// Folds branches that nobody has looked at for a while, if Settings asks for it.
    pub fn tidy(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.reading.is_some() {
            return;
        }
        let settings = cx.global::<Settings>();
        let enabled = settings.is_on("autoTidy");
        let patience = Duration::from_secs(60 * settings.number("foldMinutes").max(1) as u64);
        let active: HashSet<usize> = self.focused.as_ref().map(|id| self.trail(id)).unwrap_or_default().into_iter().collect();
        let children: HashSet<usize> = self.links.iter().map(|link| link.1).collect();
        for (i, card) in self.cards.iter_mut().enumerate() {
            if active.contains(&i) {
                card.last_viewed = Instant::now();
            }
            let hidden = enabled
                && children.contains(&i)
                && !active.contains(&i)
                && card.last_viewed.elapsed() > patience
                && !card.is_generating()
                && card.editor.is_none();
            if hidden != card.hidden {
                card.hidden = hidden;
                cx.notify();
            }
        }
    }

    pub fn show_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cards.iter_mut().for_each(|card| card.last_viewed = Instant::now());
        self.tidy(window, cx);
        self.fit(window, cx);
    }

    // MARK: Small things on screen

    pub fn report(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.status = Some(message.into());
        cx.notify();
    }

    /// Remembers which button is under the pointer, and shows its name after a moment.
    pub fn hover(&mut self, over: Option<(SharedString, Button)>, cx: &mut Context<Self>) {
        if self.hover.as_ref().map(|(id, button, _)| (id, button)) == over.as_ref().map(|(id, button)| (id, button)) {
            return;
        }
        self.hover = over.map(|(id, button)| (id, button, Instant::now()));
        self.hover_timer = self.hover.is_some().then(|| {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TOOLTIP_AFTER).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            })
        });
        cx.notify();
    }

    /// Scrolls the text of a card and shows its scroll bar for a moment.
    pub fn scroll_card(&mut self, id: &SharedString, distance: f32, cx: &mut Context<Self>) {
        let Some(card) = self.card_mut(id) else { return };
        if let Some(editor) = card.editor.clone() {
            return editor.update(cx, |editor, cx| editor.scroll_by(distance, cx));
        }
        card.scroll_by(distance);
        if card.overflow() > 0. {
            card.scrolled_at = Some(Instant::now());
        }
        let id = id.clone();
        self.fade = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_millis(700)).await;
            for _ in 0..17 {
                let _ = this.update(cx, |_, cx| cx.notify());
                cx.background_executor().timer(Duration::from_millis(16)).await;
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(card) = this.card_mut(&id) {
                    card.scrolled_at = None;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Whether a scroll over this card can move its text.
    pub fn has_more_text(&self, id: &SharedString, cx: &App) -> bool {
        self.card(id).is_some_and(|card| match &card.editor {
            Some(editor) => editor.read(cx).overflow() > 1.,
            None => card.overflow() > 1.,
        })
    }

    pub fn window_point(&self, x: f32, y: f32) -> Point<Pixels> {
        self.area.origin + point(px((x - self.view.x) * self.view.scale), px((y - self.view.y) * self.view.scale))
    }
    pub fn window_bounds(&self, area: &Rect) -> Bounds<Pixels> {
        Bounds { origin: self.window_point(area.x, area.y), size: size(px(area.w * self.view.scale), px(area.h * self.view.scale)) }
    }
}

pub const TOOLTIP_AFTER: Duration = Duration::from_millis(700);
