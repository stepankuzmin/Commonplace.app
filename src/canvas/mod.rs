//! The canvas: what is on it, where it is on the screen, and what the mouse and the trackpad do to it.

pub mod agent;
mod answers;
pub mod library;
mod asking;
mod attached;
mod auto_tidy;
mod content;
mod convert;
mod edge_scroll;
mod dots;
mod fold;
pub mod camera;
pub mod card;
pub mod edges;
pub mod gesture;
pub mod letters;
mod menu;
mod note;
mod paint;
mod palette;
mod panes;
mod pdf;
pub mod pins;
pub(crate) mod place;
mod reaction;
mod reader;
mod remove;
mod rename;
mod tail;
mod setup;
mod share;
mod taskbar;
mod tidy;
mod toast;
mod view;
mod wake;
mod writing;

use crate::{
    composer::Composer,
    hole::{Hole, Update},
    motion::Fade,
    store::{Saver, Store},
    text::{layout::TextLayout, markdown::Document},
    theme::Theme,
};
use camera::{Camera, Rect};
use card::Card;
use gesture::{Phase, Scroll, Target};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PinchEvent, Pixels, Point, Render, RenderImage, ScrollDelta, ScrollEvent, Styled, Task, TouchPhase, Window, actions, div, prelude::FluentBuilder, px,
};
use letters::Letters;
use view::TextView;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

actions!(canvas, [Undo, Help, Settings, Tidy, Copy, SelectAll, Read, Back, Alone, NextMark, LastMark, Left, Right, OpenMark, Source, LineUp, LineDown, PageUp, PageDown, Top, End]);

/// The keys of the canvas and the reader.
pub fn keys() -> Vec<KeyBinding> {
    const CANVAS: Option<&str> = Some("Canvas");
    const READER: Option<&str> = Some("Reader");
    let mut keys = vec![
        KeyBinding::new("t", Tidy, CANVAS),
        KeyBinding::new("space", Read, CANVAS),
        KeyBinding::new("escape", Back, CANVAS),
        KeyBinding::new("escape", Back, READER),
        KeyBinding::new("f", Alone, READER),
        KeyBinding::new("j", NextMark, READER),
        KeyBinding::new("k", LastMark, READER),
        KeyBinding::new("left", Left, READER),
        KeyBinding::new("right", Right, READER),
        KeyBinding::new("enter", OpenMark, READER),
        KeyBinding::new("backspace", Source, READER),
        KeyBinding::new("up", LineUp, READER),
        KeyBinding::new("down", LineDown, READER),
        KeyBinding::new("pageup", PageUp, READER),
        KeyBinding::new("shift-space", PageUp, READER),
        KeyBinding::new("pagedown", PageDown, READER),
        KeyBinding::new("space", PageDown, READER),
        KeyBinding::new("home", Top, READER),
        KeyBinding::new("cmd-up", Top, READER),
        KeyBinding::new("end", End, READER),
        KeyBinding::new("cmd-down", End, READER),
    ];
    for context in [CANVAS, READER] {
        keys.extend([KeyBinding::new("cmd-,", Settings, context), KeyBinding::new("cmd-c", Copy, context), KeyBinding::new("cmd-a", SelectAll, context), KeyBinding::new("cmd-z", Undo, context), KeyBinding::new("?", Help, context)]);
    }
    keys.extend(library::keys());
    keys.extend(rename::keys());
    keys.extend(palette::keys());
    keys.extend(note::keys());
    keys
}

/// The zoom counts as changing for this long after the last change.
const ZOOM_REST: Duration = Duration::from_millis(120);
/// Letters for other zoom levels are drawn only when nothing has happened for this long.
const IDLE: Duration = Duration::from_millis(200);
/// Changes are saved when nothing has changed for this long.
const SAVE_PAUSE: Duration = Duration::from_millis(400);
/// Below this zoom, the buttons on cards are too small to see, and cards have none.
const BUTTONS: f32 = 0.3;
/// How far down the buttons at the top of the window reach.
const TASKBAR: f32 = 40.;
/// How long the canvas takes to move to a card.
const GLIDE: Duration = Duration::from_millis(270);
/// How long a passage or a card stands out after a jump to it.
const FLASH: Duration = Duration::from_millis(520);

/// Selected text. The pointer went down at `anchor`, which is a letter, a word or a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub struct Selection {
    pub card: usize,
    anchor: Range<usize>,
    pub range: Range<usize>,
    /// 1 selects letters, 2 words and 3 paragraphs.
    clicks: usize,
}

/// How much the edge to a card and the passage it is about stand out.
struct Glow {
    edge: Fade,
    mark: Fade,
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    Pan { from: Point<Pixels>, camera: Camera },
    /// Cards keep their distance to the pointer on the canvas.
    Cards { grab: (f32, f32), origins: Vec<(usize, f32, f32)> },
    /// The corner of a card keeps its distance to the pointer.
    Corner { card: usize, grab: (f32, f32) },
    /// A pinned window keeps its distance to the pointer in the window of the app.
    Window { card: usize, grab: (f32, f32) },
    Select,
    /// Something on the pages of a PDF.
    Page { card: usize, surface: pdf::Surface, act: pdf::Act },
}

/// The part of a card at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Head,
    Body,
    /// The word that stops the answer of the card or the button that asks again.
    Tail,
    /// The button that folds the card.
    Fold,
    /// The button that opens the document in the reader.
    Open,
    /// The button of a pinned window that shows the place of its card on the canvas.
    Locate,
    /// The pin that closes a pinned window.
    Unpin,
    /// The place of a pinned card on the canvas.
    Origin,
    /// The button that opens the menu.
    Menu,
    /// The corner that changes the size.
    Corner,
}

/// A card on its way from the dot of its note to its place on the canvas.
struct Flight {
    card: usize,
    /// Where it started, in the window.
    from: Bounds<Pixels>,
    since: Instant,
}

pub struct Canvas {
    library: library::Library,
    /// The open menu of the taskbar, with the keyboard.
    menu: Option<(library::Menu, FocusHandle)>,
    toasts: Vec<toast::Toast>,
    hole: Option<Hole>,
    setup: setup::Setup,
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
    /// Pinned cards from back to front.
    pins: Vec<usize>,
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
    content: content::Content,
    pdfs: pdf::Pdfs,
    attached: attached::Attached,
    popup: Option<asking::Popup>,
    card_menu: Option<menu::Menu>,
    note: Option<note::NotePanel>,
    writing: Option<writing::Writing>,
    reaction_tip: Option<reaction::ReactionTip>,
    /// The dot or the passage under the pointer.
    pointed: Option<dots::Pointed>,
    flight: Option<Flight>,
    renaming: Option<rename::Rename>,
    /// Notes that became questions and have no answer yet, as they were.
    conversions: HashMap<String, crate::hole::Node>,
    /// The branch that can be brought back.
    removal: Option<remove::Removal>,
    palette: Option<palette::Palette>,
    /// Waits until it is time to look for agents that have been quiet for too long.
    agent_watch: Option<Task<()>>,
    /// The title of the banner about the agent that the person has closed.
    closed_banner: Option<&'static str>,
    reader: reader::Reader,
    tabs: panes::TabTitles,
    /// The document the person was in last, by its id.
    current: String,
    /// The canvas moves from one place to another since then.
    glide: Option<(Camera, Camera, Instant)>,
    /// The card or passage that stands out since then.
    flash: Option<(usize, Instant)>,
    glows: HashMap<usize, Glow>,
    drawers: HashMap<String, asking::Drawer>,
    /// Cards slide or appear until then.
    moves_until: Option<Instant>,
    auto_tidy: auto_tidy::AutoTidy,
    /// The last step of the canvas under a card that is dragged to the edge of the window.
    edge_scrolled_at: Option<Instant>,
    /// Frames keep coming until then, even when nothing changes.
    awake_until: Option<Instant>,
}

impl Canvas {
    pub fn new(store: Store, saver: Saver, cx: &mut Context<Self>) -> Self {
        Self {
            hole: None,
            library: Default::default(),
            menu: None,
            toasts: vec![],
            setup: Default::default(),
            store,
            saver,
            saving: None,
            is_document_changed: false,
            has_moved_view: false,
            cards: vec![],
            order: vec![],
            pins: vec![],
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
            content: Default::default(),
            pdfs: Default::default(),
            attached: Default::default(),
            popup: None,
            card_menu: None,
            note: None,
            writing: None,
            reaction_tip: None,
            pointed: None,
            flight: None,
            renaming: None,
            conversions: HashMap::new(),
            removal: None,
            palette: None,
            agent_watch: None,
            closed_banner: None,
            reader: reader::Reader::new(),
            tabs: Default::default(),
            current: String::new(),
            glide: None,
            flash: None,
            glows: HashMap::new(),
            drawers: HashMap::new(),
            moves_until: None,
            auto_tidy: Default::default(),
            edge_scrolled_at: None,
            awake_until: None,
        }
    }

    /// Saves the open Rabbithole and ends everything that belongs to it.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_entry(window, cx);
        window.focus(&self.focus, cx);
        self.library.end();
        self.drop_removal_toast();
        self.finish_removal();
        self.stop_all_answers();
        self.save();
        self.closed_banner = None;
        (self.popup, self.card_menu, self.renaming, self.note) = (None, None, None, None);
        (self.pointed, self.reaction_tip, self.flight) = (None, None, None);
        self.conversions.clear();
        self.writing = None;
        self.palette = None;
        self.content = Default::default();
        self.attached.clear();
        self.layouts.clear();
        self.drawers.clear();
        (self.selection, self.hovered, self.drag) = (None, None, Drag::None);
        self.scroll.end();
    }

    /// Replaces everything on the canvas and returns to where the person was.
    pub fn show(&mut self, hole: Hole, cards: Vec<Card>, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx);
        let (hole, changed) = self.latest(hole, cx);
        self.order = (0..cards.len()).filter(|i| !cards[*i].is_docked).collect();
        self.pins = self.order.iter().copied().filter(|i| cards[*i].pin.is_some()).collect();
        self.cards = cards;
        self.link_cards();
        let view = &hole.view_state["view"];
        let part = |name: &str| view[name].as_f64().map(|part| part as f32);
        let camera = (|| Some(Camera { x: part("x")?, y: part("y")?, scale: part("scale")? }))();
        self.has_moved_view = camera.is_some();
        self.frames_all = camera.is_none();
        self.camera = camera.unwrap_or(self.camera);
        let known = hole.view_state["node_id"].as_str().filter(|id| hole.node(id).is_some());
        self.current = known.unwrap_or(&hole.root_id).to_string();
        let state = hole.view_state.clone();
        self.hole = Some(hole);
        self.show_latest(changed, cx);
        self.undo_unfinished_texts(cx);
        self.restore_reader(&state, window, cx);
        self.warm(self.current.clone());
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        let composer = cx.new(|cx| Composer::new(7, window, cx));
        let events = cx.subscribe_in(&composer, window, |canvas, _, event, window, cx| canvas.reader_event(event, window, cx));
        self.reader.composer = Some((composer, events));
        // The first sideways title takes 22 ms, because AppKit prepares its fonts. Later ones take 0.1 ms.
        cx.background_spawn(async move {
            timer.await;
            crate::sideways::draw("A", 12., gpui::black(), 40., 40., 2.);
        })
        .detach();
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
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.drop_toast(true);
        self.finish_removal();
        self.stop_all_answers();
        self.save();
        self.leave_agents(cx);
        self.saver.flush();
        self.store.forget_removed();
    }

    fn view_state(&self) -> Value {
        let Camera { x, y, scale } = self.camera;
        let cards: Map<String, Value> = self.cards.iter().map(Card::live).filter(|card| card.scroll > 0.).map(|card| (card.id.clone(), card.scroll.into())).collect();
        let mut state = json!({ "node_id": self.current, "cards": cards });
        self.reader_state(&mut state);
        if self.has_moved_view {
            state["view"] = json!({ "x": x, "y": y, "scale": scale });
        }
        state
    }

    /// The part of the canvas that no buttons cover.
    fn clear_area(&self) -> Rect {
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        Rect { x: 0., y: TASKBAR, w, h: h - TASKBAR }
    }

    /// Where all cards can be seen.
    fn camera_for_all(&self) -> Option<Camera> {
        let content = self.order.iter().map(|i| self.cards[*i].frame()).reduce(|all, frame| all.union(&frame))?;
        let clear = self.clear_area();
        let camera = Camera::framing(content, clear.w, clear.h);
        Some(Camera { x: camera.x + clear.x, y: camera.y + clear.y, ..camera })
    }

    fn frame_all(&mut self) {
        self.camera = self.camera_for_all().unwrap_or(self.camera);
    }

    fn show_all(&mut self, is_instant: bool, cx: &mut Context<Self>) {
        if let Some(camera) = self.camera_for_all() {
            self.fly_to(camera, is_instant, cx);
        }
    }

    /// Moves the canvas. What the keyboard asks for is there at once, and only the pointer gets a movement to follow.
    fn fly_to(&mut self, to: Camera, is_instant: bool, cx: &mut Context<Self>) {
        self.glide = None;
        if is_instant || cx.reduce_motion() { self.camera = to } else { self.glide = Some((self.camera, to, Instant::now())) }
        self.save_soon(true, cx);
        cx.notify();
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

    /// The front card at a point of the window, and the part of it that is there. Pinned cards are before all others.
    fn hit(&self, at: Point<Pixels>) -> Option<(usize, Part)> {
        let part = |card: &Card, camera: Camera| {
            let (x, y) = camera.to_canvas(at.x.into(), at.y.into());
            card.part_at(x, y, camera.scale >= BUTTONS)
        };
        let pinned = self.pins.iter().rev().find_map(|&i| Some((i, part(self.cards[i].live(), self.camera_of(i))?)));
        pinned.or_else(|| {
            self.order.iter().rev().find_map(|&i| {
                let part = part(&self.cards[i], self.camera)?;
                Some((i, if self.cards[i].pin.is_some() { Part::Origin } else { part }))
            })
        })
    }

    /// Where a card is on the screen: a pinned one stays while the canvas moves.
    fn camera_of(&self, card: usize) -> Camera {
        self.cards[card].pin.as_ref().map_or(self.camera, |pin| pin.camera)
    }

    fn raise(&mut self, card: usize) {
        let order = if self.cards[card].pin.is_some() { &mut self.pins } else { &mut self.order };
        if order.last() != Some(&card) {
            order.retain(|other| *other != card);
            order.push(card);
        }
    }

    /// The text of a card where the person sees it now: in the reader or on the canvas.
    fn text_view(&self, card: usize) -> TextView<'_> {
        if self.reader.is_shown
            && let Some(pane) = self.reader.index_of(&self.cards[card].id)
        {
            return self.pane_view(pane);
        }
        let (card, camera) = (self.cards[card].live(), self.camera_of(card));
        let (x, y) = card.text_origin();
        TextView { layout: &card.layout, shifts: &card.shifts, origin: camera.place(x, y), scale: camera.scale, clip: camera.place_rect(card.body()) }
    }

    /// The letter, word or paragraph at a point of the window.
    fn unit_at(&self, card: usize, at: Point<Pixels>, clicks: usize) -> Range<usize> {
        let view = self.text_view(card);
        let (x, y) = view.to_text(at);
        let index = if clicks < 2 { view.layout.index_at(x, y, view.shifts) } else { view.layout.letter_at(x, y, view.shifts) };
        unit_at(&view.layout.document, index, clicks)
    }

    /// Opens what a dot stands for, or a note whose text is pressed twice. Returns whether there was something to open.
    fn press_margin(&mut self, card: usize, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dot = self.dot_at(card, event.position);
        let passage = || self.passage_at(card, event.position).filter(|child| event.click_count == 2 && self.cards[*child].is_docked);
        let Some(child) = dot.or_else(passage) else { return false };
        if self.is_reaction(child) {
            return true;
        }
        if self.cards[child].is_docked {
            self.open_note(child, dot.is_some(), event.click_count == 2, window, cx);
        } else {
            let id = self.cards[child].id.clone();
            self.open_in_reader(&id, window, cx);
        }
        true
    }

    /// Selects the letter, word or paragraph under the pointer, or extends the selection to it.
    fn start_selection(&mut self, card: usize, event: &MouseDownEvent) {
        self.clear_page_selection();
        let unit = self.unit_at(card, event.position, event.click_count);
        self.selection = match self.selection.take().filter(|selection| event.modifiers.shift && selection.card == card) {
            Some(selection) => Some(Selection { range: selection.anchor.start.min(unit.start)..selection.anchor.end.max(unit.end), ..selection }),
            None => Some(Selection { card, anchor: unit.clone(), range: unit, clicks: event.click_count }),
        };
    }

    /// Where a card can be read.
    fn camera_for(&self, card: usize) -> Camera {
        let frame = self.cards[card].frame();
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        let scale = ((w - 120.) / frame.w).min((h - 120.) / frame.h).clamp(0.75, 1.);
        let (x, y) = frame.center();
        Camera { x: w / 2. - x * scale, y: h / 2. - y * scale, scale }
    }

    /// Moves the canvas until a card can be read.
    fn dive_to(&mut self, card: usize, is_instant: bool, cx: &mut Context<Self>) {
        self.fly_to(self.camera_for(card), is_instant, cx);
        self.raise(card);
        self.flash = Some((card, Instant::now()));
    }

    /// Shows new frames while cards slide or appear.
    fn cards_move_for(&mut self, time: Duration) {
        self.moves_until = self.moves_until.max(Some(Instant::now() + time));
    }

    /// How much a card stands out after a jump to it. It fades at the end.
    fn flash_of(&self, card: usize) -> f32 {
        const FADE: f32 = 0.16;
        let left = |at: Instant| (FLASH.as_secs_f32() - at.elapsed().as_secs_f32()) / FADE;
        self.flash.filter(|(flashing, _)| *flashing == card).map_or(0., |(_, at)| 1. - crate::motion::ease_out(1. - left(at).clamp(0., 1.)))
    }

    /// Lights the edge of the card under the pointer and the passage it is about, or those of the passage under the pointer.
    fn light_up(&mut self, card: Option<usize>, cx: &Context<Self>) {
        let lit = [card, self.pointed.map(|pointed| pointed.child)];
        for card in lit.into_iter().flatten() {
            self.glows.entry(card).or_insert_with(|| Glow { edge: Fade::new(false, Duration::from_millis(220)), mark: Fade::new(false, Duration::from_millis(120)) });
        }
        for (card, glow) in &mut self.glows {
            let is_lit = lit.contains(&Some(*card));
            glow.edge.set(is_lit, !cx.reduce_motion());
            glow.mark.set(is_lit, !cx.reduce_motion());
        }
    }

    fn edge_glow(&self, card: usize) -> f32 {
        self.glows.get(&card).map_or(0., |glow| glow.edge.amount())
    }

    fn mark_glow(&self, card: usize) -> f32 {
        self.glows.get(&card).map_or(0., |glow| glow.mark.amount()).max(self.flash_of(card))
    }

    /// Moves everything that moves on its own. Returns whether another frame is needed.
    fn step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some((from, to, since)) = self.glide {
            let share = (since.elapsed().as_secs_f32() / GLIDE.as_secs_f32()).min(1.);
            let between = |from: f32, to: f32| from + (to - from) * crate::motion::ease_in_out(share);
            self.camera = Camera { x: between(from.x, to.x), y: between(from.y, to.y), scale: between(from.scale, to.scale) };
            self.zoomed_at = Some(Instant::now());
            if share == 1. {
                (self.camera, self.glide) = (to, None);
            }
        }
        if self.flash.is_some_and(|(_, at)| at.elapsed() > FLASH) {
            self.flash = None;
        }
        self.glows.retain(|_, glow| !glow.edge.is_gone());
        let is_glowing = self.glows.values().any(|glow| glow.edge.is_moving());
        self.moves_until = self.moves_until.filter(|until| *until > Instant::now());
        self.pause_auto_tidy(window);
        self.flight = self.flight.take().filter(|flight| flight.since.elapsed() < paint::FLIGHT);
        self.step_reader(window, cx) | self.flight.is_some() | self.step_edge_scroll(window, cx) | is_glowing | self.moves_until.is_some() | self.glide.is_some() | self.flash.is_some() | (!cx.reduce_motion() && self.shows_writing())
    }

    /// Whether an answer is arriving on the screen. Its caret moves, so every frame is new.
    fn shows_writing(&self) -> bool {
        let visible = self.visible();
        self.cards.iter().any(|card| {
            let is_on_screen = if self.reader.is_shown { self.reader.index_of(&card.id).is_some() } else { card.body().intersects(&visible) };
            // An open document shows a turning ring for each answer below it.
            let is_below_open = || self.reader.is_shown && card.parent.as_ref().is_some_and(|parent| self.reader.index_of(parent).is_some());
            card.tail.caret().is_some_and(|(_, moves)| moves) && (is_on_screen || is_below_open())
        })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        if self.press_pdf_button(event.position, cx) {
            return;
        }
        window.focus(&self.focus, cx);
        (self.popup, self.glide) = (None, None);
        self.active_at = Instant::now();
        let Some((card, part)) = self.hit(event.position) else {
            self.selection = None;
            self.clear_page_selection();
            if event.click_count == 2 {
                return self.start_note(event.position, window, cx);
            }
            self.drag = Drag::Pan { from: event.position, camera: self.camera };
            return cx.notify();
        };
        let (x, y) = self.camera_of(card).to_canvas(event.position.x.into(), event.position.y.into());
        self.raise(card);
        if part != Part::Origin {
            self.engage(card, cx);
        }
        match part {
            Part::Head if event.click_count == 2 && self.is_on_title(card, event.position) => self.rename(card, window, cx),
            Part::Menu => self.toggle_card_menu(card, window, cx),
            Part::Head if event.click_count == 2 => {
                let id = self.cards[card].id.clone();
                self.open_in_reader(&id, window, cx);
            }
            Part::Head if self.cards[card].pin.is_some() => {
                let camera = self.camera_of(card);
                self.drag = Drag::Window { card, grab: (f32::from(event.position.x) - camera.x, f32::from(event.position.y) - camera.y) };
            }
            Part::Head => {
                let moving = if event.modifiers.shift { self.branch(card) } else { vec![card] };
                let origins = moving.into_iter().map(|i| (i, self.cards[i].x, self.cards[i].y)).collect();
                self.drag = Drag::Cards { grab: (x, y), origins };
            }
            Part::Open => {
                let id = self.cards[card].id.clone();
                self.open_in_reader(&id, window, cx);
            }
            Part::Fold => self.fold(card, fold::Scope::Card, cx),
            Part::Unpin => self.set_pinned(card, false, window, cx),
            Part::Locate => self.show_origin(card, false, cx),
            Part::Origin => {}
            Part::Corner => {
                let card_shown = self.cards[card].live();
                self.drag = Drag::Corner { card, grab: (x - card_shown.w, y - card_shown.max_h) };
            }
            Part::Tail => {
                let id = self.cards[card].id.clone();
                match self.running.get(&id) {
                    Some(running) => running.stop(),
                    None => self.start_answer(&id, cx),
                }
            }
            Part::Body if self.press_margin(card, event, window, cx) => {}
            Part::Body if event.click_count == 2 && self.cards[card].is_note && self.passage_at(card, event.position).is_none() && self.text_view(card).link_at(event.position).is_none() => {
                self.write_on_card(card, window, cx);
            }
            Part::Body if self.cards[card].is_pdf => self.pdf_pressed(card, event, window, cx),
            Part::Body => {
                self.start_selection(card, event);
                self.drag = Drag::Select;
            }
        }
        cx.notify();
    }

    /// Gives a card another size, and its text another width.
    fn resize(&mut self, card: usize, w: f32, h: f32, window: &Window) {
        let system = window.text_system().clone();
        if let Some(node) = self.hole.as_ref().and_then(|hole| hole.node(&self.cards[card].id)) {
            self.cards[card].live_mut().resize(node, w.max(240.), h.max(160.), &system);
        }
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
        if !event.dragging() {
            self.drag = Drag::None; // The button may have been released outside the window.
        }
        if matches!(self.drag, Drag::None) {
            // The field below a card belongs to it.
            let below = self.hovered.filter(|card| {
                let (x, y) = self.camera_of(*card).to_canvas(event.position.x.into(), event.position.y.into());
                self.below_card(*card, cx).is_some_and(|below| below.contains(x, y))
            });
            let hovered = below.or_else(|| self.hit(event.position).filter(|(_, part)| *part != Part::Origin).map(|(card, _)| card));
            let before = std::mem::replace(&mut self.hovered, hovered);
            self.point_at(hovered.filter(|card| !self.cards[*card].is_collapsed), event.position, cx);
            self.light_up(hovered, cx);
            if before != hovered {
                if let Some(card) = before {
                    self.left_card(card, window, cx);
                }
                cx.notify();
            }
            return;
        }
        self.drag_to(event.position, window, cx);
    }

    /// Moves what the pointer holds to where the pointer is.
    fn drag_to(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        match &self.drag {
            Drag::None => return,
            Drag::Pan { from, camera } => {
                let moved = at - *from;
                self.camera = Camera { x: camera.x + f32::from(moved.x), y: camera.y + f32::from(moved.y), ..*camera };
                self.save_soon(true, cx);
            }
            Drag::Cards { grab, origins } => {
                let (x, y) = self.to_canvas(at);
                let (dx, dy) = (x - grab.0, y - grab.1);
                for (card, from_x, from_y) in origins {
                    (self.cards[*card].x, self.cards[*card].y) = (from_x + dx, from_y + dy);
                }
            }
            Drag::Corner { card, grab } => {
                let (x, y) = self.camera_of(*card).to_canvas(at.x.into(), at.y.into());
                self.resize(*card, x - grab.0, y - grab.1, window);
            }
            Drag::Window { card, grab } => self.move_window(*card, f32::from(at.x) - grab.0, f32::from(at.y) - grab.1),
            Drag::Select => self.select_to(at, cx),
            Drag::Page { card, surface, act } => self.pdf_dragged(*card, *surface, *act, at, cx),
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
                fold::translate(hole, &card.id, ((card.x - from_x).into(), (card.y - from_y).into()));
                has_moved = true;
            }
        }
        if has_moved {
            self.save_soon(false, cx);
        }
    }

    fn select_to(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Selection { card, clicks, .. }) = self.selection.clone() else { return };
        // Dragging past the edge scrolls towards the pointer.
        let view = self.text_view(card);
        let past = f32::from((at.y - view.clip.top()).min(px(0.)) + (at.y - view.clip.bottom()).max(px(0.))) * 0.2 / view.scale;
        match self.reader.index_of(&self.cards[card].id).filter(|_| self.reader.is_shown) {
            Some(pane) => drop(self.scroll_pane(pane, past, cx)),
            None => drop(self.cards[card].live_mut().scroll_by(past)),
        }
        let unit = self.unit_at(card, at, clicks);
        let selection = self.selection.as_mut().expect("there is a selection");
        selection.range = selection.anchor.start.min(unit.start)..selection.anchor.end.max(unit.end);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        match &drag {
            Drag::Cards { origins, .. } => self.keep_positions(origins, cx),
            Drag::Window { card, .. } | Drag::Corner { card, .. } if self.cards[*card].pin.is_some() => self.keep_window(*card, cx),
            Drag::Corner { card, .. } => {
                let card = &self.cards[*card];
                if let Some(hole) = &mut self.hole {
                    hole.update(&card.id, Update { size: Some((card.w.into(), card.max_h.into())), ..Default::default() });
                }
                self.save_soon(false, cx);
            }
            _ => {}
        }
        if let Drag::Page { card, surface, act } = drag {
            self.pdf_released(card, surface, act, event.position, window, cx);
            return cx.notify();
        }
        let is_click = self.selection.as_ref().is_some_and(|selection| selection.range.is_empty());
        if matches!(drag, Drag::Select) && is_click {
            let card = self.selection.take().expect("there is a selection").card;
            if let Some(link) = self.text_view(card).link_at(event.position) {
                cx.open_url(link);
            } else if let Some(mark) = self.passage_at(card, event.position) {
                let id = self.cards[mark].id.clone();
                match self.cards[mark].is_docked {
                    true if self.is_reaction(mark) => {}
                    true => self.open_note(mark, false, false, window, cx),
                    false if self.reader.is_shown => self.open_in_reader(&id, window, cx),
                    false => self.dive_to(mark, false, cx),
                }
            }
        } else if matches!(drag, Drag::Select) {
            self.open_popup(window, cx);
        }
        cx.notify();
    }

    fn scrolled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        self.active_at = Instant::now();
        self.glide = None;
        let delta = distance(event);
        if event.modifiers.control {
            self.scroll.end();
            if self.pdf_zoomed(event.position, (delta.1 * 0.01).exp(), cx) {
                return;
            }
            return self.zoom(event.position, (delta.1 * 0.01).exp(), cx);
        }
        self.card_menu = None;
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended | TouchPhase::Cancelled => Phase::Ended,
        };
        let under = self.hit(event.position).filter(|(_, part)| *part != Part::Origin).map(|(card, _)| card);
        let has_moved = match self.scroll.target(phase, Instant::now(), || under) {
            Target::Canvas => {
                self.camera.x += delta.0;
                self.camera.y += delta.1;
                delta != (0., 0.)
            }
            Target::Card(card) => {
                let has_moved = self.scroll_card(card, event.position, delta, cx);
                if has_moved {
                    self.engage(card, cx);
                }
                has_moved
            }
        };
        if has_moved {
            self.save_soon(true, cx);
            cx.notify();
        }
    }

    fn scroll_card(&mut self, card: usize, at: Point<Pixels>, delta: (f32, f32), cx: &mut Context<Self>) -> bool {
        if self.cards[card].is_pdf {
            return self.pdf_scrolled(card, self.pdf_surface(card), delta, cx);
        }
        let scale = self.camera_of(card).scale;
        // A swipe that is mostly sideways moves the code block or the table under the pointer.
        let wide = self.text_view(card).wide_at(at);
        let card = self.cards[card].live_mut();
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
        if !self.pdf_zoomed(event.position, 1. + event.delta, cx) {
            self.zoom(event.position, 1. + event.delta, cx);
        }
    }

    fn zoom(&mut self, at: Point<Pixels>, factor: f32, cx: &mut Context<Self>) {
        let at = at - self.area.origin;
        (self.glide, self.card_menu) = (None, None);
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
        } else if let Some(text) = self.selected_page_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selection) = &mut self.selection {
            selection.range = 0..self.cards[selection.card].document.text.len();
            cx.notify();
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removal.is_some() {
            self.drop_toast(true);
            self.undo_removal(window, cx);
        }
    }

    fn help(&mut self, cx: &mut Context<Self>) {
        self.show_toast(
            if self.reader.is_shown {
                "j / k — walk the highlights · ↵ open · ← / → move along the trail · f — read alone · esc — close · ⌘K search"
            } else {
                "space — open the current card · t tidy · ⌘K search and commands"
            },
            cx,
        );
    }

    fn cursor(&self, position: Point<Pixels>) -> CursorStyle {
        match (&self.drag, self.hit(position)) {
            (Drag::Pan { .. } | Drag::Cards { .. } | Drag::Window { .. }, _) => CursorStyle::ClosedHand,
            (Drag::Corner { .. }, _) | (Drag::None, Some((_, Part::Corner))) => CursorStyle::ResizeUpLeftDownRight,
            (Drag::Select, _) => CursorStyle::IBeam,
            (Drag::Page { card, surface, .. }, _) => self.pdf_cursor(*card, *surface, position),
            (Drag::None, Some((card, Part::Body))) if self.cards[card].is_pdf => self.pdf_cursor(card, self.pdf_surface(card), position),
            (Drag::None, Some((card, Part::Body))) => {
                self.text_cursor(card, position)
            }
            (Drag::None, Some((_, Part::Tail | Part::Fold | Part::Open | Part::Menu | Part::Locate | Part::Unpin | Part::Origin))) => CursorStyle::PointingHand,
            _ => CursorStyle::OpenHand,
        }
    }

    /// Links and passages with an answer can be clicked. Everything else can be selected.
    fn text_cursor(&self, card: usize, at: Point<Pixels>) -> CursorStyle {
        if self.text_view(card).link_at(at).is_some() || self.dot_at(card, at).is_some() || self.passage_at(card, at).is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam }
    }

    fn pane_cursor(&self, pane: usize, at: Point<Pixels>) -> CursorStyle {
        match self.index_of(&self.reader.panes[pane].id) {
            Some(card) if self.cards[card].is_pdf && self.pdf_pane(pane).contains(&at) => self.pdf_cursor(card, pdf::Surface::Reader, at),
            Some(card) if matches!(self.drag, Drag::None) && !self.is_pane_button(pane, at) => self.text_cursor(card, at),
            Some(_) if !matches!(self.drag, Drag::None) => CursorStyle::IBeam,
            _ => CursorStyle::PointingHand,
        }
    }

    fn pane_moved(&mut self, pane: usize, is_over: bool, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        if is_over && std::mem::replace(&mut self.reader.hovered, Some(pane)) != Some(pane) {
            cx.notify();
        }
        if !event.dragging() {
            self.drag = Drag::None;
            if is_over {
                self.point_at(self.index_of(&self.reader.panes[pane].id.clone()), event.position, cx);
                self.light_up(None, cx);
            }
        }
        let card = self.index_of(&self.reader.panes[pane].id);
        if let Drag::Page { card: pressed, surface, act } = self.drag
            && card == Some(pressed)
        {
            self.pdf_dragged(pressed, surface, act, event.position, cx);
        }
        let is_selected = self.selection.as_ref().is_some_and(|selection| self.cards[selection.card].id == self.reader.panes[pane].id);
        if matches!(self.drag, Drag::Select) && is_selected {
            self.select_to(event.position, cx);
            cx.notify();
        }
    }

    fn visible_layouts(&self) -> impl Iterator<Item = &TextLayout> {
        let visible = self.visible();
        self.order.iter().map(|i| &self.cards[*i]).filter(move |card| card.frame().intersects(&visible)).flat_map(|card| [&*card.title, &*card.layout].into_iter().chain(card.question.as_deref()))
    }
}

/// How far two fingers or a wheel have moved.
fn distance(event: &ScrollEvent) -> (f32, f32) {
    match event.delta {
        ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
        // One line of a wheel moves as far as in a browser.
        ScrollDelta::Lines(lines) => (lines.x * 40., lines.y * 40.),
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
        self.sync_theme(window, cx);
        self.area = Bounds { origin: Point::default(), size: window.viewport_size() };
        if self.reader.is_shown {
            let current = self.reader.index_of(&self.current).unwrap_or(0);
            self.reader.stage.resize(self.area.size.width.into(), current);
        }
        if self.step(window, cx) {
            window.request_animation_frame();
        }
        self.close_moved_note(window, cx);
        self.load_attached(cx);
        self.reader.field_height = self.reader.composer.as_ref().map_or(80., |(composer, _)| f32::from(composer.read(cx).height).max(72.));
        self.prepare_pdfs(window, cx);
        let reader = self.reader(window, cx);
        // The canvas is not drawn behind the reader.
        let shows_canvas = !self.reader.is_shown || self.reader.flight.is_some();
        let (fields, pinned_fields) = self.fields(window, cx);
        let popup = self.popup_field(window, cx);
        // The controls of a text stand right above its surface.
        let mut content = [vec![], vec![], vec![]];
        let surface = if self.reader.is_shown { 2 } else { usize::from(self.hovered.is_some_and(|card| self.cards[card].pin.is_some())) };
        content[surface] = self.content(cx);
        let [canvas_content, pinned_content, reader_content] = content;
        let pins = (shows_canvas && !self.pins.is_empty()).then(|| div().absolute().size_full().child(pins::Windows(cx.entity())));
        let page = f32::from(self.reader_area().size.height) * 0.85;
        // The keys belong to an element beside the fields, not around them, so that a letter typed in a field is only a letter.
        let keys = div()
            .key_context(if self.reader.is_shown { "Reader" } else { "Canvas" })
            .track_focus(&self.focus)
            .on_action(cx.listener(|canvas, _: &Tidy, _, cx| canvas.tidy(true, cx)))
            .on_action(cx.listener(|canvas, _: &Settings, window, cx| canvas.toggle_settings(window, cx)))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|canvas, _: &Undo, window, cx| canvas.undo(window, cx)))
            .on_action(cx.listener(|canvas, _: &Help, _, cx| canvas.help(cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|canvas, _: &Read, window, cx| {
                let id = canvas.current.clone();
                canvas.open_in_reader(&id, window, cx);
            }))
            .on_action(cx.listener(|canvas, _: &Back, window, cx| canvas.step_back(window, cx)))
            .on_action(cx.listener(|canvas, _: &Alone, window, cx| canvas.toggle_alone(canvas.reader.index_of(&canvas.current).unwrap_or(0), window, cx)))
            .on_action(cx.listener(|canvas, _: &NextMark, _, cx| canvas.step_mark(1, cx)))
            .on_action(cx.listener(|canvas, _: &LastMark, _, cx| canvas.step_mark(-1, cx)))
            .on_action(cx.listener(|canvas, _: &Left, window, cx| canvas.step_pane(-1, window, cx)))
            .on_action(cx.listener(|canvas, _: &Right, window, cx| canvas.step_pane(1, window, cx)))
            .on_action(cx.listener(|canvas, _: &OpenMark, window, cx| {
                let Some(mark) = canvas.reader.mark else { return };
                let id = canvas.cards[mark].id.clone();
                match canvas.cards[mark].is_docked {
                    true if canvas.is_reaction(mark) => canvas.point_at_reaction(Some(mark), cx),
                    true => canvas.open_note(mark, false, false, window, cx),
                    false => canvas.open_in_reader(&id, window, cx),
                }
            }))
            .on_action(cx.listener(|canvas, _: &Source, window, cx| {
                let id = canvas.current.clone();
                let has_source = canvas.index_of(&id).is_some_and(|card| canvas.cards[card].parent.is_some());
                if has_source { canvas.jump_to_source(&id, true, window, cx) } else { canvas.close_reader(window, cx) }
            }))
            .on_action(cx.listener(|canvas, _: &LineUp, _, cx| canvas.scroll_current(-40., cx)))
            .on_action(cx.listener(|canvas, _: &LineDown, _, cx| canvas.scroll_current(40., cx)))
            .on_action(cx.listener(move |canvas, _: &PageUp, _, cx| canvas.scroll_current(-page, cx)))
            .on_action(cx.listener(move |canvas, _: &PageDown, _, cx| canvas.scroll_current(page, cx)))
            .on_action(cx.listener(|canvas, _: &Top, _, cx| canvas.scroll_current(f32::MIN, cx)))
            .on_action(cx.listener(|canvas, _: &End, _, cx| canvas.scroll_current(f32::MAX, cx)));
        div()
            .size_full()
            .relative()
            .bg(cx.global::<Theme>().background)
            .on_action(cx.listener(|canvas, _: &palette::Toggle, window, cx| canvas.toggle_palette(window, cx)))
            .child(keys)
            .when(shows_canvas, |view| view.child(div().absolute().size_full().child(paint::Surface(cx.entity()))))
            .children(canvas_content)
            .children(fields)
            .children(pins)
            .children(pinned_content)
            .children(pinned_fields)
            .children(reader)
            .children(reader_content)
            .children(popup)
            .children(self.title_field(cx))
            .children(self.writing_field(window, cx))
            .children(self.card_menu_panel(cx))
            .children(self.reaction_panel(cx))
            .children(self.note_panel(cx))
            .child(self.taskbar(cx))
            .map(|view| self.library_events(view, cx))
            .children(self.library_overlay(window, cx))
            .children(self.open_menu(cx))
            .children(self.setup.sheet())
            .children(self.toasts(cx))
            .children(self.palette(cx))
            .children(self.agent_banner(cx))
    }
}

#[cfg(test)]
mod tests;
