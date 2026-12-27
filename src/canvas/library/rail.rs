//! The list of all Rabbitholes at the left of the canvas.

use super::{Canvas, LAST};
use crate::{
    controls::{self, press},
    store::Summary,
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, StatefulInteractiveElement, Styled, Subscription,
    UniformListScrollHandle, Window, actions, div, prelude::FluentBuilder, px, uniform_list,
};
use gpui_base::input::{Input, InputEvent, InputState};
use jiff::Timestamp;

actions!(rail, [Search]);

pub(super) const WIDTH: f32 = 224.;

pub(super) fn keys() -> Vec<KeyBinding> {
    let mut keys = vec![KeyBinding::new("cmd-f", Search, Some("Rail"))];
    for context in ["Rail", "Rail > Input"] {
        keys.push(KeyBinding::new("escape", controls::Close, Some(context)));
        keys.push(KeyBinding::new("down", controls::Next, Some(context)));
        keys.push(KeyBinding::new("up", controls::Last, Some(context)));
    }
    keys
}

#[derive(Default)]
pub(super) struct Rail {
    pub is_open: bool,
    /// None until the list was read once.
    rows: Option<Vec<Summary>>,
    focus: Option<FocusHandle>,
    search: Option<(Entity<InputState>, Subscription)>,
    renaming: Option<(String, Entity<InputState>, Subscription)>,
    list: UniformListScrollHandle,
}

impl Rail {
    fn shown(&self, query: &str) -> Vec<Summary> {
        let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
        self.rows.iter().flatten().filter(|row| words.iter().all(|word| row.title.to_lowercase().contains(word))).cloned().collect()
    }
}

/// How long ago something changed, as the original says it.
fn ago(updated_at: &str, now: Timestamp) -> String {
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
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search Rabbitholes"));
        let events = cx.subscribe_in(&search, window, |canvas, field, event, window, cx| match event {
            InputEvent::Change => {
                canvas.library.rail.list.scroll_to_item(0, gpui::ScrollStrategy::Top);
                cx.notify();
            }
            InputEvent::PressEnter { .. } => {
                let query = field.read(cx).value().to_string();
                if let Some(first) = canvas.library.rail.shown(&query).first() {
                    canvas.open_from_library(&first.id, window, cx);
                }
            }
            _ => {}
        });
        let rail = &mut self.library.rail;
        (rail.is_open, rail.focus, rail.search, rail.renaming) = (true, Some(focus), Some((search, events)), None);
        self.refresh_rail(cx);
        cx.notify();
    }

    fn close_rail(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rail = &mut self.library.rail;
        if rail.renaming.take().is_some() {
            if let Some(focus) = &rail.focus {
                window.focus(focus, cx);
            }
        } else {
            rail.is_open = false;
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// The letters that work on the canvas work here too, but in a field they are only letters.
    fn rail_key(&mut self, event: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let rail = &self.library.rail;
        let fields = rail.search.iter().map(|(field, _)| field).chain(rail.renaming.iter().map(|(_, field, _)| field));
        let is_writing = fields.into_iter().any(|field| field.focus_handle(cx).is_focused(window));
        if is_writing || event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "s" => self.toggle_rail(window, cx),
            "n" => self.new_document(window, cx),
            _ => return,
        }
        cx.stop_propagation();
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

    pub(super) fn start_rename(&mut self, id: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| InputState::new(window, cx).default_value(title.to_string()));
        field.update(cx, |field, cx| field.select_all(window, cx));
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe_in(&field, window, |canvas, _, event, window, cx| {
            if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                canvas.finish_rename(window, cx);
            }
        });
        self.library.rail.renaming = Some((id.to_string(), field, events));
        cx.notify();
    }

    fn finish_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, field, _)) = self.library.rail.renaming.take() else { return };
        let title = field.read(cx).value().split_whitespace().collect::<Vec<_>>().join(" ");
        if field.focus_handle(cx).is_focused(window)
            && let Some(focus) = &self.library.rail.focus
        {
            window.focus(focus, cx);
        }
        cx.notify();
        let Some(row) = self.library.rail.rows.iter_mut().flatten().find(|row| row.id == id).filter(|row| !title.is_empty() && row.title != title) else { return };
        row.title = title.clone();
        if let Some(hole) = self.hole.as_mut().filter(|hole| hole.id == id) {
            hole.title = title;
            return self.save_soon(false, cx);
        }
        if self.rename_for_agent(&id, &title, cx) {
            return;
        }
        let store = self.store.clone();
        let work = cx.background_spawn(async move { store.rename(&id, &title) });
        cx.spawn(async move |canvas, cx| {
            if let Err(error) = work.await {
                let _ = canvas.update(cx, |canvas, cx| canvas.file_error(error, cx));
            }
        })
        .detach();
    }

    /// Deletes a Rabbithole at once and keeps its files until nobody can want it back.
    pub(super) fn delete_rabbithole(&mut self, id: &str, title: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.end_for_deleted(id, cx);
        let is_current = self.hole.as_ref().is_some_and(|hole| hole.id == id);
        if is_current {
            self.show_nothing(window, cx);
        }
        self.saver.flush();
        // The toast of the last one ends here, and with it the way back.
        self.store.forget_removed();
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
        let next = self.library.rail.rows.iter().flatten().next().map(|row| row.id.clone());
        if let Some(next) = next.filter(|_| is_current) {
            self.open_from_library(&next, window, cx);
        }
        cx.notify();
    }

    fn rail_row(&self, row: &Summary, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let current = self.hole.as_ref().filter(|hole| hole.id == row.id);
        // The open one may have got its title from its first answer since the list was read.
        let title = current.map_or(&row.title, |hole| &hole.title).clone();
        let shown = if title.is_empty() { "Untitled".to_string() } else { title.clone() };
        let line = div().h(px(32.)).w_full().flex().items_center().rounded(px(8.)).when(current.is_some(), |line| line.bg(theme.text.opacity(0.05)));
        if let Some((_, field, _)) = self.library.rail.renaming.as_ref().filter(|(id, ..)| *id == row.id) {
            controls::bare_field(field, theme, cx);
            return line.px(px(8.)).border_1().border_color(theme.focus).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(div().flex_1().child(Input::new(field))).into_any_element();
        }
        let group = gpui::SharedString::from(row.id.clone());
        let surface = theme.bar.blend(theme.text.opacity(if current.is_some() { 0.05 } else { 0. }));
        // The two buttons lie over the end of a long title, and only while the pointer or the keyboard is there.
        let action = |name: &'static str, label: String| {
            press(name, label.clone(), theme)
                .justify_center()
                .size(px(24.))
                .rounded(px(6.))
                .bg(surface)
                .opacity(0.)
                .group_hover(group.clone(), |style| style.opacity(1.))
                .focus(|style| style.opacity(1.))
                .tooltip(controls::tip(label))
                .child(controls::icon(name, 14., theme.dim))
        };
        let (id, old) = (row.id.clone(), title.clone());
        let rename = action("rename", format!("Rename {shown}")).on_click(cx.listener(move |canvas, _, window, cx| {
            cx.stop_propagation();
            canvas.start_rename(&id, &old, window, cx);
        }));
        let (id, old) = (row.id.clone(), title);
        let delete = action("delete", format!("Delete {shown}")).on_click(cx.listener(move |canvas, _, window, cx| {
            cx.stop_propagation();
            canvas.delete_rabbithole(&id, &old, window, cx);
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
            .child(div().absolute().right(px(4.)).flex().child(rename).child(delete))
            .into_any_element()
    }

    pub(super) fn rail(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let rail = &self.library.rail;
        let (Some(focus), Some((search, _)), true) = (&rail.focus, &rail.search, rail.is_open) else { return None };
        let (next, last, find) = (focus.clone(), focus.clone(), search.focus_handle(cx));
        controls::bare_field(search, theme, cx);
        let query = search.read(cx).value().to_string();
        let rows = rail.shown(&query);
        let is_empty = rows.is_empty();
        let words = match &rail.rows {
            None => "",
            Some(all) if all.is_empty() => "No Rabbitholes yet.",
            Some(_) if is_empty => "No matching Rabbitholes.",
            Some(_) => "",
        };
        let count = rows.len();
        let list = uniform_list(
            "rabbitholes",
            count,
            cx.processor(move |canvas: &mut Self, range: std::ops::Range<usize>, _, cx| {
                let theme = *cx.global::<Theme>();
                rows.get(range).into_iter().flatten().map(|row| canvas.rail_row(row, &theme, cx)).collect::<Vec<_>>()
            }),
        );
        let field: Div = div().flex_none().m(px(8.)).mb(px(4.)).flex().items_center().gap(px(7.)).px(px(8.)).py(px(5.)).rounded(px(8.)).bg(theme.text.opacity(0.05)).text_size(px(12.)).child(controls::icon("search", 12., theme.faint)).child(div().flex_1().min_w_0().child(Input::new(search)));
        let body = controls::popover(theme)
            .id("rail-list")
            .role(gpui::Role::Navigation)
            .aria_label("Rabbitholes")
            .key_context("Rail")
            .track_focus(focus)
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_rail(window, cx)))
            .on_action(move |_: &controls::Next, window, cx| controls::step_focus(&next, false, window, cx))
            .on_action(move |_: &controls::Last, window, cx| controls::step_focus(&last, true, window, cx))
            .on_action(move |_: &Search, window, cx| window.focus(&find, cx))
            .on_key_down(cx.listener(Self::rail_key))
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_color(if focus.is_focused(window) { theme.focus } else { theme.border })
            .child(field)
            .when(!words.is_empty(), |body| body.child(div().px(px(16.)).py(px(7.)).text_size(px(12.)).text_color(theme.faint).child(words)))
            .child(list.track_scroll(&rail.list).flex_1().min_h_0().px(px(8.)).pb(px(12.)));
        let place = div().w(px(WIDTH)).h_full().child(body);
        Some(div().absolute().top(px(68.)).bottom(px(14.)).left(px(14.)).child(controls::enter("rail-in", place, px(8.), cx)).into_any_element())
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

    #[test]
    fn a_search_finds_every_word_in_any_order() {
        let row = |title: &str| Summary { id: title.into(), title: title.into(), updated_at: String::new(), count: 1 };
        let rail = Rail { rows: Some(vec![row("How rabbits dig"), row("Digging deeper"), row("Water mills")]), ..Default::default() };
        assert_eq!(rail.shown(" DIG  rab ").iter().map(|row| row.title.as_str()).collect::<Vec<_>>(), ["How rabbits dig"]);
        assert_eq!((rail.shown("").len(), rail.shown("dig").len(), rail.shown("x").len()), (3, 2, 0));
    }
}
