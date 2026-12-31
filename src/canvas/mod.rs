//! The canvas view: what is on it, where it is on the screen, and what the mouse and the trackpad do to it.

pub mod agent;
mod access;
mod answers;
pub mod commands;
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
mod focus;
pub mod gesture;
pub mod keys;
mod leave;
pub mod letters;
mod menu;
mod merge;
mod note;
mod paint;
pub mod palette;
pub mod pace;
mod panes;
mod pdf;
pub mod pins;
pub(crate) mod place;
mod reaction;
mod reach;
mod reader;
mod remove;
mod rename;
mod review;
pub mod save;
mod tail;
mod setup;
mod share;
mod shared;
mod shortcuts;
mod taskbar;
mod tidy;
mod toast;
mod versions;
mod view;
mod wake;
mod writing;

use crate::{
    composer::Composer,
    book::{Canvas, SMALLEST, Update, loads::Loads},
    motion::Fade,
    settings::access::Access,
    store::{Saver, Store},
    text::markdown::{ParsedText, whole},
    theme::Theme,
};
use camera::{Camera, Rect};
use card::Card;
use gesture::{Phase, Scroll, Target};
use gpui::{
    App, AppContext, Bounds, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement,
    PinchEvent, Pixels, Point, Render, RenderImage, ScrollDelta, ScrollEvent, StatefulInteractiveElement, Styled, Task, TouchPhase, Window, div, prelude::FluentBuilder, px,
};
pub use keys::keys;
use palette::Lead;
use view::TextView;
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};


/// The zoom counts as changing for this long after the last change.
const ZOOM_REST: Duration = Duration::from_millis(120);
/// Frames keep coming for this long after the last input.
const IDLE: Duration = Duration::from_millis(200);
/// Changes are saved when nothing has changed for this long.
const SAVE_PAUSE: Duration = Duration::from_millis(400);
/// Below this zoom, the buttons on cards are too small to see, and cards have none.
const BUTTONS: f32 = 0.3;
/// How far down the buttons at the top of the window reach.
const TASKBAR: f32 = 40.;
/// A press that moves no farther than this, in points, is a click.
const STILL: f64 = 3.;
/// How long the canvas view takes to move to a card.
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
    /// The canvas view follows the pointer. A press that is released before it moves was a click.
    Pan { press: MouseDownEvent, camera: Camera, has_moved: bool },
    Minimap { map: Camera, press: Point<Pixels>, grab: Point<Pixels>, moved: bool },
    /// Cards keep their distance to the pointer in the canvas view. They stay where they are until the press is more than a click.
    Cards { grab: (f32, f32), origins: Vec<(usize, f32, f32)>, has_moved: bool },
    /// The corner of a card keeps its distance to the pointer.
    /// After a double-click it gives the usual size back, if the pointer has not moved.
    Corner { card: usize, grab: (f32, f32), has_moved: bool, resets: bool },
    /// A pinned window keeps its distance to the pointer in the window of the app.
    Window { card: usize, grab: (f32, f32) },
    Select,
    /// Something on the pages of a PDF.
    Page { card: usize, surface: pdf::Surface, act: pdf::Act },
    /// The pointer went down on an image, a diagram or a page.
    Figure(content::visual::Press),
}

/// The part of a card at a point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Head,
    Body,
    Stop,
    Retry,
    /// The button that collapses the card.
    Collapse,
    /// The button that opens the document in the reader.
    Open,
    /// The button of a pinned window that shows the place of its card in the canvas view.
    Locate,
    /// The pin that closes a pinned window.
    Unpin,
    /// The place of a pinned card in the canvas view.
    Origin,
    /// The button that opens the menu.
    Menu,
    /// The corner that changes the size.
    Corner,
    /// The edges of the other versions above the card.
    Versions,
}

impl Part {
    fn is_button(self) -> bool {
        matches!(self, Part::Stop | Part::Retry | Part::Collapse | Part::Open | Part::Menu | Part::Locate | Part::Unpin | Part::Versions)
    }
}

/// A card on its way from the dot of its note to its place in the canvas view.
struct Flight {
    card: usize,
    /// Where it started, in the window.
    from: Bounds<Pixels>,
    since: Instant,
}

pub struct CanvasView {
    library: library::Library,
    /// The open menu of the taskbar, with the keyboard.
    menu: Option<(library::Menu, FocusHandle)>,
    /// Whether a question or save panel is waiting for an answer.
    is_asking: bool,
    toasts: Vec<toast::Toast>,
    canvas: Option<Canvas>,
    original: Option<crate::store::Original>,
    window_title: String,
    setup: setup::Setup,
    store: Store,
    saver: Saver,
    /// Waits for a pause in the changes, then saves them.
    saving: Option<Task<()>>,
    /// Whether anything but the view has changed since the last save.
    is_canvas_changed: bool,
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
    /// The canvas view on the screen.
    area: Bounds<Pixels>,
    drag: Drag,
    scroll: Scroll<usize>,
    pub selection: Option<Selection>,
    /// The id of the card that was clicked last. The pointer drags and scrolls this one, and moves the canvas view over all others.
    selected_card: Option<String>,
    hovered: Option<usize>,
    /// The corner of this card is under the pointer.
    hovered_corner: Option<usize>,
    zoomed_at: Option<Instant>,
    active_at: Instant,
    dots: Option<(bool, Arc<RenderImage>)>,
    focus: FocusHandle,
    /// Shows everything once the size of the window is known.
    frames_all: bool,
    /// How many paintings of a card at another zoom are done since the last input.
    drawn_ahead: usize,
    /// Whether some cards still show bars although they are readable.
    waits_for_letters: bool,
    /// Answers that are arriving, by the id of their card.
    running: HashMap<String, answers::Running>,
    /// Texts that another thread is laying out, by the id of their card.
    layouts: HashMap<String, Task<()>>,
    content: content::Content,
    /// The pictures from the web that documents may show now.
    loads: Loads,
    _access: gpui::Subscription,
    pdfs: pdf::Pdfs,
    attached: attached::Attached,
    popup: Option<asking::Popup>,
    needs_popup_ahead: bool,
    card_menu: Option<menu::Menu>,
    again: versions::Again,
    note: Option<note::NotePanel>,
    writing: Option<writing::Writing>,
    reaction_tip: Option<reaction::ReactionTip>,
    /// The dot or the passage under the pointer.
    pointed: Option<dots::Pointed>,
    /// The longer passages around the one under the pointer. They light up with it.
    around: Vec<usize>,
    flight: Option<Flight>,
    renaming: Option<rename::Rename>,
    review: review::Review,
    /// Notes that became questions and have no answer yet, as they were.
    conversions: HashMap<String, crate::book::Document>,
    /// The branch that can be brought back.
    removal: Option<remove::Removal>,
    palette: Option<palette::Palette>,
    shortcuts: Option<shortcuts::Shortcuts>,
    /// The title of the banner about the agent that the person has closed.
    closed_banner: Option<&'static str>,
    reader: reader::Reader,
    tabs: panes::TabTitles,
    /// The document the person was in last, by its id.
    current: String,
    /// The canvas view moves from one place to another since then.
    glide: Option<(Camera, Camera, Instant)>,
    /// The card or passage that stands out since then.
    flash: Option<(usize, Instant)>,
    glows: HashMap<usize, Glow>,
    /// Cards slide or appear until then.
    moves_until: Option<Instant>,
    auto_collapse: auto_tidy::AutoCollapse,
    keyboard_lost: Option<gpui::Subscription>,
    /// The card that the keyboard has reached.
    keyed: Option<access::Keyed>,
    /// The last step of the canvas view under a card that is dragged to the edge of the window.
    edge_scrolled_at: Option<Instant>,
    /// Frames keep coming until then, even when nothing changes.
    awake_until: Option<Instant>,
}

impl CanvasView {
    pub fn new(store: Store, saver: Saver, cx: &mut Context<Self>) -> Self {
        let loads = cx.default_global::<Access>().images.clone();
        Self {
            loads,
            _access: cx.observe_global::<Access>(Self::follow_access),
            canvas: None,
            original: None,
            window_title: String::new(),
            library: Default::default(),
            menu: None,
            toasts: vec![],
            setup: Default::default(),
            store,
            saver,
            saving: None,
            is_canvas_changed: false,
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
            selected_card: None,
            hovered: None,
            hovered_corner: None,
            zoomed_at: None,
            active_at: Instant::now(),
            dots: None,
            focus: cx.focus_handle(),
            frames_all: false,
            drawn_ahead: 0,
            waits_for_letters: false,
            running: HashMap::new(),
            layouts: HashMap::new(),
            content: Default::default(),
            pdfs: Default::default(),
            attached: Default::default(),
            popup: None,
            needs_popup_ahead: false,
            card_menu: None,
            again: Default::default(),
            note: None,
            writing: None,
            reaction_tip: None,
            pointed: None,
            around: vec![],
            flight: None,
            renaming: None,
            review: Default::default(),
            conversions: HashMap::new(),
            removal: None,
            palette: None,
            shortcuts: None,
            is_asking: false,
            closed_banner: None,
            reader: reader::Reader::new(),
            tabs: Default::default(),
            current: String::new(),
            glide: None,
            flash: None,
            glows: HashMap::new(),
            moves_until: None,
            auto_collapse: Default::default(),
            keyboard_lost: None,
            keyed: None,
            edge_scrolled_at: None,
            awake_until: None,
        }
    }

    /// Saves the open canvas and ends everything that belongs to it.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.keep_all_text(window, cx) {
            return false;
        }
        self.drop_removal_toast();
        self.finish_removal(cx);
        self.stop_all_answers();
        self.give_up_unfinished(cx);
        self.save();
        self.closed_banner = None;
        self.again = Default::default();
        (self.popup, self.card_menu, self.renaming, self.note) = (None, None, None, None);
        (self.pointed, self.reaction_tip, self.flight) = (None, None, None);
        self.around.clear();
        self.conversions.clear();
        self.writing = None;
        (self.palette, self.keyed) = (None, None);
        self.keyboard_lost.get_or_insert_with(|| cx.on_focus_lost(window, Self::keep_keyboard));
        self.content.clear();
        self.attached.clear();
        self.layouts.clear();
        (self.selection, self.selected_card, self.hovered, self.drag) = (None, None, None, Drag::None);
        self.scroll.end();
        true
    }

    /// Replaces everything in the canvas view and returns to where the person was.
    pub fn show(&mut self, canvas: Canvas, cards: Vec<Card>, window: &mut Window, cx: &mut Context<Self>) {
        // Someone may be typing in the settings while a canvas arrives.
        let before = self.had_keyboard(window, cx).filter(|_| self.setup.is_open());
        if !self.leave(window, cx) {
            return;
        }
        crate::window::opened(&canvas.id, cx);
        self.library.end();
        self.close_entry(window, cx);
        self.give_back(before, window, cx);
        if !self.has_canvas(&canvas.id) {
            self.release_canvas(cx);
        }
        let (canvas, changed) = self.latest(canvas, cx);
        self.order = (0..cards.len()).filter(|i| !cards[*i].is_docked).collect();
        self.pins = self.order.iter().copied().filter(|i| cards[*i].pin.is_some()).collect();
        self.cards = cards;
        self.cards.iter_mut().for_each(|card| card.share_sizes(&self.content.pictures.sizes));
        for card in self.cards.iter_mut().filter(|card| card.parsed.is_rough || !card.parsed.figures.is_empty()) {
            card.opened_with = canvas.documents.get(&card.id).cloned();
        }
        self.link_cards();
        let view = &canvas.state.view_state["view"];
        let part = |name: &str| view[name].as_f64().map(|part| part as f32);
        let camera = (|| Some(Camera { x: part("x")?, y: part("y")?, scale: part("scale")? }))();
        self.has_moved_view = camera.is_some();
        self.frames_all = camera.is_none();
        self.camera = camera.unwrap_or(self.camera);
        let known = canvas.state.view_state["node_id"].as_str().filter(|id| canvas.document(id).is_some());
        self.current = known.unwrap_or(&canvas.root_id).to_string();
        let (state, opened) = (canvas.state.view_state.clone(), canvas.id.clone());
        self.original = self.store.original(&canvas.id);
        self.canvas = Some(canvas);
        self.follow_loads(cx);
        self.show_latest(changed, cx);
        if let Some(copy) = self.store.take_damaged() {
            self.show_toast_with("Your last changes could not be read. Showing the saved file.", "Show in Finder", move |_, _, cx| cx.reveal_path(&copy), cx);
        }
        self.look_for_recent(cx);
        self.restore_reader(&state, window, cx);
        // The canvas may have been left while its passages were looked for, or while its agent was between two questions.
        if self.has_agent(cx) || self.canvas.as_ref().is_some_and(|canvas| canvas.unsettled().next().is_some()) {
            self.go_on(cx);
        }
        self.warm(self.current.clone());
        let (store, id) = (self.store.clone(), opened);
        let settled = cx.background_executor().timer(library::SETTLED);
        cx.background_spawn(async move {
            settled.await;
            library::note_opened(&store, &id);
        })
        .detach();
        let timer = cx.background_executor().timer(Duration::from_secs(1));
        let composer = cx.new(|cx| Composer::new(7, window, cx));
        composer.update(cx, |composer, _| composer.passes_scroll = true);
        let events = cx.subscribe_in(&composer, window, |canvas_view, _, event, window, cx| canvas_view.reader_event(event, window, cx));
        self.reader.composer = Some((composer, events));
        self.show_unsent(window, cx);
        // The first sideways title takes 22 ms, because AppKit prepares its fonts. Later ones take 0.1 ms.
        // The thumbs are here because their font takes 7 ms, which made the frame that opens the first question late.
        let fonts = cx.background_spawn(async move {
            timer.await;
            crate::sideways::draw("A👍👎", 12., gpui::black(), 40., 80., 2.);
        });
        cx.spawn(async move |canvas_view, cx| {
            fonts.await;
            let _ = canvas_view.update(cx, |canvas_view, _| canvas_view.needs_popup_ahead = true);
        })
        .detach();
        cx.notify();
    }

    /// Saves after a pause in the changes.
    fn save_soon(&mut self, is_only_view: bool, cx: &mut Context<Self>) {
        self.has_moved_view |= is_only_view;
        // Moving the view does not hold back a change that is waiting to be saved.
        if is_only_view && self.is_canvas_changed && self.saving.is_some() {
            return;
        }
        self.is_canvas_changed |= !is_only_view;
        self.saving = Some(cx.spawn(async move |canvas_view, cx| {
            cx.background_executor().timer(SAVE_PAUSE).await;
            let _ = canvas_view.update(cx, |canvas_view, _| canvas_view.save());
        }));
    }

    /// Hands every change to the thread that writes files.
    fn save(&mut self) {
        if self.saving.take().is_none() {
            return;
        }
        self.write_changes();
    }

    fn write_changes(&mut self) {
        let state = self.view_state();
        let Some(canvas) = &mut self.canvas else { return };
        canvas.set_view_state(&state);
        self.saver.save(canvas.clone(), !std::mem::take(&mut self.is_canvas_changed));
    }

    /// Stops all answers and returns when everything is on disk.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_entry(cx);
        // Logout cannot wait for an open field. Save the rest of the canvas even if that field stays open.
        self.keep_all_text(window, cx);
        self.drop_toast(true);
        self.finish_removal(cx);
        self.stop_all_answers();
        self.give_up_unfinished(cx);
        self.save();
        self.canvas.iter().for_each(|canvas| library::note_opened(&self.store, &canvas.id));
        // An agent goes on with it, and it comes back with the next window.
        self.release_canvas(cx);
        self.saver.flush();
    }

    /// Whether a slow first canvas still has the window to itself.
    pub fn is_empty_for_opening(&self) -> bool {
        self.canvas.is_none() && !self.library.is_busy() && !self.library.has_entry() && !self.is_asking && self.writing.is_none() && !self.setup.is_open()
    }

    #[cfg(test)]
    pub(crate) fn shown_title(&self) -> Option<String> {
        self.canvas.as_ref().map(|canvas| canvas.title.clone())
    }

    pub fn has_canvas(&self, id: &str) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| canvas.id == id)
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

    /// The part of the canvas view that no buttons cover.
    fn clear_area(&self) -> Rect {
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        Rect { x: 0., y: TASKBAR, w, h: h - TASKBAR }
    }

    fn card_bounds(&self) -> Option<Rect> {
        self.order.iter().map(|i| self.cards[*i].frame()).reduce(|all, frame| all.union(&frame))
    }

    /// Where all cards can be seen.
    fn camera_for_all(&self) -> Option<Camera> {
        let content = self.card_bounds()?;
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

    /// Moves the canvas view. What the keyboard asks for is there at once, and only the pointer gets a movement to follow.
    fn fly_to(&mut self, to: Camera, is_instant: bool, cx: &mut Context<Self>) {
        self.glide = None;
        if is_instant || cx.reduce_motion() { self.camera = to } else { self.glide = Some((self.camera, to, Instant::now())) }
        self.save_soon(true, cx);
        cx.notify();
    }

    /// A point of the window in the canvas view.
    fn to_canvas_view(&self, position: Point<Pixels>) -> (f32, f32) {
        let position = position - self.area.origin;
        self.camera.to_canvas_view(position.x.into(), position.y.into())
    }

    fn visible(&self) -> Rect {
        let (x, y) = self.camera.to_canvas_view(0., 0.);
        Rect { x, y, w: f32::from(self.area.size.width) / self.camera.scale, h: f32::from(self.area.size.height) / self.camera.scale }
    }

    /// The front card at a point of the window, and the part of it that is there. Pinned cards are before all others.
    fn hit(&self, at: Point<Pixels>) -> Option<(usize, Part)> {
        let part = |card: &Card, camera: Camera| {
            let (x, y) = camera.to_canvas_view(at.x.into(), at.y.into());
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

    /// The card at a point of the window. The place that a pinned card has left is canvas view.
    fn card_at(&self, at: Point<Pixels>) -> Option<(usize, Part)> {
        self.hit(at).filter(|(_, part)| *part != Part::Origin)
    }

    /// Whether the pointer selects and scrolls the text of this card and does not move the canvas view. A pinned window is above the canvas view, so it needs no click.
    fn is_active(&self, card: usize) -> bool {
        self.cards[card].pin.is_some() || self.selected_card.as_ref() == Some(&self.cards[card].id)
    }

    /// Where a card is on the screen: a pinned one stays while the canvas view moves.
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

    /// The text of a card where the person sees it now: in the reader or in the canvas view.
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
        unit_at(&view.layout.parsed, index, clicks)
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

    /// Moves the canvas view until a card can be read.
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
        let strength = |at: Instant| if self.reader.stage.reduces_motion { left(at).signum().max(0.) } else { 1. - crate::motion::ease_out(1. - left(at).clamp(0., 1.)) };
        self.flash.filter(|(flashing, _)| *flashing == card).map_or(0., |(_, at)| strength(at))
    }

    /// Lights the edge of the card under the pointer and the passage it is about, or those of the passage under the pointer.
    fn light_up(&mut self, card: Option<usize>, cx: &Context<Self>) {
        let lit: Vec<usize> = card.into_iter().chain(self.pointed.map(|pointed| pointed.child)).chain(self.around.iter().copied()).collect();
        for &card in &lit {
            self.glows.entry(card).or_insert_with(|| Glow { edge: Fade::new(false, Duration::from_millis(220)), mark: Fade::new(false, Duration::from_millis(120)) });
        }
        for (card, glow) in &mut self.glows {
            let is_lit = lit.contains(card);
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
        self.pause_auto_collapse(window);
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
        (self.popup, self.glide, self.keyed) = (None, None, None);
        self.active_at = Instant::now();
        if self.hit(event.position).is_none() {
            self.selection = None;
            self.clear_page_selection();
            if event.click_count == 2 {
                return self.start_note(event.position, window, cx);
            }
        }
        match self.card_at(event.position) {
            Some((card, part)) if self.is_active(card) || part.is_button() || matches!(part, Part::Head | Part::Corner) => self.press_card(card, part, event, window, cx),
            _ => self.drag = Drag::Pan { press: event.clone(), camera: self.camera, has_moved: false },
        }
        cx.notify();
    }

    /// Makes a card the selected one and takes the press on it.
    fn press_card(&mut self, card: usize, part: Part, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.camera_of(card).to_canvas_view(event.position.x.into(), event.position.y.into());
        self.selected_card = Some(self.cards[card].id.clone());
        if !self.is_keyed(card) {
            self.keyed = None;
        }
        self.raise(card);
        self.engage(card, cx);
        match part {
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
                self.drag = Drag::Cards { grab: (x, y), origins, has_moved: false };
            }
            Part::Corner => {
                let card_shown = self.cards[card].live();
                self.drag = Drag::Corner { card, grab: (x - card_shown.w, y - card_shown.height()), has_moved: false, resets: event.click_count == 2 };
            }
            Part::Body if self.press_margin(card, event, window, cx) || self.press_figure(card, event, window, cx) => {}
            Part::Body if event.click_count == 2 && self.cards[card].is_note && self.passage_at(card, event.position).is_none() && self.text_view(card).link_at(event.position).is_none() => {
                let place = self.place_in_source(card, event.position);
                self.write_on_card(card, window, cx);
                self.put_caret(card, place, cx);
            }
            Part::Body if event.click_count == 2 && self.cards[card].live().is_on_question(x, y) && self.edit_question_at(card, (x, y), window, cx) => {}
            Part::Body if event.click_count == 2 && self.edit_answer_at(card, event.position, window, cx) => {}
            Part::Body if self.cards[card].is_pdf => self.pdf_pressed(card, event, window, cx),
            Part::Body => {
                self.start_selection(card, event);
                self.drag = Drag::Select;
            }
            button => self.press_button(card, button, false, window, cx),
        }
    }

    /// Gives a card another size, whatever is in it, and its text another width.
    fn resize(&mut self, card: usize, (w, h): (f32, f32), window: &Window) {
        let system = window.text_system().clone();
        if let Some(document) = self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id)) {
            self.cards[card].live_mut().resize(document, (w.max(SMALLEST.0), h.max(SMALLEST.1)), &system);
        }
    }

    /// Gives a card its usual size back, where its text decides the height. A window gets the size of its card.
    fn reset_size(&mut self, index: usize, window: &Window, cx: &mut Context<Self>) {
        let card = &self.cards[index];
        if card.pin.is_some() {
            self.resize(index, (card.w, card.open_height()), window);
            return self.keep_window(index, cx);
        }
        // A note or a question that was written in the empty canvas view is narrower than the others.
        let is_free = card.parent.is_none() && !card.is_root && (card.is_note || card.question.is_some());
        self.resize(index, if card.is_root { card::ROOT_SIZE } else if is_free { writing::FREE } else { card::CHILD_SIZE }, window);
        let card = &mut self.cards[index];
        card.is_fixed = false;
        if is_free && card.is_note {
            card.max_h = writing::note_height(card);
        }
        card.scroll_by(0.);
        if let Some(canvas) = &mut self.canvas {
            canvas.fit_to_text(&card.id, (card.w.into(), card.max_h.into()));
        }
        self.save_soon(false, cx);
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

    /// `is_covered` says that a window, such as the settings, is between the pointer and the cards.
    fn mouse_moved(&mut self, event: &MouseMoveEvent, is_covered: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.stay_awake(window, cx);
        if !event.dragging() {
            // The button may have been released outside the window. What was dragged stays there.
            let drag = std::mem::replace(&mut self.drag, Drag::None);
            self.keep_dragged(&drag, window, cx);
        }
        if matches!(self.drag, Drag::None) {
            let corner = self.hit(event.position).filter(|(_, part)| !is_covered && *part == Part::Corner).map(|(card, _)| card);
            if std::mem::replace(&mut self.hovered_corner, corner) != corner {
                cx.notify();
            }
            let hovered = self.card_at(event.position).map(|(card, _)| card).filter(|_| !is_covered);
            let before = std::mem::replace(&mut self.hovered, hovered);
            let pointed = hovered.filter(|card| !self.cards[*card].is_collapsed);
            self.point_at(pointed, event.position, cx);
            self.point_at_block(pointed, event.position, cx);
            self.light_up(hovered, cx);
            if before != hovered {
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
            Drag::Minimap { .. } => self.pan_from_minimap(at, false, cx),
            Drag::Pan { press, camera, has_moved } => {
                let moved = at - press.position;
                if !has_moved && moved.magnitude() <= STILL {
                    return;
                }
                self.camera = Camera { x: camera.x + f32::from(moved.x), y: camera.y + f32::from(moved.y), ..*camera };
                self.drag = Drag::Pan { press: press.clone(), camera: *camera, has_moved: true };
                self.save_soon(true, cx);
            }
            Drag::Cards { grab, origins, has_moved } => {
                let (x, y) = self.to_canvas_view(at);
                let (dx, dy) = (x - grab.0, y - grab.1);
                if !has_moved && f64::from(dx.hypot(dy) * self.camera.scale) <= STILL {
                    return;
                }
                for (card, from_x, from_y) in origins {
                    (self.cards[*card].x, self.cards[*card].y) = (from_x + dx, from_y + dy);
                }
                if let Drag::Cards { has_moved, .. } = &mut self.drag {
                    *has_moved = true;
                }
            }
            Drag::Corner { card, grab, has_moved, .. } => {
                let (card, camera, shown) = (*card, self.camera_of(*card), self.cards[*card].live());
                let (x, y) = camera.to_canvas_view(at.x.into(), at.y.into());
                let (w, h) = (x - grab.0, y - grab.1);
                if !has_moved && f64::from((w - shown.w).hypot(h - shown.height()) * camera.scale) <= STILL {
                    return;
                }
                if let Drag::Corner { has_moved, .. } = &mut self.drag {
                    *has_moved = true;
                }
                self.resize(card, (w, h), window);
            }
            Drag::Window { card, grab } => self.move_window(*card, f32::from(at.x) - grab.0, f32::from(at.y) - grab.1),
            Drag::Select => self.select_to(at, cx),
            Drag::Page { card, surface, act } => self.pdf_dragged(*card, *surface, *act, at, cx),
            Drag::Figure(_) => self.drag_figure(at, window, cx),
        }
        self.active_at = Instant::now();
        cx.notify();
    }

    /// Writes where cards were dragged into the canvas.
    fn keep_positions(&mut self, origins: &[(usize, f32, f32)], cx: &mut Context<Self>) {
        let Some(canvas) = &mut self.canvas else { return };
        let mut has_moved = false;
        for (card, from_x, from_y) in origins {
            let card = &self.cards[*card];
            if (card.x, card.y) != (*from_x, *from_y) {
                canvas.update(&card.id, Update { position: Some((card.x.into(), card.y.into())), ..Default::default() });
                fold::translate(canvas, &card.id, ((card.x - from_x).into(), (card.y - from_y).into()));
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
        selection.range = whole(&self.cards[card].parsed, selection.anchor.start.min(unit.start)..selection.anchor.end.max(unit.end));
    }

    /// Writes where cards were dragged, or how large they are now, into the canvas.
    fn keep_dragged(&mut self, drag: &Drag, window: &Window, cx: &mut Context<Self>) {
        match drag {
            Drag::Cards { origins, .. } => self.keep_positions(origins, cx),
            Drag::Corner { card, has_moved: false, resets: true, .. } => self.reset_size(*card, window, cx),
            Drag::Window { card, .. } | Drag::Corner { card, .. } if self.cards[*card].pin.is_some() => self.keep_window(*card, cx),
            Drag::Corner { card, has_moved: true, .. } => {
                let card = &self.cards[*card];
                if let Some(canvas) = &mut self.canvas {
                    canvas.resize(&card.id, (card.w.into(), card.max_h.into()));
                }
                self.save_soon(false, cx);
            }
            _ => {}
        }
    }

    fn pan_from_minimap(&mut self, at: Point<Pixels>, released: bool, cx: &mut Context<Self>) {
        let Drag::Minimap { map, press, grab, moved } = &mut self.drag else { return };
        *moved |= (at - *press).magnitude() > STILL;
        if !*moved && !released {
            return;
        }
        let center = if *moved { at - *grab } else { *press };
        let (x, y) = map.to_canvas_view(center.x.into(), center.y.into());
        self.camera.x = f32::from(self.area.size.width) / 2. - x * self.camera.scale;
        self.camera.y = f32::from(self.area.size.height) / 2. - y * self.camera.scale;
        self.save_soon(true, cx);
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.drag, Drag::Minimap { .. }) {
            self.pan_from_minimap(event.position, true, cx);
            self.drag = Drag::None;
            return cx.notify();
        }
        let mut drag = std::mem::replace(&mut self.drag, Drag::None);
        if let Drag::Pan { press, has_moved: false, .. } = &drag {
            let press = press.clone();
            match self.card_at(press.position) {
                // The card was not selected yet, so the click on it begins only now.
                Some((card, part)) => {
                    self.press_card(card, part, &press, window, cx);
                    drag = std::mem::replace(&mut self.drag, Drag::None);
                }
                None => self.selected_card = None,
            }
        }
        if let Drag::Figure(press) = drag {
            self.release_figure(press, event.position, window, cx);
            return cx.notify();
        }
        self.keep_dragged(&drag, window, cx);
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
        let factor = match event.delta {
            ScrollDelta::Pixels(delta) => (f32::from(delta.y) * 0.01).exp(),
            ScrollDelta::Lines(lines) => (lines.y * WHEEL_ZOOM).exp(),
        };
        if event.modifiers.control {
            self.scroll.end();
            if self.pdf_zoomed(event.position, factor, cx) {
                return;
            }
            return self.zoom(event.position, factor, cx);
        }
        self.card_menu = None;
        let phase = match event.touch_phase {
            TouchPhase::Started => Phase::Started,
            TouchPhase::Moved => Phase::Moved,
            TouchPhase::Ended | TouchPhase::Cancelled => Phase::Ended,
        };
        let under = self.card_at(event.position).map(|(card, _)| card).filter(|card| self.is_active(*card) && self.has_more(*card, event.position));
        let has_moved = match self.scroll.target(phase, Instant::now(), || under) {
            Target::CanvasView if matches!(event.delta, ScrollDelta::Lines(_)) => return self.zoom(event.position, factor, cx),
            Target::CanvasView => {
                self.camera.x += delta.0 * TRACKPAD_PAN_SPEED;
                self.camera.y += delta.1 * TRACKPAD_PAN_SPEED;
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

    /// Whether a card has more than it shows, down or to the side of the block at a point.
    fn has_more(&self, card: usize, at: Point<Pixels>) -> bool {
        let shown = self.cards[card].live();
        !shown.is_collapsed && (shown.is_pdf || shown.overflow() > 0. || self.text_view(card).wide_at(at).is_some())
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

    fn copy(&mut self, _: &gpui_base::input::Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((words, _)) = self.picked_words(cx.global::<Theme>()) {
            cx.write_to_clipboard(ClipboardItem::new_string(words));
        } else if let Some(selection) = self.selection.as_ref().filter(|selection| !selection.range.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(selected_text(&self.cards[selection.card].parsed, &selection.range)));
        } else if let Some(text) = self.selected_page_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn select_all(&mut self, _: &gpui_base::input::SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(selection) = &mut self.selection {
            selection.range = 0..self.cards[selection.card].parsed.text.len();
            cx.notify();
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.removal.is_some() {
            self.drop_toast(true);
            self.undo_removal(window, cx);
        }
    }

    fn cursor(&self, position: Point<Pixels>) -> CursorStyle {
        match (&self.drag, self.hit(position)) {
            (Drag::Pan { .. } | Drag::Minimap { .. } | Drag::Cards { .. } | Drag::Window { .. }, _) => CursorStyle::ClosedHand,
            (Drag::Corner { .. }, _) => CursorStyle::ResizeUpLeftDownRight,
            (Drag::None, Some((_, Part::Corner))) => CursorStyle::ResizeUpLeftDownRight,
            (Drag::Select, _) => CursorStyle::IBeam,
            (Drag::Page { card, surface, .. }, _) => self.pdf_cursor(*card, *surface, position),
            (Drag::None, Some((card, Part::Body))) => {
                let cursor = if self.cards[card].is_pdf { self.pdf_cursor(card, self.pdf_surface(card), position) } else { self.text_cursor(card, position) };
                // Only what can be clicked shows itself on a card that is not selected. The rest of it moves the canvas view.
                if self.is_active(card) || cursor == CursorStyle::PointingHand { cursor } else { CursorStyle::OpenHand }
            }
            (Drag::None, Some((_, part))) if part.is_button() => CursorStyle::PointingHand,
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
        if is_over && self.reader.hovered.replace(pane) != Some(pane) {
            cx.notify();
        }
        if !event.dragging() {
            self.drag = Drag::None;
            if is_over {
                let card = self.index_of(&self.reader.panes[pane].id.clone());
                self.point_at(card, event.position, cx);
                self.point_at_block(card, event.position, cx);
                self.light_up(None, cx);
                let is_on = |(strip, _): (Bounds<Pixels>, _)| strip.contains(&event.position);
                let strip = reader::strip_place(&self.reader.panes[pane], &self.pane_view(pane)).is_some_and(is_on).then_some(pane);
                if std::mem::replace(&mut self.reader.hovered_strip, strip) != strip {
                    cx.notify();
                }
            }
        }
        let card = self.index_of(&self.reader.panes[pane].id);
        if let Drag::Page { card: pressed, surface, act } = self.drag
            && card == Some(pressed)
        {
            self.pdf_dragged(pressed, surface, act, event.position, cx);
        }
        self.drag_figure(event.position, window, cx);
        let is_selected = self.selection.as_ref().is_some_and(|selection| self.cards[selection.card].id == self.reader.panes[pane].id);
        if matches!(self.drag, Drag::Select) && is_selected {
            self.select_to(event.position, cx);
            cx.notify();
        }
    }
}

/// How much farther than two fingers the canvas view moves. The content of a card moves as far as the fingers.
const TRACKPAD_PAN_SPEED: f32 = 2.;
/// How much one line of a wheel zooms, as a power of e: about a tenth.
const WHEEL_ZOOM: f32 = 0.1;

/// How far two fingers or a wheel have moved.
fn distance(event: &ScrollEvent) -> (f32, f32) {
    match event.delta {
        ScrollDelta::Pixels(delta) => (f32::from(delta.x), f32::from(delta.y)),
        // One line of a wheel moves as far as in a browser.
        ScrollDelta::Lines(lines) => (lines.x * 40., lines.y * 40.),
    }
}

/// The letter, word or paragraph around a place in the text.
fn unit_at(parsed: &ParsedText, index: usize, clicks: usize) -> Range<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    if clicks < 2 {
        return index..index;
    }
    let block = parsed.blocks.iter().map(|block| &block.range).rfind(|range| range.start <= index && index <= range.end).cloned().unwrap_or(index..index);
    if clicks > 2 {
        return block;
    }
    if let Some(figure) = parsed.figures.iter().find(|figure| figure.range.contains(&index)) {
        return figure.range.clone();
    }
    let words = parsed.text[block.clone()].split_word_bound_indices();
    words.map(|(at, word)| block.start + at..block.start + at + word.len()).find(|word| word.contains(&index)).unwrap_or(index..index)
}

/// Text as other apps should get it, with line breaks between blocks.
pub fn selected_text(parsed: &ParsedText, range: &Range<usize>) -> String {
    let parts = parsed.blocks.iter().filter_map(|block| {
        let part = block.range.start.max(range.start)..block.range.end.min(range.end);
        (part.start < part.end).then(|| parsed.words(&part))
    });
    parts.collect::<Vec<_>>().join("\n\n")
}

impl Focusable for CanvasView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CanvasView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.canvas.as_ref().map_or("Commonplace", |canvas| {
            if canvas.title.trim().is_empty() { "Untitled" } else { &canvas.title }
        });
        if self.window_title != title {
            window.set_window_title(title);
            title.clone_into(&mut self.window_title);
        }
        self.pace(window, cx);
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
        self.make_room_for_question(cx);
        self.keep_gaps(cx);
        self.load_attached(cx);
        self.prepare_review();
        self.reader.field_height = self.reader.composer.as_ref().map_or(80., |(composer, _)| f32::from(composer.read(cx).height).max(72.));
        self.prepare_pdfs(window, cx);
        self.prepare_pictures(window, cx);
        self.focus_first_option(window, cx);
        let reader = self.reader(window, cx);
        // The canvas view is not drawn behind the reader.
        let shows_canvas_view = !self.reader.is_shown || self.reader.flight.is_some();
        let (stops, pinned_stops) = self.stops(window, cx);
        let popup = self.popup_field(window, cx);
        let popup_ahead = self.popup_ahead(window, cx);
        let lightbox = self.lightbox(window, cx);
        // A question about words in the lightbox stands over it.
        let (popup, popup_above) = if lightbox.is_some() { (None, popup) } else { (popup, None) };
        // The controls of a text stand right above its surface.
        let mut content = [vec![], vec![], vec![]];
        let surface = if self.reader.is_shown { 2 } else { usize::from(self.hovered.is_some_and(|card| self.cards[card].pin.is_some())) };
        content[surface] = self.content(cx);
        let [canvas_view_content, pinned_content, reader_content] = content;
        let pins = (shows_canvas_view && !self.pins.is_empty()).then(|| div().absolute().size_full().child(pins::Windows(cx.entity())));
        // The keys belong to an element beside the fields, not around them, so that a letter typed in a field is only a letter.
        // Every document in the reader has a place of its own, so that VoiceOver says which one the keys work on.
        let read = self.canvas.as_ref().filter(|_| self.reader.is_shown).and_then(|canvas| canvas.document(&self.current));
        let (id, place) = read.map_or(("keys".to_string(), "Canvas".to_string()), |document| (format!("keys-{}", document.id), document.title.clone()));
        let keys = div().id(gpui::SharedString::from(id)).role(gpui::Role::Group).aria_label(place).track_focus(&self.focus);
        let keys = self.with_keys(keys, "", cx);
        div()
            .size_full()
            .relative()
            .bg(cx.global::<Theme>().background)
            .on_action(cx.listener(|canvas_view, _: &keys::NextStop, window, cx| canvas_view.step_stop(false, window, cx)))
            .on_action(cx.listener(|canvas_view, _: &keys::LastStop, window, cx| canvas_view.step_stop(true, window, cx)))
            .on_action(cx.listener(|canvas_view, _: &palette::Find, window, cx| canvas_view.toggle_palette(Lead::Documents, window, cx)))
            .on_action(cx.listener(|canvas_view, _: &palette::Commands, window, cx| canvas_view.toggle_palette(Lead::Commands, window, cx)))
            .child(keys)
            .when(shows_canvas_view, |view| view.child(div().absolute().size_full().child(paint::Surface(cx.entity()))))
            .children(canvas_view_content)
            .children(stops)
            .children(pins)
            .children(pinned_content)
            .children(pinned_stops)
            .when(shows_canvas_view, |view| view.child(paint::pointer(cx.entity())))
            .when(self.setup.shows_minimap && !self.reader.is_shown && !self.order.is_empty(), |view| view.child(paint::minimap(cx.entity(), cx.global::<Theme>())))
            .children(reader)
            .children(reader_content)
            .children(popup)
            .children(popup_ahead)
            .children(self.title_field(cx))
            .children(self.writing_field(window, cx))
            .children(self.card_menu_panel(cx))
            .children(self.versions_panel(cx))
            .children(self.reaction_panel(cx))
            .children(self.note_panel(cx))
            .child(self.taskbar(cx))
            .map(|view| self.library_events(view, cx))
            .map(|view| self.commands(view, cx))
            .children(self.review_panel(cx))
            .children(self.library_overlay(window, cx))
            .children(self.open_menu(cx))
            .children(self.setup.sheet())
            .children(self.toasts(cx))
            .children(self.agent_banner(cx))
            .children(lightbox)
            .children(popup_above)
            .children(self.palette(cx))
            .children(self.shortcuts(cx))
    }
}

#[cfg(test)]
mod tests;
