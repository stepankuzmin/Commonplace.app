//! An editable text field: one line or many, at any zoom.

use crate::{
    actions::{Copy, Cut, Delete, Paste, Redo, SelectAll, Undo},
    markdown::{Look, Rich, Tint},
    text::{PaintStyle, TextLayout},
};
use gpui::{
    App, Bounds, ClipboardItem, ContentMask, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity, EntityInputHandler,
    EventEmitter, FocusHandle, Focusable, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, IntoElement, KeyDownEvent, LayoutId,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render, Role, ScrollEvent, SharedString, Style, UTF16Selection,
    Window, bounds, div, fill, point, prelude::*, px, relative, size,
};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

pub enum EditorEvent {
    Changed,
    /// Return in a field that sends its text.
    Submit,
    Cancel,
    Blurred,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Insert,
    Delete,
    Other,
}

struct Edit {
    at: usize,
    old: String,
    new: String,
    before: Range<usize>,
    kind: Kind,
}

pub struct Editor {
    pub focus: FocusHandle,
    text: String,
    selection: Range<usize>,
    /// Whether the caret is at the start of the selection.
    reversed: bool,
    /// Text that an input method has not finished yet.
    marked: Option<Range<usize>>,
    undo: Vec<Edit>,
    redo: Vec<Edit>,

    pub look: Look,
    pub label: SharedString,
    pub placeholder: SharedString,
    pub single_line: bool,
    /// Return sends the text, and Shift+Return starts a new line.
    pub submits: bool,
    pub secure: bool,
    /// The canvas decides what a scroll over a card moves, so the text of a card does not scroll by itself.
    pub scrolls: bool,
    /// Once there is no typing left to undo, Undo goes on to the canvas.
    pub shares_undo: bool,
    pub inset: Point<f32>,
    pub zoom: f32,
    pub raster_zoom: f32,

    layout: Option<(Arc<TextLayout>, f32)>,
    pub scroll: Point<f32>,
    view: Bounds<Pixels>,
    reveals_caret: bool,
    /// The character, word or paragraph where the current drag started, and the number of clicks.
    drag: Option<(Range<usize>, usize)>,
    goal: Option<f32>,
    active_at: Instant,
}

impl EventEmitter<EditorEvent> for Editor {}
impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

pub fn word_at(text: &str, index: usize) -> Range<usize> {
    text.split_word_bound_indices()
        .map(|(i, word)| i..i + word.len())
        .find(|range| range.contains(&index))
        .unwrap_or(text.len()..text.len())
}

pub fn paragraph_at(text: &str, index: usize) -> Range<usize> {
    let start = text[..index].rfind('\n').map_or(0, |i| i + 1);
    start..text[index..].find('\n').map_or(text.len(), |i| index + i)
}

/// What a click selects: a place, a word or a paragraph.
pub fn unit_at(text: &str, index: usize, clicks: usize) -> Range<usize> {
    match clicks {
        0 | 1 => index..index,
        2 => word_at(text, index),
        _ => paragraph_at(text, index),
    }
}

fn previous(text: &str, index: usize) -> usize {
    text[..index].grapheme_indices(true).next_back().map_or(0, |(i, _)| i)
}
fn next(text: &str, index: usize) -> usize {
    text[index..].graphemes(true).next().map_or(index, |g| index + g.len())
}
fn is_word(word: &str) -> bool {
    word.chars().any(char::is_alphanumeric)
}
fn previous_word(text: &str, index: usize) -> usize {
    text[..index].split_word_bound_indices().rev().find(|(_, w)| is_word(w)).map_or(0, |(i, _)| i)
}
fn next_word(text: &str, index: usize) -> usize {
    text[index..].split_word_bound_indices().find(|(_, w)| is_word(w)).map_or(text.len(), |(i, w)| index + i + w.len())
}

fn to_utf16(text: &str, index: usize) -> usize {
    text[..index].encode_utf16().count()
}
fn from_utf16(text: &str, index: usize) -> usize {
    let mut units = 0;
    for (i, c) in text.char_indices() {
        if units >= index {
            return i;
        }
        units += c.len_utf16();
    }
    text.len()
}
fn range_from_utf16(text: &str, range: &Range<usize>) -> Range<usize> {
    let start = from_utf16(text, range.start);
    start..from_utf16(text, range.end).max(start)
}

impl Editor {
    pub fn new(look: Look, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        cx.on_blur(&focus, window, |this, _, cx| {
            this.marked = None;
            this.drag = None;
            cx.emit(EditorEvent::Blurred);
            cx.notify();
        })
        .detach();
        cx.on_focus(&focus, window, |this, window, cx| {
            this.active_at = Instant::now();
            this.blink(window, cx);
        })
        .detach();
        Self {
            focus,
            text: String::new(),
            selection: 0..0,
            reversed: false,
            marked: None,
            undo: vec![],
            redo: vec![],
            look,
            label: "".into(),
            placeholder: "".into(),
            single_line: false,
            submits: false,
            secure: false,
            scrolls: true,
            shares_undo: false,
            inset: point(0., 0.),
            zoom: 1.,
            raster_zoom: 1.,
            layout: None,
            scroll: point(0., 0.),
            view: Bounds::default(),
            reveals_caret: false,
            drag: None,
            goal: None,
            active_at: Instant::now(),
        }
    }

    pub fn field(look: Look, placeholder: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let placeholder: SharedString = placeholder.to_string().into();
        Self { single_line: true, submits: true, label: placeholder.clone(), placeholder, ..Self::new(look, window, cx) }
    }

    fn blink(&self, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(530)).await;
                let is_focused = this.update_in(cx, |this, window, cx| {
                    cx.notify();
                    this.focus.is_focused(window)
                });
                if !is_focused.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces everything and forgets the undo steps. Nothing is reported as a change.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.text = text.into();
        self.selection = self.text.len()..self.text.len();
        (self.reversed, self.marked, self.layout) = (false, None, None);
        self.undo.clear();
        self.redo.clear();
        self.scroll = point(0., 0.);
        cx.notify();
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selection = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn head(&self) -> usize {
        if self.reversed { self.selection.start } else { self.selection.end }
    }

    fn select(&mut self, head: usize, extend: bool, cx: &mut Context<Self>) {
        let tail = if !extend {
            head
        } else if self.reversed {
            self.selection.end
        } else {
            self.selection.start
        };
        self.selection = tail.min(head)..tail.max(head);
        self.reversed = head < tail;
        self.moved(cx);
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        self.reveals_caret = true;
        self.active_at = Instant::now();
        cx.notify();
    }

    fn splice(&mut self, range: Range<usize>, new: &str) -> String {
        let old = self.text[range.clone()].to_string();
        self.text.replace_range(range, new);
        self.layout = None;
        old
    }

    fn replace(&mut self, range: Range<usize>, new: &str, kind: Kind, cx: &mut Context<Self>) {
        let single;
        let new = if self.single_line && new.contains(['\n', '\r']) {
            single = new.replace("\r\n", " ").replace(['\n', '\r'], " ");
            &single
        } else {
            new
        };
        let before = self.selection.clone();
        let old = self.splice(range.clone(), new);
        let end = range.start + new.len();
        self.selection = end..end;
        self.reversed = false;
        self.redo.clear();
        let joined = match self.undo.last_mut() {
            Some(last) if kind == Kind::Insert && last.kind == kind && old.is_empty() && last.at + last.new.len() == range.start => {
                last.new.push_str(new);
                true
            }
            Some(last) if kind == Kind::Delete && last.kind == kind && range.end == last.at => {
                last.at = range.start;
                last.old.insert_str(0, &old);
                true
            }
            _ => false,
        };
        if !joined && (!old.is_empty() || !new.is_empty()) {
            self.undo.push(Edit { at: range.start, old, new: new.into(), before, kind });
        }
        if new.contains('\n')
            && let Some(last) = self.undo.last_mut()
        {
            last.kind = Kind::Other; // The next line is its own step.
        }
        self.goal = None;
        self.moved(cx);
        cx.emit(EditorEvent::Changed);
    }

    /// Returns whether there was anything to undo or redo.
    fn step(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        self.marked = None;
        let Some(edit) = (if forward { self.redo.pop() } else { self.undo.pop() }) else { return false };
        let (from, to) = if forward { (&edit.old, &edit.new) } else { (&edit.new, &edit.old) };
        self.splice(edit.at..edit.at + from.len(), to);
        self.selection = if forward { edit.at + to.len()..edit.at + to.len() } else { edit.before.clone() };
        self.reversed = false;
        if forward { self.undo.push(Edit { kind: Kind::Other, ..edit }) } else { self.redo.push(edit) }
        self.moved(cx);
        cx.emit(EditorEvent::Changed);
        true
    }

    /// From here on, earlier typing is one step of the canvas.
    pub fn forget_undo(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }

    // MARK: Layout

    fn shown(&self) -> String {
        if self.secure { "•".repeat(self.text.chars().count()) } else { self.text.clone() }
    }
    fn to_shown(&self, index: usize) -> usize {
        if self.secure { self.text[..index].chars().count() * '•'.len_utf8() } else { index }
    }
    fn from_shown(&self, index: usize) -> usize {
        if !self.secure {
            return index;
        }
        self.text.char_indices().nth(index / '•'.len_utf8()).map_or(self.text.len(), |(i, _)| i)
    }

    fn lay_out(&mut self, width: f32, window: &Window) -> Arc<TextLayout> {
        let width = if self.single_line { f32::MAX / 4. } else { (width - 2. * self.inset.x).max(20.) };
        if let Some((layout, old)) = &self.layout
            && *old == width
        {
            return layout.clone();
        }
        let rich = Rich::plain(&self.shown(), self.look.clone(), 3.);
        let layout = Arc::new(TextLayout::new(Arc::new(rich), width, 1., window.text_system()));
        self.layout = Some((layout.clone(), width));
        layout
    }

    /// The height of the text at 100% zoom, with the space around it.
    pub fn height(&mut self, width: f32, window: &Window) -> f32 {
        self.lay_out(width, window).height + 2. * self.inset.y
    }

    pub fn is_focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    fn visible_height(&self) -> f32 {
        f32::from(self.view.size.height) / self.zoom
    }

    /// How far the text can scroll.
    pub fn overflow(&self) -> f32 {
        let height = self.layout.as_ref().map_or(0., |(layout, _)| layout.height + 2. * self.inset.y);
        (height - self.visible_height()).max(0.)
    }

    pub fn scroll_by(&mut self, distance: f32, cx: &mut Context<Self>) {
        self.scroll.y = (self.scroll.y + distance).clamp(0., self.overflow());
        cx.notify();
    }

    fn reveal_caret(&mut self, layout: &TextLayout) {
        let (x, y, height) = layout.caret(self.to_shown(self.head()));
        if self.single_line {
            let width = f32::from(self.view.size.width) / self.zoom - 2. * self.inset.x - 2.;
            self.scroll.x = self.scroll.x.clamp((x - width).max(0.), x.max(0.));
        } else {
            let bottom = y + height + 2. * self.inset.y - self.visible_height();
            self.scroll.y = self.scroll.y.min(y).max(bottom).max(0.);
        }
    }

    fn origin(&self) -> Point<Pixels> {
        self.view.origin + point(px((self.inset.x - self.scroll.x) * self.zoom), px((self.inset.y - self.scroll.y) * self.zoom))
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((layout, _)) = &self.layout else { return 0 };
        let at = position - self.origin();
        self.from_shown(layout.index_at(f32::from(at.x) / self.zoom, f32::from(at.y) / self.zoom)).min(self.text.len())
    }

    // MARK: Input

    fn vertical(&mut self, lines: f32, extend: bool, cx: &mut Context<Self>) {
        let Some((layout, _)) = self.layout.clone() else { return };
        let (x, y, height) = layout.caret(self.to_shown(self.head()));
        let goal = self.goal.unwrap_or(x);
        let target = y + height / 2. + lines * height;
        let head = if target < 0. {
            0
        } else if target > layout.height {
            self.text.len()
        } else {
            self.from_shown(layout.index_at(goal, target))
        };
        self.select(head, extend, cx);
        self.goal = Some(goal);
    }

    fn line_edge(&self, end: bool) -> usize {
        let Some((layout, _)) = &self.layout else { return self.head() };
        let Some(line) = layout.line_of(self.to_shown(self.head())) else { return self.head() };
        let index = if end { layout.index_at(f32::MAX, line.y + line.height / 2.) } else { line.range.start };
        self.from_shown(index)
    }

    fn delete_to(&mut self, index: usize, cx: &mut Context<Self>) {
        let range = if self.selection.is_empty() { index.min(self.head())..index.max(self.head()) } else { self.selection.clone() };
        if !range.is_empty() {
            self.replace(range, "", Kind::Delete, cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            return; // The input method uses these keys.
        }
        let m = event.keystroke.modifiers;
        let (head, extend) = (self.head(), m.shift);
        let goal = self.goal.take();
        let mut handled = true;
        match event.keystroke.key.as_str() {
            "left" if m.platform => self.select(self.line_edge(false), extend, cx),
            "right" if m.platform => self.select(self.line_edge(true), extend, cx),
            "left" if m.alt => self.select(previous_word(&self.text, head), extend, cx),
            "right" if m.alt => self.select(next_word(&self.text, head), extend, cx),
            "left" if !extend && !self.selection.is_empty() => self.select(self.selection.start, false, cx),
            "right" if !extend && !self.selection.is_empty() => self.select(self.selection.end, false, cx),
            "left" => self.select(previous(&self.text, head), extend, cx),
            "right" => self.select(next(&self.text, head), extend, cx),
            "up" if m.platform => self.select(0, extend, cx),
            "down" if m.platform => self.select(self.text.len(), extend, cx),
            "up" if m.alt => {
                let start = paragraph_at(&self.text, head).start;
                let before = if start == head { paragraph_at(&self.text, head.saturating_sub(1)).start } else { start };
                self.select(before, extend, cx)
            }
            "down" if m.alt => {
                let end = paragraph_at(&self.text, head).end;
                let after = if end == head && end < self.text.len() { paragraph_at(&self.text, head + 1).end } else { end };
                self.select(after, extend, cx)
            }
            "up" | "down" => {
                self.goal = goal;
                self.vertical(if event.keystroke.key == "up" { -1. } else { 1. }, extend, cx);
            }
            "home" => self.scroll_by(f32::MIN / 4., cx),
            "end" => self.scroll_by(f32::MAX / 4., cx),
            "pageup" => self.scroll_by(30. - self.visible_height(), cx),
            "pagedown" => self.scroll_by(self.visible_height() - 30., cx),
            "backspace" if m.platform => self.delete_to(self.line_edge(false), cx),
            "backspace" if m.alt => self.delete_to(previous_word(&self.text, head), cx),
            "backspace" => self.delete_to(previous(&self.text, head), cx),
            "delete" if m.alt => self.delete_to(next_word(&self.text, head), cx),
            "delete" => self.delete_to(next(&self.text, head), cx),
            "a" if m.control => self.select(paragraph_at(&self.text, head).start, extend, cx),
            "e" if m.control => self.select(paragraph_at(&self.text, head).end, extend, cx),
            "b" if m.control => self.select(previous(&self.text, head), extend, cx),
            "f" if m.control => self.select(next(&self.text, head), extend, cx),
            "p" if m.control => self.vertical(-1., extend, cx),
            "n" if m.control => self.vertical(1., extend, cx),
            "h" if m.control => self.delete_to(previous(&self.text, head), cx),
            "d" if m.control => self.delete_to(next(&self.text, head), cx),
            "k" if m.control => {
                let end = paragraph_at(&self.text, head).end;
                self.delete_to(if end == head { next(&self.text, head) } else { end }, cx)
            }
            "enter" if m.platform => handled = false,
            "enter" if self.submits && !(m.shift && !self.single_line) => cx.emit(EditorEvent::Submit),
            "enter" => self.replace(self.selection.clone(), "\n", Kind::Insert, cx),
            "escape" => cx.emit(EditorEvent::Cancel),
            "tab" if self.single_line => {
                if m.shift { window.focus_prev(cx) } else { window.focus_next(cx) }
            }
            "tab" if !m.control && !m.platform && !m.alt => self.replace(self.selection.clone(), "\t", Kind::Insert, cx),
            _ => handled = false,
        }
        if handled {
            cx.stop_propagation();
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() && !self.secure {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text[self.selection.clone()].into()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        if !self.selection.is_empty() && !self.secure {
            self.replace(self.selection.clone(), "", Kind::Other, cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(self.selection.clone(), &text.replace("\r\n", "\n"), Kind::Other, cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.marked = None;
        self.goal = None;
        let index = self.index_at(event.position);
        if event.modifiers.shift {
            self.drag = Some((if self.reversed { self.selection.end..self.selection.end } else { self.selection.start..self.selection.start }, 1));
            self.drag_to(index, cx);
        } else {
            let unit = unit_at(&self.text, index, event.click_count);
            (self.selection, self.reversed) = (unit.clone(), false);
            self.drag = Some((unit, event.click_count));
        }
        self.active_at = Instant::now();
        cx.notify();
    }

    fn drag_to(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((anchor, clicks)) = self.drag.clone() else { return };
        let unit = unit_at(&self.text, index, clicks);
        self.selection = anchor.start.min(unit.start)..anchor.end.max(unit.end);
        self.reversed = unit.start < anchor.start;
        self.moved(cx);
    }
}

impl EntityInputHandler for Editor {
    fn text_for_range(&mut self, range: Range<usize>, adjusted: &mut Option<Range<usize>>, _: &mut Window, _: &mut Context<Self>) -> Option<String> {
        let range = range_from_utf16(&self.text, &range);
        *adjusted = Some(to_utf16(&self.text, range.start)..to_utf16(&self.text, range.end));
        Some(self.text[range].into())
    }
    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let range = to_utf16(&self.text, self.selection.start)..to_utf16(&self.text, self.selection.end);
        Some(UTF16Selection { range, reversed: self.reversed })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|r| to_utf16(&self.text, r.start)..to_utf16(&self.text, r.end))
    }
    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }
    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, _: &mut Window, cx: &mut Context<Self>) {
        let range = range.map(|r| range_from_utf16(&self.text, &r)).or(self.marked.take()).unwrap_or(self.selection.clone());
        self.marked = None;
        self.replace(range, text, Kind::Insert, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|r| range_from_utf16(&self.text, &r)).or(self.marked.take()).unwrap_or(self.selection.clone());
        let start = range.start;
        self.replace(range, text, Kind::Other, cx);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        if let Some(selected) = selected {
            let inner = range_from_utf16(text, &selected);
            self.selection = start + inner.start..start + inner.end;
        }
    }
    fn bounds_for_range(&mut self, range: Range<usize>, _: Bounds<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let range = range_from_utf16(&self.text, &range);
        let (layout, _) = self.layout.as_ref()?;
        let (x, y, height) = layout.caret(self.to_shown(range.start));
        let origin = self.origin() + point(px(x * self.zoom), px(y * self.zoom));
        Some(bounds(origin, size(px(1.), px(height * self.zoom))))
    }
    fn character_index_for_point(&mut self, at: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(to_utf16(&self.text, self.index_at(at)))
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let value = if self.secure { String::new() } else { self.text.clone() };
        div()
            .id("editor")
            .size_full()
            .key_context("Editor")
            .track_focus(&self.focus)
            .role(if self.single_line { Role::TextInput } else { Role::MultilineTextInput })
            .aria_label(self.label.clone())
            .aria_value(value)
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &Delete, _, cx| this.delete_to(this.head(), cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                if !this.step(false, cx) && this.shares_undo {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                if !this.step(true, cx) && this.shares_undo {
                    cx.propagate();
                }
            }))
            .on_key_down(cx.listener(Self::key))
            .child(EditorElement(cx.entity()))
    }
}

struct EditorElement(Entity<Editor>);

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        view: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.global::<crate::settings::Look>().theme.clone();
        let entity = self.0.clone();
        let focus = entity.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(view, entity.clone()), cx);
        window.set_cursor_style(CursorStyle::IBeam, hitbox);

        let (layout, origin, caret, selection, marked, zoom, raster_zoom, placeholder) = entity.update(cx, |this, _| {
            this.view = view;
            let layout = this.lay_out(f32::from(view.size.width) / this.zoom, window);
            if std::mem::take(&mut this.reveals_caret) {
                this.reveal_caret(&layout);
            }
            this.scroll.y = this.scroll.y.clamp(0., this.overflow());
            let blinks = this.active_at.elapsed().as_millis() / 530 % 2 == 0;
            let caret = (focus.is_focused(window) && window.is_window_active() && this.selection.is_empty() && blinks)
                .then(|| layout.caret(this.to_shown(this.head())));
            let selection = this.to_shown(this.selection.start)..this.to_shown(this.selection.end);
            let marked = this.marked.clone();
            let placeholder = this.text.is_empty().then(|| {
                let look = Look { tint: Tint::Stone, ..this.look.clone() };
                let rich = Rich::plain(&this.placeholder, look, 3.);
                TextLayout::new(Arc::new(rich), f32::MAX / 4., 1., window.text_system())
            });
            (layout, this.origin(), caret, selection, marked, this.zoom, this.raster_zoom, placeholder)
        });

        window.with_content_mask(Some(ContentMask { bounds: view, ..Default::default() }), |window| {
            let style = |selection| PaintStyle { zoom, raster_zoom, theme: &theme, selection, passages: &[] };
            if let Some(placeholder) = placeholder {
                placeholder.paint(origin, view, style(0..0), window);
            }
            let is_active = focus.is_focused(window);
            layout.paint(origin, view, style(if is_active { selection } else { 0..0 }), window);
            let place = |x: f32, y: f32| origin + point(px(x * zoom), px(y * zoom));
            if let Some(marked) = marked {
                let (start, end) = (layout.caret(marked.start), layout.caret(marked.end));
                if start.1 == end.1 {
                    let line = bounds(place(start.0, start.1 + start.2 - 2.), size(px((end.0 - start.0) * zoom), px(1.)));
                    window.paint_quad(fill(line, theme.ink));
                }
            }
            if let Some((x, y, height)) = caret {
                window.paint_layer(|window| {
                    window.paint_quad(fill(bounds(place(x, y), size(px((1.5 * zoom).max(1.)), px((height - 2.) * zoom))), theme.focus));
                });
            }
        });

        let (editor, area) = (entity.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && area.is_hovered(window) {
                editor.update(cx, |this, cx| this.mouse_down(event, window, cx));
                cx.stop_propagation();
            }
        });
        let editor = entity.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() && event.dragging() && editor.read(cx).drag.is_some() {
                editor.update(cx, |this, cx| this.drag_to(this.index_at(event.position), cx));
                cx.stop_propagation();
            }
        });
        let editor = entity.clone();
        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() && editor.read(cx).drag.is_some() {
                editor.update(cx, |this, _| this.drag = None);
            }
        });
        let area = hitbox.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && entity.read(cx).scrolls && area.should_handle_scroll(window) {
                let delta = event.delta.pixel_delta(px(20.));
                entity.update(cx, |this, cx| this.scroll_by(-f32::from(delta.y) / this.zoom, cx));
                cx.stop_propagation();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_and_paragraphs() {
        let text = "One two.\nthree 🙂 four";
        assert_eq!(&text[word_at(text, 5)], "two");
        assert_eq!(&text[paragraph_at(text, 10)], "three 🙂 four");
        assert_eq!(&text[previous_word(text, text.len())..], "four");
        assert_eq!(next_word(text, 0), 3);
        assert_eq!(from_utf16(text, to_utf16(text, 19)), 19);
        assert_eq!(previous("a👩‍👩‍👧", "a👩‍👩‍👧".len()), 1);
    }
}
