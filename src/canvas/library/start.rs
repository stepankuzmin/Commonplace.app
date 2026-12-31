//! The empty canvas view, and the dialog in which a canvas begins.

use super::{CanvasView, Origin, Status};
use crate::{
    controls::{self, press, primary, quiet_as},
    ingest,
    settings_sheet::Purpose,
    text::layout::WRITING_FONT,
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled, Subscription,
    Window, div, prelude::FluentBuilder, px,
};
use gpui_base::input::{InputEvent, TextareaState};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Ask,
    Paste,
    Link,
}

impl Way {
    /// The title, what it is for, the hint in the field, and the button.
    fn words(self) -> [&'static str; 4] {
        match self {
            Way::Ask => ["Ask a question", "What would you like to understand?", "Ask anything…", "Start exploring"],
            Way::Paste => ["Paste text or Markdown", "Paste anything you want to explore. We'll keep the Markdown intact.", "Paste text or Markdown here…", "Open in Commonplace"],
            Way::Link => ["Open a link", "Paste a link to an article, paper, or webpage. arXiv works especially well.", "https://…", "Open in Commonplace"],
        }
    }
}

pub(super) struct Entry {
    focus: FocusHandle,
    /// Words kept while the person chooses another way.
    words: gpui::SharedString,
    /// A form brought back after logout stays on disk until it is closed.
    saved: Option<std::path::PathBuf>,
    /// The way that the person has chosen, with its field.
    field: Option<(Way, Entity<TextareaState>, Subscription)>,
}

impl CanvasView {
    pub(in crate::canvas) fn entry_text(&self, cx: &gpui::App) -> gpui::SharedString {
        let Some(entry) = &self.library.entry else { return gpui::SharedString::default() };
        entry.field.as_ref().map_or_else(|| entry.words.clone(), |(_, field, _)| field.read(cx).value())
    }

    pub(in crate::canvas) fn has_entry_text(&self, cx: &gpui::App) -> bool {
        !self.entry_text(cx).is_empty()
    }

    pub(super) fn focus_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.has_entry() && self.setup.is_open() {
            // The form is what the person wants now, not what was there before the settings.
            self.setup.before = None;
            return self.close_settings(window, cx);
        }
        self.give_back(None, window, cx);
    }

    /// The part of the form for a new canvas that takes the keyboard.
    pub(in crate::canvas) fn entry_focus(&self, cx: &gpui::App) -> Option<FocusHandle> {
        let entry = self.library.entry.as_ref()?;
        Some(entry.field.as_ref().map_or_else(|| entry.focus.clone(), |(_, field, _)| field.focus_handle(cx)))
    }

    /// Logout cannot ask whether to discard the form.
    pub(in crate::canvas) fn keep_entry(&mut self, cx: &gpui::App) {
        let text = self.entry_text(cx);
        let Some(entry) = &mut self.library.entry else { return };
        if text.is_empty() {
            if let Some(path) = entry.saved.take() {
                let _ = std::fs::remove_file(path);
            }
            return;
        }
        let way = match entry.field.as_ref().map(|field| field.0) {
            Some(Way::Ask) => "ask",
            Some(Way::Link) => "link",
            Some(Way::Paste) => "paste",
            None => "options",
        };
        let path = entry.saved.get_or_insert_with(|| self.store.folder().join("forms").join(crate::book::ids::uuid()).with_extension("form"));
        if let Err(error) = crate::store::write(path, format!("{way}\n{text}").as_bytes()) {
            eprintln!("The new canvas form could not be saved. {error:#}");
        }
    }

    pub(crate) fn restore_entry(&mut self, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(saved) = std::fs::read_to_string(&path) else { return };
        let Some((way, text)) = saved.split_once('\n') else { return };
        self.open_entry(window, cx);
        let Some(entry) = self.library.entry.as_mut() else { return };
        entry.saved = Some(path);
        entry.words = text.to_owned().into();
        match way {
            "ask" => self.choose_way(Way::Ask, window, cx),
            "link" => self.choose_way(Way::Link, window, cx),
            "paste" => self.choose_way(Way::Paste, window, cx),
            _ => {}
        }
    }

    pub(super) fn open_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.dismiss_panels(window, cx) {
            return;
        }
        let words = self.entry_text(cx);
        let entry = self.library.entry.get_or_insert_with(|| Entry { focus: cx.focus_handle(), field: None, words: Default::default(), saved: None });
        entry.words = words;
        entry.field = None;
        self.focus_entry(window, cx);
        if self.library.loading.is_none() {
            self.library.status = None;
        }
        cx.notify();
    }

    pub(in crate::canvas) fn close_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.library.entry.take() {
            if let Some(path) = entry.saved {
                let _ = std::fs::remove_file(path);
            }
            if matches!(self.library.status, Some(Status::Failed(_))) {
                self.library.status = None;
            }
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn choose_way(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        let rows = match way {
            Way::Ask => (3, 9),
            Way::Paste => (10, 15),
            Way::Link => (1, 3),
        };
        let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(rows.0, rows.1).submit_on_enter(way != Way::Paste).placeholder(way.words()[2]));
        let text = self.entry_text(cx);
        if !text.is_empty() {
            field.update(cx, |field, cx| field.set_value(text, window, cx));
        }
        let events = cx.subscribe_in(&field, window, move |canvas_view, _, event, window, cx| {
            if let InputEvent::PressEnter { shift: false, secondary } = event
                && (way != Way::Paste || *secondary)
            {
                canvas_view.submit(window, cx);
            }
        });
        window.focus(&field.focus_handle(cx), cx);
        if let Some(entry) = &mut self.library.entry {
            entry.words = Default::default();
            entry.field = Some((way, field, events));
        }
        self.library.status = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(in crate::canvas) fn paste_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_way(Way::Paste, window, cx);
        let field = &self.library.entry.as_ref().unwrap().field.as_ref().unwrap().1;
        field.update(cx, |field, cx| field.set_value(text.to_string(), window, cx));
    }

    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One thing opens at a time.
        if self.library.is_busy() {
            return;
        }
        let Some(Entry { field: Some((way, field, _)), .. }) = &self.library.entry else { return };
        let (way, text) = (*way, field.read(cx).value());
        let from = Origin::Entry(text.clone());
        match way {
            Way::Ask => self.load("Starting canvas…", from, move |store, _| ingest::save(store, ingest::ask(&text)?), window, cx),
            Way::Link => self.load("Opening the page…", from, move |store, say| ingest::link::open(store, &text, say), window, cx),
            Way::Paste => self.load("Reading the text…", from, move |store, _| ingest::by_person(store, ingest::save(store, ingest::paste(&text)?)?), window, cx),
        }
    }

    /// What an empty canvas view offers.
    pub(super) fn blank(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let is_ready = self.setup.is_ready != Some(false);
        let (edge, bold, bar) = (theme.focus, theme.heading, theme.bar);
        let new = press("start-new", "New Canvas", theme)
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .rounded_full()
            .border_1()
            .border_color(theme.border)
            .bg(theme.bar)
            .shadow_md()
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |style| style.border_color(edge).text_color(bold).bg(bar))
            .when(!is_ready, |button| button.tooltip(controls::tip("Choose who answers before starting a canvas.")))
            .on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.new_canvas(window, cx)))
            .child(controls::icon("plus", 14., theme.dim))
            .child("New Canvas")
            .child(controls::key_hint("⌘N", 1., theme));
        let words = if is_ready { "Model settings" } else { "Choose who answers" };
        let setup = press("start-setup", words, theme)
            .px(px(16.))
            .py(px(10.))
            .rounded_full()
            .bg(theme.heading)
            .text_color(theme.card)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(bold.opacity(0.88)))
            .on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.open_setup(if is_ready { Purpose::Settings } else { Purpose::Setup }, None, window, cx)))
            .child(words);
        let middle = div().flex().flex_col().items_center().gap(px(12.)).font_family(".SystemUIFont").text_size(px(13.)).text_color(theme.text).child(new).child(setup).children(self.recent_files(theme, cx));
        div().absolute().inset_0().flex().items_center().justify_center().child(middle).into_any_element()
    }

    pub(super) fn entry(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entry = self.library.entry.as_ref()?;
        let (next, last) = (entry.focus.clone(), entry.focus.clone());
        let card = div()
            .id("entry")
            .role(gpui::Role::Dialog)
            .aria_label("Start a canvas")
            .key_context("Dialog")
            .track_focus(&entry.focus)
            .on_action(cx.listener(|canvas_view, _: &controls::Close, window, cx| canvas_view.close_entry(window, cx)))
            .on_action(move |_: &controls::Next, window, cx| controls::step_focus(&next, false, window, cx))
            .on_action(move |_: &controls::Last, window, cx| controls::step_focus(&last, true, window, cx))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .occlude()
            .w(px(520.))
            .flex()
            .flex_col()
            .gap(px(13.))
            .p(px(14.))
            .rounded(px(10.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.card)
            .shadow_xl()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .text_color(theme.text)
            .child(match &entry.field {
                None => self.ways(theme, cx),
                Some((way, field, _)) => self.way(*way, field, theme, window, cx),
            })
            .children(self.library.status.as_ref().map(|status| self.status(status, theme)));
        let layer = div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.))
            .bg(theme.scrim)
            .on_mouse_down(MouseButton::Left, cx.listener(|canvas_view, _, window, cx| {
                if !canvas_view.has_entry_text(cx) {
                    canvas_view.close_entry(window, cx);
                }
            }))
            .child(controls::enter("entry-in", div().child(card), px(2.), cx));
        Some(layer.into_any_element())
    }

    fn ways(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let way = |name: &'static str, title: &'static str, detail: &'static str| {
            let (edge, hover) = (theme.accent.opacity(0.5), theme.accent.opacity(0.07));
            let words = div().flex_1().min_w_0().child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(title)).child(div().text_size(px(12.)).text_color(theme.dim).child(detail));
            press(name, title, theme)
                .gap(px(10.))
                .px(px(11.))
                .py(px(10.))
                .rounded(px(10.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.bar)
                .hover(move |style| style.border_color(edge).bg(hover))
                .child(div().size(px(32.)).flex_none().flex().items_center().justify_center().rounded(px(8.)).bg(theme.accent.opacity(0.09)).child(controls::icon(name, 16., theme.accent)))
                .child(words)
                .child(div().text_color(theme.faint).text_size(px(14.)).child("→"))
        };
        let head = div().flex().items_center().gap(px(8.)).child(controls::icon("mark", 19., theme.heading)).child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child("Start a canvas"));
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(head.mb(px(7.)))
            .child(way("question", "Ask a question", "Begin with something you want to understand.").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.choose_way(Way::Ask, window, cx))))
            .child(way("file", "Open a document", "Bring in a PDF or Markdown file from your device.").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.choose_file(window, cx))))
            .child(way("paste", "Paste text or Markdown", "Start from your clipboard.").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.choose_way(Way::Paste, window, cx))))
            .child(way("link", "Open a link", "Start from an article, paper, or webpage.").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.choose_way(Way::Link, window, cx))))
    }

    fn way(&self, way: Way, field: &Entity<TextareaState>, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let [title, detail, _, go] = way.words();
        let back = quiet_as("all-ways", "All options", "← All options", theme).px(px(6.)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.open_entry(window, cx)));
        let is_busy = self.library.is_busy();
        let keys = if way == Way::Paste { "⌘↵" } else { "↵" };
        let go = primary("go", go, !is_busy, theme).gap(px(8.)).child(div().text_size(px(11.)).opacity(0.7).child(keys)).when(!is_busy, |button| button.on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.submit(window, cx))));
        let area = controls::text_area(field, theme, window, cx).rounded(px(10.)).px(px(13.)).py(px(11.));
        let area = if way == Way::Link { area.text_size(px(14.)) } else { area.font_family(WRITING_FONT.name()).text_size(px(17.)).line_height(px(25.)) };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().child(back))
            .child(div().child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(title)).child(div().mt(px(3.)).text_color(theme.dim).child(detail)))
            .child(area)
            .child(div().flex().justify_end().child(go))
    }
}

#[gpui::test]
fn all_options_keeps_the_words_for_every_choice(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = crate::canvas::tests::open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("One\nTwo", window, cx);
        canvas_view.new_canvas(window, cx);
        assert!(canvas_view.library.entry.as_ref().unwrap().field.is_some());
        for way in [Way::Link, Way::Ask, Way::Paste] {
            canvas_view.open_entry(window, cx);
            assert!(canvas_view.library.entry.as_ref().unwrap().field.is_none());
            assert!(canvas_view.has_entry_text(cx));
            canvas_view.choose_way(way, window, cx);
            assert_eq!(canvas_view.library.entry.as_ref().unwrap().field.as_ref().unwrap().1.read(cx).value().as_ref(), "One\nTwo");
        }
    });
}

#[gpui::test]
fn deleting_the_old_canvas_keeps_a_link_that_cannot_open(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = crate::canvas::tests::open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_entry(window, cx);
        canvas_view.choose_way(Way::Link, window, cx);
        let field = &canvas_view.library.entry.as_ref().unwrap().field.as_ref().unwrap().1;
        field.update(cx, |field, cx| field.set_value("bad link".to_string(), window, cx));
        canvas_view.submit(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, cx| {
        assert!(canvas_view.canvas.is_none());
        assert!(matches!(canvas_view.library.status, Some(Status::Failed(_))));
        assert_eq!(canvas_view.entry_text(cx), "bad link");
    });
}

#[gpui::test]
fn a_restored_form_stays_on_disk_until_its_canvas_opens(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = crate::canvas::tests::open(cx);
    crate::canvas::tests::give_file(&canvas_view, cx);
    let path = canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_entry(window, cx);
        canvas_view.paste_for_test("# First\n\nSecond", window, cx);
        canvas_view.keep_entry(cx);
        let path = canvas_view.library.entry.take().unwrap().saved.unwrap();
        canvas_view.restore_entry(path.clone(), window, cx);
        assert!(path.exists());
        assert_eq!(canvas_view.entry_text(cx), "# First\n\nSecond");
        assert_eq!(canvas_view.library.entry.as_ref().unwrap().field.as_ref().unwrap().0, Way::Paste);
        canvas_view.submit(window, cx);
        path
    });
    cx.run_until_parked();
    assert!(!path.exists());
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().title.clone()), "First");
}

#[gpui::test]
fn clicking_beside_a_form_keeps_its_text(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = crate::canvas::tests::open(cx);
    let path = canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_entry(window, cx);
        canvas_view.paste_for_test("Keep me", window, cx);
        canvas_view.keep_entry(cx);
        let path = canvas_view.library.entry.take().unwrap().saved.unwrap();
        canvas_view.restore_entry(path.clone(), window, cx);
        path
    });
    cx.run_until_parked();
    cx.simulate_mouse_down(gpui::point(px(10.), px(60.)), MouseButton::Left, gpui::Modifiers::none());
    assert_eq!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.entry_text(cx)), "Keep me");
    assert!(path.exists());
    cx.simulate_keystrokes("escape");
    assert!(!path.exists());
}
