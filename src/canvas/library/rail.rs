//! The list of all books at the left of the canvas.

use super::{Canvas, LAST};
use crate::{
    controls::{self, press},
    store::Summary,
    theme::Theme,
    window,
};
use gpui::{
    AnyElement, App, AppContext, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, StatefulInteractiveElement, Styled, UniformListScrollHandle, Window,
    div, prelude::FluentBuilder, px, uniform_list,
};
use jiff::Timestamp;

pub(super) const WIDTH: f32 = 224.;

pub(super) fn keys() -> Vec<KeyBinding> {
    const RAIL: Option<&str> = Some("Rail");
    vec![KeyBinding::new("escape", controls::Close, RAIL), KeyBinding::new("tab", controls::Next, RAIL), KeyBinding::new("shift-tab", controls::Last, RAIL)]
}

#[derive(Default)]
pub(super) struct Rail {
    pub is_open: bool,
    /// It came with its window, so it does not move in by itself.
    is_at_once: bool,
    /// None until the list was read once.
    rows: Option<Vec<Summary>>,
    focus: Option<FocusHandle>,
    list: UniformListScrollHandle,
}

/// How long ago something changed, as the original says it.
pub(in crate::canvas) fn ago(updated_at: &str, now: Timestamp) -> String {
    let Ok(at) = updated_at.parse::<Timestamp>() else { return "Updated at an unknown time".into() };
    let seconds = (now.as_second() - at.as_second()).max(0);
    let units = [(60, 1, "second"), (3600, 60, "minute"), (86_400, 3600, "hour"), (2_592_000, 86_400, "day"), (31_536_000, 2_592_000, "month")];
    let (_, length, unit) = units.into_iter().find(|(limit, ..)| seconds < *limit).unwrap_or((0, 31_536_000, "year"));
    match ((seconds as f64 / length as f64).round() as i64, unit) {
        (0, "second") => "Updated now".into(),
        (1, "day") => "Updated yesterday".into(),
        (1, "month" | "year") => format!("Updated last {unit}"),
        (1, _) => format!("Updated 1 {unit} ago"),
        (count, _) => format!("Updated {count} {unit}s ago"),
    }
}

impl Canvas {
    pub(super) fn toggle_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.rail.is_open {
            return self.close_rail(window, cx);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        (self.library.rail.is_open, self.library.rail.focus) = (true, Some(focus));
        self.refresh_rail(cx);
        cx.notify();
    }

    /// Opens the list in a window that starts without a book.
    pub fn show_books(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.library.rail.is_open {
            self.toggle_rail(window, cx);
            self.library.rail.is_at_once = true;
        }
    }

    /// The files of deleted books go away, unless another window can still bring one back.
    pub(in crate::canvas) fn forget_deleted_books(&self, cx: &App) {
        if crate::window::all(cx).len() <= 1 {
            self.store.forget_removed();
        }
    }

    fn close_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.library.rail.is_open, self.library.rail.is_at_once) = (false, false);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Reads the list again when it can be seen.
    pub(super) fn refresh_rail(&mut self, cx: &mut Context<Self>) {
        if !self.library.rail.is_open {
            return;
        }
        self.save();
        let (store, saver) = (self.store.clone(), self.saver.clone());
        let read = cx.background_spawn(async move {
            saver.flush();
            store.list()
        });
        cx.spawn(async move |canvas, cx| {
            let rows = read.await;
            let _ = canvas.update(cx, |canvas, cx| {
                canvas.library.rail.rows = Some(rows);
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes a book at once and keeps its files until nobody can want it back.
    pub(in crate::canvas) fn delete_book(&mut self, id: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(other) = window::showing(id, cx) {
            let _ = other.update(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
        }
        self.end_for_deleted(id, cx);
        let is_current = self.book.as_ref().is_some_and(|book| book.id == id);
        if is_current {
            self.show_nothing(window, cx);
        }
        self.saver.flush();
        // The toast of the last one ends here, and with it the way back.
        self.forget_deleted_books(cx);
        if let Err(error) = self.store.set_aside(id) {
            return self.file_error(error, cx);
        }
        if self.store.preferences().get(LAST).is_some_and(|last| last == id) {
            let _ = self.store.set_preference(LAST, None);
        }
        if let Some(rows) = &mut self.library.rail.rows {
            rows.retain(|row| row.id != id);
        }
        let back = id.to_string();
        self.show_toast_with(format!("Deleted “{}”", if title.is_empty() { "Untitled" } else { title }), "Undo", move |canvas, _, cx| {
            if let Err(error) = canvas.store.bring_back(&back) {
                canvas.file_error(error, cx);
            }
            canvas.refresh_rail(cx);
        }, cx);
        window::in_others(window, cx, |canvas, _, cx| canvas.refresh_rail(cx));
        let next = self.library.rail.rows.iter().flatten().find(|row| window::showing(&row.id, cx).is_none()).map(|row| row.id.clone());
        if let Some(next) = next.filter(|_| is_current) {
            self.open_from_library(&next, window, cx);
        }
        cx.notify();
    }

    fn rail_row(&self, row: &Summary, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = self.book.as_ref().filter(|book| book.id == row.id);
        // The open one may have got its title from its first answer since the list was read.
        let title = current.map_or(&row.title, |book| &book.title).clone();
        let shown = if title.is_empty() { "Untitled".to_string() } else { title.clone() };
        let line = div().h(px(32.)).w_full().flex().items_center().rounded(px(8.)).when(current.is_some(), |line| line.bg(theme.text.opacity(0.05)));
        let group = gpui::SharedString::from(row.id.clone());
        let surface = theme.bar.blend(theme.text.opacity(if current.is_some() { 0.05 } else { 0. }));
        // The button lies over the end of a long title, and only while the pointer or the keyboard is there.
        let label = format!("Delete {shown}");
        let (id, old) = (row.id.clone(), title);
        let delete = press("delete", label.clone(), theme)
            .justify_center()
            .size(px(24.))
            .rounded(px(6.))
            .bg(surface)
            .opacity(0.)
            .group_hover(group.clone(), |style| style.opacity(1.))
            .focus(|style| style.opacity(1.))
            .tooltip(controls::tip(label))
            .child(controls::icon("delete", 14., theme.dim))
            .on_click(cx.listener(move |canvas, _, window, cx| {
                cx.stop_propagation();
                canvas.delete_book(&id, &old, window, cx);
            }));
        let id = row.id.clone();
        let open = press("open", shown.clone(), theme)
            .flex_1()
            .min_w_0()
            .h_full()
            .px(px(8.))
            .rounded(px(8.))
            .tooltip(controls::tip(ago(&row.updated_at, Timestamp::now())))
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.open_from_library(&id, window, cx)))
            .child(div().min_w_0().truncate().text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(shown));
        line.id(group.clone())
            .relative()
            .group(group)
            .child(open)
            .child(div().absolute().right(px(4.)).child(delete))
            .into_any_element()
    }

    pub(super) fn rail(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rail = &self.library.rail;
        let (Some(focus), true) = (&rail.focus, rail.is_open) else { return None };
        let (next, last) = (focus.clone(), focus.clone());
        let rows = rail.rows.clone();
        let count = rows.as_ref().map_or(0, Vec::len);
        let is_empty = rows.as_ref().is_some_and(Vec::is_empty);
        let list = uniform_list(
            "books",
            count,
            cx.processor(move |canvas: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let theme = *cx.global::<Theme>();
                rows.as_ref().and_then(|rows| rows.get(range)).into_iter().flatten().map(|row| canvas.rail_row(row, &theme, cx)).collect::<Vec<_>>()
            }),
        );
        let body = controls::popover(theme)
            .id("rail-list")
            .role(gpui::Role::Navigation)
            .aria_label("Books")
            .key_context("Rail")
            .track_focus(focus)
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_rail(window, cx)))
            .on_action(move |_: &controls::Next, window, cx| controls::step_focus(&next, false, window, cx))
            .on_action(move |_: &controls::Last, window, cx| controls::step_focus(&last, true, window, cx))
            .on_key_down(cx.listener(Self::type_to_search))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_color(if focus.is_focused(window) { theme.focus } else { theme.border })
            .pt(px(12.))
            .when(is_empty, |body| body.child(div().px(px(16.)).py(px(7.)).text_size(px(12.)).text_color(theme.faint).child("No books yet.")))
            .child(list.track_scroll(&rail.list).flex_1().min_h_0().px(px(8.)).pb(px(12.)));
        let place = div().w(px(WIDTH)).h_full().child(body);
        Some(div().absolute().top(px(68.)).bottom(px(14.)).left(px(14.)).child(if self.library.rail.is_at_once { place.into_any_element() } else { controls::enter("rail-in", place, px(8.), cx) }).into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_as_in_the_original() {
        let now: Timestamp = "2026-06-15T12:00:00Z".parse().unwrap();
        let told = ["2026-06-15T12:00:00Z", "2026-06-15T11:59:30Z", "2026-06-15T11:59:00Z", "2026-06-15T09:00:00.123Z", "2026-06-14T10:00:00Z", "2026-06-10T12:00:00Z", "2026-05-10T12:00:00Z", "2023-06-10T12:00:00Z", "?"];
        let expected = ["now", "30 seconds ago", "1 minute ago", "3 hours ago", "yesterday", "5 days ago", "last month", "3 years ago", "at an unknown time"];
        assert_eq!(told.map(|at| ago(at, now)), expected.map(|words| format!("Updated {words}")));
    }
}
