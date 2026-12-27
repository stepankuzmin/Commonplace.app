//! The two menus of the taskbar: what leaves the app, and what the app is.

use super::{Canvas, library::Menu};
use crate::{
    controls::{self, menu_item},
    hole::{Hole, portable, shorten},
    settings::questions::Questions,
    theme::Theme,
};
use gpui::{AnyElement, AppContext, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, div, px};

/// The original project, from which this app is rebuilt.
const PROJECT: &str = "https://github.com/shlokkhemani/rabbithole";

fn markdown(hole: &Hole, id: &str, trail: bool, questions: &Questions) -> String {
    let path = if trail { hole.lineage(id) } else { hole.node(id).into_iter().collect() };
    let parts = path.iter().enumerate().map(|(depth, node)| {
        let title = if node.title.is_empty() { "Untitled" } else { &node.title };
        let text = |name: &str| node.origin[name].as_str().filter(|text| !text.is_empty());
        let selected = text("selected_text");
        let quick = text("lens").map(|key| questions.find(selected.is_some(), key).map_or(key, |question| &question.label));
        let ask = quick.into_iter().chain(text("question")).collect::<Vec<_>>().join(" — ");
        let origin = match (selected, ask.is_empty()) {
            (Some(selected), true) => format!("> Asked about: “{selected}”\n\n"),
            (Some(selected), false) => format!("> Asked about: “{selected}” — {ask}\n\n"),
            (None, true) => String::new(),
            (None, false) => format!("> Follow-up — {ask}\n\n"),
        };
        let body = node.markdown.trim();
        let body = if body.is_empty() { "_(still being written)_" } else { body };
        format!("{} {title}\n\n{origin}{body}\n", "#".repeat(1 + depth.min(3)))
    });
    parts.collect::<Vec<_>>().join("\n---\n\n")
}

impl Canvas {
    /// Copies a document, or the trail of documents that leads to it.
    pub(in crate::canvas) fn copy_document(&mut self, id: &str, trail: bool, cx: &mut Context<Self>) {
        let Some(hole) = &self.hole else { return };
        let count = hole.lineage(id).len();
        let message = match (trail, count) {
            (true, 1) => "Copied this document as Markdown".to_string(),
            (true, _) => format!("Copied the trail — {count} documents"),
            (false, _) => format!("Copied “{}” as Markdown", shorten(hole.node(id).map(|node| node.title.as_str()).filter(|title| !title.is_empty()).unwrap_or("Untitled"), 40)),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(markdown(hole, id, trail, cx.global::<Questions>())));
        self.show_toast(message, cx);
    }

    pub(super) fn copy_current(&mut self, trail: bool, cx: &mut Context<Self>) {
        let id = self.current.clone();
        self.copy_document(&id, trail, cx);
    }

    /// Asks where to save the open Rabbithole and writes it there.
    pub(super) fn export_file(&mut self, is_snapshot: bool, cx: &mut Context<Self>) {
        let state = self.view_state();
        let Some(mut hole) = self.hole.clone() else { return };
        hole.set_view_state(&state);
        let store = self.store.clone();
        let name = portable::file_name(&hole.title, if is_snapshot { "html" } else { "rabbithole" });
        let folder = std::env::home_dir().unwrap_or_default().join("Downloads");
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |canvas, cx| {
            let work = cx.background_spawn(async move {
                let Some(path) = chosen.await?? else { return anyhow::Ok(None) };
                let files = store.files(&hole.id)?;
                let body = if is_snapshot { portable::snapshot(&hole, &files) } else { portable::export(&hole, &files) };
                crate::store::write(&path, body.as_bytes())?;
                Ok(Some(path))
            });
            let result = work.await;
            let _ = canvas.update(cx, |canvas, cx| match result {
                Ok(None) => {}
                Ok(Some(path)) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    canvas.show_toast_with(format!("Saved {name}."), "Show in Finder", move |_, _, cx| cx.reveal_path(&path), cx);
                }
                Err(error) => canvas.show_toast(format!("Couldn't save the file. {error:#}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn toggle_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some_and(|(open, _)| open == menu) {
            window.focus(&self.focus, cx);
        } else {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.menu = Some((menu, focus));
        }
        cx.notify();
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn open_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, focus) = self.menu.as_ref()?;
        let theme = *cx.global::<Theme>();
        let (next, last) = (focus.clone(), focus.clone());
        let body = controls::popover(&theme)
            .id("menu")
            .role(gpui::Role::Menu)
            .key_context("Menu")
            .track_focus(focus)
            .p(px(6.))
            .on_action(move |_: &controls::Next, window, cx| controls::step_focus(&next, false, window, cx))
            .on_action(move |_: &controls::Last, window, cx| controls::step_focus(&last, true, window, cx))
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_menu(window, cx)))
            .flex()
            .flex_col();
        let item = |id: &'static str, label: &'static str, picture: Option<&'static str>, action: fn(&mut Canvas, &mut Context<Canvas>)| {
            menu_item(id, label, picture, &theme).on_click(cx.listener(move |canvas, _, window, cx| {
                canvas.close_menu(window, cx);
                action(canvas, cx);
            }))
        };
        let body = match menu {
            Menu::Share => body
                .aria_label("Share and export")
                .w(px(272.))
                .child(item("copy-trail", "Copy trail as Markdown", Some("trail"), |canvas, cx| canvas.copy_current(true, cx)))
                .child(item("copy-document", "Copy document as Markdown", Some("copy"), |canvas, cx| canvas.copy_current(false, cx)))
                .child(controls::line(&theme))
                .child(item("save-snapshot", "Save snapshot (.html)…", Some("download"), |canvas, cx| canvas.export_file(true, cx)))
                .child(item("save-rabbithole", "Export Rabbithole (.rabbithole)…", Some("package"), |canvas, cx| canvas.export_file(false, cx))),
            Menu::Project => {
                let words = div().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child("Rabbithole")).child(div().text_size(px(10.)).text_color(theme.dim).child("Open source · MIT"));
                body.aria_label("Rabbithole project")
                    .w(px(264.))
                    .child(div().flex().items_center().gap(px(10.)).px(px(10.)).pt(px(8.)).pb(px(12.)).child(controls::icon("bunny", 20., theme.accent)).child(words))
                    .child(item("about", "About Rabbithole", None, |_, _| crate::menu_bar::about()))
                    .child(item("github", "The original on GitHub", None, |_, cx| cx.open_url(PROJECT)).child(div().flex_1()).child(div().text_size(px(10.)).text_color(theme.faint).child("↗")))
            }
        };
        let place = div().absolute().top(px(60.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(body);
        let place = if *menu == Menu::Share { place.right(px(14.)) } else { place.left(px(14.)) };
        // A click beside the menu closes it and does nothing else.
        Some(div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_menu(window, cx))).child(place).into_any_element())
    }
}

#[test]
fn a_copied_trail_keeps_headings_quotes_and_the_persons_own_labels() {
    use crate::hole::Ask;
    let mut hole = Hole::new("One", "First", None);
    let ask = Ask { node_id: "two".into(), parent_id: Some(hole.root_id.clone()), selected_text: "First".into(), question: "Why?".into(), lens: Some("eli5".into()), ..Default::default() };
    hole.ask(ask, "now").unwrap();
    let mut questions = Questions::default();
    questions.edit(true, "eli5", "Simply", "Explain.");
    let title = hole.node("two").unwrap().title.clone();
    assert_eq!(markdown(&hole, "two", true, &questions), format!("# One\n\nFirst\n\n---\n\n## {title}\n\n> Asked about: “First” — Simply — Why?\n\n_(still being written)_\n"));
    assert!(markdown(&hole, "two", false, &questions).starts_with(&format!("# {title}\n")));
}
