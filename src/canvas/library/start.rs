//! The empty canvas, and the dialog in which a Rabbithole begins.

use super::{Canvas, Status};
use crate::{
    controls::{self, press, primary, quiet_as},
    ingest,
    settings,
    settings_sheet::Purpose,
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
            Way::Paste => ["Paste text or Markdown", "Paste anything you want to explore. We'll keep the Markdown intact.", "Paste text or Markdown here…", "Open in Rabbithole"],
            Way::Link => ["Open a link", "Paste a link to an article, paper, or webpage. arXiv works especially well.", "https://…", "Open in Rabbithole"],
        }
    }
}

pub(super) struct Entry {
    focus: FocusHandle,
    /// The way that the person has chosen, with its field.
    field: Option<(Way, Entity<TextareaState>, Subscription)>,
    /// Whether a model writes pasted text again with a better structure.
    improves: bool,
}

/// An address and nothing else.
fn is_address(text: &str) -> bool {
    !text.contains(char::is_whitespace) && url::Url::parse(text).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
}

impl Canvas {
    pub(super) fn open_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_open() {
            self.close_settings(window, cx);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.library.entry = Some(Entry { focus, field: None, improves: false });
        if self.library.loading.is_none() {
            self.library.status = None;
        }
        cx.notify();
    }

    pub(in crate::canvas) fn close_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.entry.take().is_some() {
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
        let events = cx.subscribe_in(&field, window, move |canvas, _, event, window, cx| {
            if let InputEvent::PressEnter { shift: false, secondary } = event
                && (way != Way::Paste || *secondary)
            {
                canvas.submit(window, cx);
            }
        });
        window.focus(&field.focus_handle(cx), cx);
        if let Some(entry) = &mut self.library.entry {
            entry.field = Some((way, field, events));
        }
        self.library.status = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn paste_for_test(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_way(Way::Paste, window, cx);
        let field = &self.library.entry.as_ref().unwrap().field.as_ref().unwrap().1;
        field.update(cx, |field, cx| field.set_value(text.to_string(), window, cx));
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // One thing opens at a time.
        if matches!(self.library.status, Some(Status::Busy(_))) {
            return;
        }
        let Some(Entry { field: Some((way, field, _)), improves, .. }) = &self.library.entry else { return };
        let (way, improves, text) = (*way, *improves, field.read(cx).value().to_string());
        match way {
            Way::Ask if is_address(text.trim()) => self.load("Fetching the page…", move |store, say| ingest::link::open(store, &text, say), window, cx),
            Way::Ask => self.load("Starting Rabbithole…", move |store, _| ingest::save(store, ingest::ask(&text)?), window, cx),
            Way::Link => self.load("Fetching the page…", move |store, say| ingest::link::open(store, &text, say), window, cx),
            Way::Paste => {
                let import = move |store: &crate::store::Store, say: &dyn Fn(String)| {
                    let hole = if improves {
                        let settings = store.clone();
                        ingest::improve(move || settings::provider(&settings), &text, say)?
                    } else {
                        ingest::paste(&text)?
                    };
                    ingest::save(store, hole)
                };
                self.load("Reading the text…", import, window, cx);
            }
        }
    }

    /// What an empty canvas offers.
    pub(super) fn blank(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let is_ready = self.setup.is_ready != Some(false);
        let (edge, bold, bar) = (theme.focus, theme.heading, theme.bar);
        let new = press("start-new", "New Rabbithole", theme)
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
            .when(!is_ready, |button| button.tooltip(controls::tip("Set up AI before starting a Rabbithole.")))
            .on_click(cx.listener(|canvas, _, window, cx| canvas.new_document(window, cx)))
            .child(controls::icon("plus", 14., theme.dim))
            .child("New Rabbithole")
            .child(controls::key_hint("N", theme));
        let words = if is_ready { "Model settings" } else { "Set up AI" };
        let setup = press("start-setup", words, theme)
            .px(px(16.))
            .py(px(10.))
            .rounded_full()
            .bg(theme.heading)
            .text_color(theme.card)
            .font_weight(FontWeight::SEMIBOLD)
            .hover(move |style| style.bg(bold.opacity(0.88)))
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.open_setup(if is_ready { Purpose::Settings } else { Purpose::Setup }, None, window, cx)))
            .child(words);
        let left = if self.library.rail.is_open { px(240.) } else { px(0.) };
        let middle = div().flex().flex_col().items_center().gap(px(12.)).font_family(".SystemUIFont").text_size(px(13.)).text_color(theme.text).child(new).child(setup);
        div().absolute().top_0().bottom_0().right_0().left(left).flex().items_center().justify_center().child(middle).into_any_element()
    }

    pub(super) fn entry(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let entry = self.library.entry.as_ref()?;
        let (next, last) = (entry.focus.clone(), entry.focus.clone());
        let card = div()
            .id("entry")
            .role(gpui::Role::Dialog)
            .aria_label("Enter a Rabbithole")
            .key_context("Dialog")
            .track_focus(&entry.focus)
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_entry(window, cx)))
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
            .border_color(theme.focus)
            .bg(theme.card)
            .shadow_xl()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .text_color(theme.text)
            .child(match &entry.field {
                None => self.ways(theme, cx),
                Some((way, field, _)) => self.way(*way, field, entry.improves, theme, window, cx),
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
            .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_entry(window, cx)))
            .child(controls::enter("entry-in", div().child(card), px(2.), cx));
        Some(layer.into_any_element())
    }

    fn ways(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let way = |name: &'static str, title: &'static str, detail: &'static str| {
            let (edge, hover) = (theme.accent.opacity(0.5), theme.accent.opacity(0.07));
            let words = div().flex_1().min_w_0().child(div().font_weight(FontWeight::BOLD).text_color(theme.heading).child(title)).child(div().text_size(px(12.)).text_color(theme.dim).child(detail));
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
                .child(div().text_color(theme.faint).child("›"))
        };
        let head = div().flex().items_center().gap(px(8.)).child(controls::icon("bunny", 19., theme.heading)).child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(theme.heading).child("Enter a Rabbithole"));
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(head.mb(px(7.)))
            .child(way("question", "Ask a question", "Begin with something you want to understand.").on_click(cx.listener(|canvas, _, window, cx| canvas.choose_way(Way::Ask, window, cx))))
            .child(way("file", "Open a document", "Bring in a PDF or Markdown file from your device.").on_click(cx.listener(|canvas, _, window, cx| canvas.choose_file(window, cx))))
            .child(way("paste", "Paste text or Markdown", "Start from your clipboard.").on_click(cx.listener(|canvas, _, window, cx| canvas.choose_way(Way::Paste, window, cx))))
            .child(way("link", "Open a link", "Start from an article, paper, or webpage.").on_click(cx.listener(|canvas, _, window, cx| canvas.choose_way(Way::Link, window, cx))))
    }

    fn way(&self, way: Way, field: &Entity<TextareaState>, improves: bool, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let [title, detail, _, go] = way.words();
        let back = quiet_as("all-ways", "All options", "‹ All options", theme).px(px(6.)).on_click(cx.listener(|canvas, _, window, cx| canvas.open_entry(window, cx)));
        let is_busy = matches!(self.library.status, Some(Status::Busy(_)));
        let improve = (way == Way::Paste).then(|| {
            let toggle = controls::switch("improve", "Improve the structure with the model", improves, theme).on_click(cx.listener(|canvas, _, _, cx| {
                if let Some(entry) = &mut canvas.library.entry {
                    entry.improves = !entry.improves;
                }
                cx.notify();
            }));
            div().flex().items_center().gap(px(8.)).child(toggle).child(div().text_size(px(12.)).text_color(theme.dim).child("Improve the structure with the model"))
        });
        let keys = if way == Way::Paste { "⌘↵" } else { "↵" };
        let go = primary("go", go, !is_busy, theme).gap(px(8.)).child(div().text_size(px(11.)).opacity(0.7).child(keys)).when(!is_busy, |button| button.on_click(cx.listener(|canvas, _, window, cx| canvas.submit(window, cx))));
        let area = controls::text_area(field, theme, window, cx).rounded(px(10.)).px(px(13.)).py(px(11.));
        let area = if way == Way::Link { area.text_size(px(14.)) } else { area.font_family("Charter").text_size(px(17.)).line_height(px(25.)) };
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(div().flex().child(back))
            .child(div().child(div().text_size(px(17.)).font_weight(FontWeight::BOLD).text_color(theme.heading).child(title)).child(div().mt(px(3.)).text_color(theme.dim).child(detail)))
            .child(area)
            .child(div().flex().items_center().children(improve).child(div().flex_1()).child(go))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_address_is_opened_instead_of_asked() {
        assert!(is_address("https://example.org/a?b=c") && is_address("http://example.org"));
        for text in ["example.org", "What is https://example.org?", "why", "ftp://example.org"] {
            assert!(!is_address(text), "{text}");
        }
    }
}
