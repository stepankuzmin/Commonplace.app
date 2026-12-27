//! Starting and switching documents, including on an empty canvas.
mod share;
use super::{
    Canvas,
    card::read_cards,
    taskbar::{button, icon, pill},
};
use crate::{hole::Hole, ingest, store::Store, theme::Theme};
use anyhow::{Result, ensure};
use gpui::{
    AnyElement, AppContext, Context, Div, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, MouseButton,
    ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled, Subscription, Task, Window, actions, div, prelude::FluentBuilder, px,
};
use gpui_base::input::{InputEditorStyle, InputEvent, Textarea, TextareaState};
use std::path::PathBuf;

actions!(library, [NewDocument, OpenFile, Dismiss]);

pub(super) fn keys() -> Vec<KeyBinding> {
    let mut keys = vec![KeyBinding::new("escape", Dismiss, Some("Library"))];
    for context in [Some("Canvas"), Some("Reader")] {
        keys.push(KeyBinding::new("n", NewDocument, context));
        keys.push(KeyBinding::new("cmd-n", NewDocument, context));
        keys.push(KeyBinding::new("cmd-o", OpenFile, context));
    }
    keys
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Start,
    Ask,
    Paste,
    Link,
    Share,
}

#[derive(Default)]
pub(super) struct Library {
    page: Option<Page>,
    focus: Option<FocusHandle>,
    field: Option<(Entity<TextareaState>, Subscription)>,
    loading: Option<Task<()>>,
    error: String,
}

impl Canvas {
    pub fn file_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.library.error = format!("{error:#}");
        cx.notify();
    }

    pub(super) fn dismiss_library(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.library.page = None;
        self.library.field = None;
        self.library.focus = None;
        self.library.error.clear();
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn show_page(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.library.error.clear();
        self.library.page = Some(page);
        let focus = cx.focus_handle();
        self.library.focus = Some(focus.clone());
        self.library.field = None;
        if matches!(page, Page::Start | Page::Share) {
            window.focus(&focus, cx);
        } else {
            let placeholder = if page == Page::Link {
                "https://…"
            } else if page == Page::Paste {
                "Paste text or Markdown here…"
            } else {
                "Ask anything…"
            };
            let field = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8).submit_on_enter(page != Page::Paste).placeholder(placeholder));
            let subscription = cx.subscribe_in(&field, window, move |canvas, _, event, window, cx| {
                if let InputEvent::PressEnter { shift: false, secondary, .. } = event {
                    if page != Page::Paste || *secondary {
                        canvas.submit_document(window, cx);
                    }
                }
            });
            window.focus(&field.focus_handle(cx), cx);
            self.library.field = Some((field, subscription));
        }
        cx.notify();
    }

    fn submit_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((field, _)) = &self.library.field else { return };
        let text = field.read(cx).value().to_string();
        if self.library.page == Some(Page::Link) {
            return self.load_document(move |store| ingest::link::open(store, &text), false, window, cx);
        }
        let ask = self.library.page == Some(Page::Ask);
        self.load_document(
            move |store| {
                let hole = if ask { question(&text)? } else { ingest::paste(&text)? };
                ingest::save(store, hole)
            },
            ask,
            window,
            cx,
        );
    }

    fn load_document(&mut self, read: impl FnOnce(&Store) -> Result<Hole> + Send + 'static, ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.loading.is_some() {
            return;
        }
        self.library.error.clear();
        let store = self.store.clone();
        let text_system = cx.text_system().clone();
        let loading = cx.background_spawn(async move {
            let hole = read(&store)?;
            let cards = read_cards(&hole, &text_system);
            Ok::<_, anyhow::Error>((hole, cards))
        });
        self.library.loading = Some(cx.spawn_in(window, async move |canvas, cx| {
            let result = loading.await;
            let _ = canvas.update_in(cx, |canvas, window, cx| {
                canvas.library.loading = None;
                match result {
                    Ok((hole, cards)) => {
                        let root = hole.root_id.clone();
                        let remember = canvas.store.set_preference("last-hole", Some(&hole.id));
                        canvas.show(hole, cards, window, cx);
                        if ask {
                            canvas.start_answer(&root, cx);
                        }
                        if let Err(error) = remember {
                            canvas.file_error(error, cx);
                        }
                    }
                    Err(error) => canvas.file_error(error, cx),
                }
            });
        }));
        cx.notify();
    }

    fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.load_document(move |store| ingest::open(store, &path), false, window, cx);
    }

    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |canvas, cx| {
            let result = chosen.await.map_err(anyhow::Error::from).and_then(|result| result);
            let _ = canvas.update_in(cx, |canvas, window, cx| match result {
                Ok(paths) => {
                    if let Some(path) = paths.and_then(|mut paths| paths.pop()) {
                        canvas.open_path(path, window, cx);
                    }
                }
                Err(error) => canvas.file_error(error, cx),
            });
        })
        .detach();
    }

    pub(super) fn library_events(&self, view: Div, cx: &mut Context<Self>) -> Div {
        view.on_drop(cx.listener(|canvas, paths: &ExternalPaths, window, cx| {
            if let Some(path) = paths.paths().first() {
                canvas.open_path(path.clone(), window, cx);
            }
        }))
        .on_action(cx.listener(|canvas, _: &NewDocument, window, cx| canvas.show_page(Page::Start, window, cx)))
        .on_action(cx.listener(|canvas, _: &OpenFile, window, cx| canvas.choose_file(window, cx)))
        .on_action(cx.listener(|canvas, _: &Dismiss, window, cx| canvas.dismiss_library(window, cx)))
    }

    pub(super) fn library_buttons(&self, cx: &mut Context<Self>) -> Div {
        let theme = *cx.global::<Theme>();
        pill(&theme)
            .when(self.hole.is_some(), |bar| {
                bar.child(
                    button("share", "Share", &theme)
                        .child(icon("share", &theme))
                        .on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Share, window, cx))),
                )
            })
            .child(
                button("new", "New Rabbithole (N)", &theme)
                    .child(icon("new", &theme))
                    .on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Start, window, cx))),
            )
            .child(
                button("open", "Open a document (⌘O)", &theme)
                    .child(icon("file", &theme))
                    .on_click(cx.listener(|canvas, _, window, cx| canvas.choose_file(window, cx))),
            )
    }

    pub(super) fn library_overlay(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.global::<Theme>();
        let mut layers = vec![];
        let center = div().absolute().size_full().flex().items_center().justify_center().text_color(theme.text).font_family(".SystemUIFont").text_size(px(14.));
        let panel = div()
            .w(px(408.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .rounded(px(18.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.bar)
            .p(px(22.))
            .shadow_lg()
            .occlude();
        let heading = |label: &'static str| div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).text_size(px(20.)).child(label);
        let choice = |name, label| {
            button(name, label, &theme).justify_start().h(px(42.)).px(px(12.)).bg(theme.card_head).gap(px(12.)).child(icon(name, &theme)).child(label)
        };
        if let Some(page) = self.library.page.or_else(|| self.hole.is_none().then_some(Page::Start)) {
            let center = center.when_some(self.library.focus.as_ref(), |v, focus| {
                v.track_focus(focus)
                    .key_context("Library")
                    .occlude()
                    .bg(theme.shadow)
                    .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.dismiss_library(window, cx)))
            });
            let panel = panel.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
            let panel = if page == Page::Share {
                self.share_options(panel.child(heading("Share")), cx)
            } else if let Some((field, _)) = &self.library.field {
                let paste = page == Page::Paste;
                field.update(cx, |field, _| {
                    field.set_editor_style(InputEditorStyle {
                        foreground: theme.text,
                        muted_foreground: theme.faint,
                        selection: theme.highlight_strong,
                        caret: theme.heading,
                        ..Default::default()
                    })
                });
                panel
                    .child(
                        button("options", "All options", &theme)
                            .justify_start()
                            .child("All options")
                            .on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Start, window, cx))),
                    )
                    .child(heading(if page == Page::Link {
                        "Open a link"
                    } else if paste {
                        "Paste text or Markdown"
                    } else {
                        "Ask a question"
                    }))
                    .child(
                        div().bg(theme.card).rounded(px(8.)).border_1().border_color(theme.focus).p(px(12.)).line_height(px(20.)).child(Textarea::new(field)),
                    )
                    .child(
                        button("submit", "Open in Rabbithole", &theme)
                            .h(px(36.))
                            .bg(theme.highlight)
                            .child(if page == Page::Link {
                                "Open in Rabbithole  ↵"
                            } else if paste {
                                "Open in Rabbithole  ⌘↵"
                            } else {
                                "Start exploring  ↵"
                            })
                            .on_click(cx.listener(|canvas, _, window, cx| canvas.submit_document(window, cx))),
                    )
            } else {
                panel
                    .child(heading("Enter a Rabbithole"))
                    .child(choice("question", "Ask a question").on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Ask, window, cx))))
                    .child(choice("file-text", "Open a document").on_click(cx.listener(|canvas, _, window, cx| canvas.choose_file(window, cx))))
                    .child(choice("link", "Open a link").on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Link, window, cx))))
                    .child(choice("paste", "Paste text or Markdown").on_click(cx.listener(|canvas, _, window, cx| canvas.show_page(Page::Paste, window, cx))))
            };
            layers.push(center.child(panel).into_any_element());
        }
        let busy = self.library.loading.is_some();
        if busy || !self.library.error.is_empty() {
            let text = if busy { "Opening…".to_string() } else { self.library.error.clone() };
            layers.push(
                pill(&theme)
                    .absolute()
                    .bottom(px(18.))
                    .left(px(18.))
                    .max_w(px(560.))
                    .text_size(px(13.))
                    .text_color(theme.text)
                    .child(text)
                    .when(!busy, |v| {
                        v.child(button("dismiss-error", "Dismiss", &theme).child(icon("close", &theme)).on_click(cx.listener(|canvas, _, _, cx| {
                            canvas.library.error.clear();
                            cx.notify();
                        })))
                    })
                    .into_any_element(),
            );
        }
        layers
    }
}
#[test]
fn first_question_is_pending_until_the_answer_arrives() {
    let hole = question("  How does this work?\n").unwrap();
    let node = hole.node(&hole.root_id).unwrap();
    assert!(node.is_pending);
    assert_eq!(node.origin["web_root_question"], "How does this work?");
    assert_eq!(hole.title, "How does this work?");
    assert!(question("  ").is_err());
}

fn question(value: &str) -> Result<Hole> {
    let value = value.trim();
    ensure!(!value.is_empty(), "Ask a question first.");
    let mut hole = Hole::new(&crate::hole::shorten(value, 80), "", None);
    let node = std::sync::Arc::make_mut(&mut hole.nodes[&hole.root_id]);
    node.is_pending = true;
    node.origin = serde_json::json!({ "web_root_question": value });
    Ok(hole)
}
