//! All shortcuts of the app on one panel. Command-Slash opens and closes it everywhere.

use super::{
    Canvas,
    commands::{ActualSize, Alone, CopyDocument, EditAnswer, EditQuestion, Help, LastMark, NextMark, Rewrite, RewriteBranch, Save, SaveAs, Settings, Source, StopAnswer, Tidy, ToggleTheme, ZoomIn, ZoomOut, ZoomToFit},
    keys::{Back, Branch, Delete, End, Fold, LastStop, LeaveCard, Left, LineDown, LineUp, NextStop, OpenMark, PageDown, PageUp, Read, Right, SelectDown, SelectLeft, SelectRight, SelectUp, Top, Write},
    library, note, palette,
};
use crate::{
    composer,
    controls::{self, press},
    menu_bar::{CloseWindow, Hide, HideOthers, Minimize, NewWindow, Quit},
    theme::Theme,
};
use gpui::{
    Action, AnyElement, App, Context, Div, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, Keystroke, MouseButton, ParentElement, Role, ScrollHandle, StatefulInteractiveElement, Styled,
    Subscription, WeakFocusHandle, Window, div, point, px,
};
use gpui_base::input::{Copy, Cut, Enter, Paste, Redo, SelectAll, Undo};

type Row = (&'static str, &'static [&'static dyn Action]);
type Group = (&'static str, &'static [Row]);

/// What every shortcut does, by the place where it works. The keys themselves come from the key bindings.
const GROUPS: [Group; 8] = [
    (
        "General",
        &[
            ("Command Palette", &[&palette::Commands]),
            ("Find", &[&palette::Find]),
            ("New Book", &[&library::NewDocument]),
            ("Open File", &[&library::OpenFile]),
            ("Save", &[&Save]),
            ("Save As", &[&SaveAs]),
            ("Keyboard Shortcuts", &[&Help]),
            ("Light or Dark Appearance", &[&ToggleTheme]),
            ("Settings", &[&Settings]),
        ],
    ),
    (
        "Canvas",
        &[
            ("Select Card", &[&SelectLeft, &SelectRight, &SelectUp, &SelectDown]),
            ("Open in Reader", &[&Read]),
            ("New Branch", &[&Branch]),
            ("Ask or Note About Card", &[&Write]),
            ("Delete Branch", &[&Delete]),
            ("Collapse or Expand", &[&Fold]),
            ("Leave Card", &[&Back, &LeaveCard]),
            ("Tidy Up", &[&Tidy]),
            ("Zoom In or Out", &[&ZoomIn, &ZoomOut]),
            ("Zoom to Fit", &[&ZoomToFit]),
            ("Actual Size", &[&ActualSize]),
        ],
    ),
    (
        "Reader",
        &[
            ("Next or Previous Highlight", &[&NextMark, &LastMark]),
            ("Open Highlight", &[&OpenMark]),
            ("Go to Source", &[&Source]),
            ("Previous or Next Document", &[&Left, &Right]),
            ("Read Alone", &[&Alone]),
            ("Scroll Up or Down", &[&LineUp, &LineDown]),
            ("Page Up", &[&PageUp]),
            ("Page Down", &[&PageDown]),
            ("Go to Top", &[&Top]),
            ("Go to End", &[&End]),
            ("Go Back", &[&Back]),
        ],
    ),
    (
        "Questions and Answers",
        &[
            ("Edit Question or Note", &[&EditQuestion]),
            ("Edit Answer", &[&EditAnswer]),
            ("Rewrite", &[&Rewrite]),
            ("Rewrite Branch", &[&RewriteBranch]),
            ("Stop Answer", &[&StopAnswer]),
        ],
    ),
    (
        "Question or Note Field",
        &[
            ("Ask or Rewrite", &[&Enter { secondary: true, shift: false }]),
            ("Keep Note or Answer", &[&Enter { secondary: false, shift: false }]),
            ("Place Note on Canvas", &[&composer::PlaceNote]),
            ("New Line", &[&Enter { secondary: false, shift: true }]),
            ("Ask a Quick Question", &[&composer::First, &composer::Second, &composer::Third]),
            ("Thumbs Up or Down", &[&composer::ThumbsUp, &composer::ThumbsDown]),
            ("Bold or Italic", &[&composer::Bold, &composer::Italic]),
            ("Close Field", &[&composer::Close]),
        ],
    ),
    (
        "Open Note",
        &[("Ask", &[&note::Ask]), ("Edit", &[&note::Edit]), ("Place on Canvas", &[&note::Place]), ("Delete", &[&note::Delete]), ("Close Note", &[&note::Close])],
    ),
    (
        "Window",
        &[("Next Control", &[&NextStop]), ("Previous Control", &[&LastStop]), ("New Window", &[&NewWindow]), ("Close Window", &[&CloseWindow]), ("Minimize", &[&Minimize]), ("Hide Commonplace", &[&Hide]), ("Hide Others", &[&HideOthers]), ("Quit Commonplace", &[&Quit])],
    ),
    (
        "Edit",
        &[
            ("Undo or Redo", &[&Undo, &Redo]),
            ("Cut, Copy or Paste", &[&Cut, &Copy, &Paste]),
            ("Copy Document as Markdown", &[&CopyDocument]),
            ("Select All", &[&SelectAll]),
        ],
    ),
];

const COLUMN: f32 = 268.;
const GAP: f32 = 40.;
const PADDING: f32 = 28.;
const MARGIN: f32 = 24.;

/// A key as the menus of macOS write it.
fn written(key: &Keystroke) -> String {
    let modifiers = [(key.modifiers.control, '⌃'), (key.modifiers.alt, '⌥'), (key.modifiers.shift, '⇧'), (key.modifiers.platform, '⌘')];
    let mut text: String = modifiers.into_iter().filter_map(|(is_held, sign)| is_held.then_some(sign)).collect();
    text += match key.key.as_str() {
        "enter" => "↩",
        "backspace" => "⌫",
        "delete" => "⌦",
        "left" => "←",
        "right" => "→",
        "up" => "↑",
        "down" => "↓",
        "-" => "−",
        "escape" => "Esc",
        "space" => "Space",
        "tab" => "Tab",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page Up",
        "pagedown" => "Page Down",
        key => return text + &key.to_uppercase(),
    };
    text
}

/// Every key that does one of these things.
pub(super) fn keys_of(actions: &[&dyn Action], cx: &App) -> Vec<String> {
    let bindings = cx.key_bindings();
    let bindings = bindings.borrow();
    let mut keys = vec![];
    for binding in actions.iter().flat_map(|action| bindings.bindings_for_action(*action)) {
        let key = binding.keystrokes().iter().map(|key| written(key.inner())).collect::<String>();
        // ⌘= is ⌘+ without Shift.
        if key != "⌘=" && !keys.contains(&key) {
            keys.push(key);
        }
    }
    keys
}

/// "A", "A or B", "A, B or C".
pub(super) fn joined(keys: &[String]) -> String {
    keys.iter().enumerate().map(|(at, key)| format!("{}{key}", before(at, keys.len()))).collect()
}

fn before(at: usize, count: usize) -> &'static str {
    match at {
        0 => "",
        at if at + 1 == count => " or ",
        _ => ", ",
    }
}

#[cfg(test)]
pub(super) fn listed() -> impl Iterator<Item = Row> {
    GROUPS.into_iter().flat_map(|(_, rows)| rows.iter().copied())
}

/// Puts each group into the column that is the shortest so far.
pub(super) fn columns(count: usize) -> Vec<Vec<Group>> {
    let mut columns = vec![(0, vec![]); count];
    for group in GROUPS {
        let shortest = columns.iter_mut().min_by_key(|(rows, _)| *rows).expect("there is a column");
        // The title and the space below a group are as tall as two rows.
        shortest.0 += group.1.len() + 2;
        shortest.1.push(group);
    }
    columns.into_iter().map(|(_, groups)| groups).collect()
}

pub(super) struct Shortcuts {
    focus: FocusHandle,
    /// What had the keyboard before, such as a field with a question.
    before: Option<WeakFocusHandle>,
    pub(super) scroll: ScrollHandle,
    _left: Subscription,
}

impl Canvas {
    /// What has the keyboard, or had it before the panel that is open now.
    pub(super) fn had_keyboard(&self, window: &Window, cx: &App) -> Option<WeakFocusHandle> {
        let panel = self.palette.as_ref().map(|palette| &palette.before).or(self.shortcuts.as_ref().map(|shortcuts| &shortcuts.before));
        panel.cloned().unwrap_or_else(|| window.focused(cx).map(|focus| focus.downgrade()))
    }

    /// Closes the search and the shortcuts for something that takes the keyboard. Returns false if words could not be kept.
    pub(super) fn dismiss_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.palette.is_none() && self.shortcuts.is_none() {
            return true;
        }
        self.palette = None;
        self.shortcuts = None;
        cx.notify();
        // The field already lost focus. It will not get a second blur when the panel goes away.
        if let Some(field) = self.writing_in()
            && !self.keep_all_text(window, cx)
        {
            window.focus(&field.focus_handle(cx), cx);
            return false;
        }
        true
    }

    pub(super) fn toggle_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts.is_some() {
            return self.close_shortcuts(window, cx);
        }
        self.close_palette(window, cx);
        let before = window.focused(cx).map(|focus| focus.downgrade());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // Another command that takes the keyboard, such as the search, also takes the place of the panel.
        let left = cx.on_focus_out(&focus, window, |canvas, _, window, cx| {
            canvas.dismiss_panels(window, cx);
        });
        self.shortcuts = Some(Shortcuts { focus, before, scroll: ScrollHandle::new(), _left: left });
        cx.notify();
    }

    pub(super) fn close_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shortcuts) = self.shortcuts.take() else { return };
        self.give_back(shortcuts.before, window, cx);
        cx.notify();
    }

    /// Returns the keyboard to what had it before a panel opened, if that is still there.
    pub(super) fn give_back(&self, before: Option<WeakFocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        // The field of a note is gone after a save, but the note is still open.
        let rest = || self.note.as_ref().map_or_else(|| self.focus.clone(), note::NotePanel::focus);
        let before = before.and_then(|focus| focus.upgrade()).unwrap_or_else(rest);
        window.focus(&before, cx);
    }

    fn scroll_shortcuts(&mut self, by: f32, cx: &mut Context<Self>) {
        let Some(shortcuts) = &self.shortcuts else { return };
        let (offset, end) = (shortcuts.scroll.offset(), shortcuts.scroll.max_offset());
        shortcuts.scroll.set_offset(point(offset.x, (offset.y - px(by)).clamp(-end.y, px(0.))));
        cx.notify();
    }

    pub(super) fn shortcuts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shortcuts = self.shortcuts.as_ref()?;
        let theme = *cx.global::<Theme>();
        let room = f32::from(self.area.size.width) - 2. * MARGIN - 2. * PADDING;
        let count = (((room + GAP) / (COLUMN + GAP)) as usize).clamp(1, 3);
        let columns = columns(count).into_iter().map(|groups| div().w(px(COLUMN)).flex_none().flex().flex_col().gap(px(20.)).children(groups.into_iter().map(|group| group_of(group, &theme, cx))));
        let (hover, next, last) = (theme.highlight, shortcuts.focus.clone(), shortcuts.focus.clone());
        let close = press("close-shortcuts", "Close keyboard shortcuts", &theme)
            .justify_center()
            .size(px(28.))
            .rounded(px(6.))
            .hover(move |style| style.bg(hover))
            .child(controls::icon("close", 16., theme.dim))
            .on_click(cx.listener(|canvas, _, window, cx| canvas.close_shortcuts(window, cx)));
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(18.))
            .pb(px(12.))
            .pl(px(PADDING))
            .pr(px(14.))
            .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child("Keyboard Shortcuts"))
            .child(close);
        let body = div().id("shortcuts-body").min_h_0().overflow_y_scroll().track_scroll(&shortcuts.scroll).flex().items_start().gap(px(GAP)).px(px(PADDING)).pt(px(4.)).pb(px(PADDING)).children(columns);
        let panel = div()
            .id("shortcuts")
            .role(Role::Dialog)
            .aria_label("Keyboard Shortcuts")
            .key_context("Dialog")
            .track_focus(&shortcuts.focus)
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_shortcuts(window, cx)))
            .on_action(move |_: &controls::Next, window, cx| controls::step_focus(&next, false, window, cx))
            .on_action(move |_: &controls::Last, window, cx| controls::step_focus(&last, true, window, cx))
            .on_key_down(cx.listener(|canvas, event: &gpui::KeyDownEvent, _, cx| match event.keystroke.key.as_str() {
                "down" => canvas.scroll_shortcuts(40., cx),
                "up" => canvas.scroll_shortcuts(-40., cx),
                _ => {}
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .occlude()
            .flex()
            .flex_col()
            .max_h_full()
            .overflow_hidden()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.card)
            .shadow_xl()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .text_color(theme.text)
            .child(head)
            .child(body);
        // It opens and closes at once, because the keyboard does it.
        let backdrop = div().absolute().inset_0().occlude().flex().items_center().justify_center().p(px(MARGIN)).bg(theme.scrim);
        Some(backdrop.on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_shortcuts(window, cx))).child(panel).into_any_element())
    }
}

fn group_of((name, rows): Group, theme: &Theme, cx: &App) -> impl IntoElement {
    let rows = rows.iter().map(|(name, actions)| {
        let keys = keys_of(actions, cx);
        let label = format!("{name}: {}", joined(&keys));
        div().id(*name).role(Role::ListItem).aria_label(label).h(px(24.)).flex().items_center().justify_between().gap(px(12.)).child(*name).child(signs(&keys, theme))
    });
    div()
        .id(name)
        .role(Role::List)
        .aria_label(name)
        .flex()
        .flex_col()
        .child(div().h(px(24.)).flex().items_center().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(name))
        .children(rows)
}

fn signs(keys: &[String], theme: &Theme) -> Div {
    let count = keys.len();
    div().flex_none().flex().whitespace_nowrap().text_color(theme.dim).children(keys.iter().enumerate().flat_map(|(at, key)| {
        let word = before(at, count);
        [(!word.is_empty()).then(|| div().text_color(theme.faint).child(word)), Some(div().font_weight(FontWeight::MEDIUM).child(key.clone()))].into_iter().flatten()
    }))
}
