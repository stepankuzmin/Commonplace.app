//! Every way to get a book on the canvas: from the list, from a file, from the web or from a question.

mod recent;
mod start;
#[cfg(test)]
mod tests;

use super::{
    Canvas,
    card::read_cards,
    setup::After,
    taskbar::{button, icon},
};
use crate::{window, book::Book, ingest, settings_sheet::Purpose, store::Store, theme::Theme};
pub(super) use recent::ago;
use anyhow::{Context as _, Result};
use futures::StreamExt;
use gpui::{
    AnyElement, AppContext, Context, Div, ExternalPaths, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled, Task, Window, actions,
    div, px,
};
use std::path::PathBuf;

actions!(library, [NewDocument, OpenFile]);

/// The book that was open last, by its id.
pub const LAST: &str = "last-book";
/// The one that is being opened now. It is still there at the next start if opening it ended the app.
const OPENING: &str = "opening-book";
/// After this long nothing of a book is new any more, not even an image from the web.
pub(super) const SETTLED: std::time::Duration = std::time::Duration::from_secs(10);

/// The menus of the taskbar.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Menu {
    Project,
    Share,
}

/// What the app says while it opens something, and why it could not.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    Busy(String),
    Failed(String),
}

impl Library {
    /// Whether the dialog that starts a book is open.
    pub(super) fn has_entry(&self) -> bool {
        self.entry.is_some()
    }
}

#[derive(Default)]
pub(super) struct Library {
    entry: Option<start::Entry>,
    status: Option<Status>,
    loading: Option<Task<()>>,
}

impl Library {
    /// Forgets what was being opened, because something is open now.
    pub fn end(&mut self) {
        (self.status, self.loading) = (None, None);
    }
}

/// The book to open at the start: the last one, or the one that changed last.
pub fn first(store: &Store) -> Option<String> {
    let last = store.preferences().get(LAST).and_then(|id| id.as_str()).map(str::to_string);
    last.filter(|id| store.exists(id)).or_else(|| store.list().into_iter().next().map(|summary| summary.id))
}

pub fn note_opening(store: &Store, id: &str) -> Result<()> {
    store.set_preference(OPENING, Some(id))?;
    store.set_preference(LAST, Some(id))
}

pub fn note_opened(store: &Store, id: &str) {
    if has_ended_app(store, id) {
        let _ = store.set_preference(OPENING, None);
    }
}

/// Whether the app ended the last time while it opened this one. At the start nothing else is being opened.
pub fn has_ended_app(store: &Store, id: &str) -> bool {
    store.preferences().get(OPENING).is_some_and(|opening| opening == id)
}

pub fn open_saved(store: &Store, id: &str) -> Result<Book> {
    let mut book = store.load(id)?.context("That book no longer exists.")?;
    // The app may have ended in the middle of an answer.
    book.give_up_unfinished();
    Ok(book)
}

impl Canvas {
    /// Says why something could not be opened: in the dialog if it is there, and below the canvas otherwise.
    pub fn file_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.library.status = Some(Status::Failed(format!("{error:#}")));
        cx.notify();
    }

    /// Says where the books of the old library are now.
    pub fn say_moved(&mut self, moved: Result<(usize, Vec<String>)>, folder: PathBuf, cx: &mut Context<Self>) {
        self.look_for_recent(cx);
        let (count, problems) = match moved {
            Ok(moved) => moved,
            Err(error) => return self.show_toast(format!("The books could not be moved. {error:#}"), cx),
        };
        let mut words = format!("Saved {count} {} in {}.", if count == 1 { "book" } else { "books" }, folder.file_name().unwrap_or_default().to_string_lossy());
        if let Some(first) = problems.first() {
            words += &format!(" {} could not be saved: {first}", problems.len());
        }
        self.show_toast_with(words, "Show in Finder", move |_, _, cx| cx.reveal_path(&folder), cx);
    }

    /// Says that the last change is not on the disk.
    pub fn say_unsaved(&mut self, error: &str, cx: &mut Context<Self>) {
        self.show_toast(format!("Your last change is not saved yet. {error}"), cx);
    }

    /// Starts another book, or first the setup without which nobody could answer in it.
    pub fn new_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.is_ready == Some(true) {
            return self.open_entry(window, cx);
        }
        let store = self.store.clone();
        let look = cx.background_spawn(async move { crate::settings::is_ready(&store) });
        cx.spawn_in(window, async move |canvas, cx| {
            let is_ready = look.await;
            let _ = canvas.update_in(cx, |canvas, window, cx| {
                canvas.setup.is_ready = Some(is_ready);
                if is_ready { canvas.open_entry(window, cx) } else { canvas.open_setup(Purpose::Setup, Some(After::New), window, cx) }
            });
        })
        .detach();
    }

    /// Reads a book on another thread and shows it. `read` may say what it is doing. `may_ask` sends a first question that has no answer.
    /// The book that is open must be safe before.
    fn load(&mut self, busy: &'static str, may_ask: bool, read: impl FnOnce(&Store, &dyn Fn(String)) -> Result<Book> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let settled = self.let_go(window, cx);
        cx.spawn_in(window, async move |canvas, cx| {
            if settled.await {
                let _ = canvas.update_in(cx, |canvas, window, cx| canvas.load_now(busy, may_ask, read, window, cx));
            }
        })
        .detach();
    }

    fn load_now(&mut self, busy: &str, may_ask: bool, read: impl FnOnce(&Store, &dyn Fn(String)) -> Result<Book> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        // The one that is open may be the one to read, so its last change goes to the disk first.
        self.save();
        self.library.status = Some(Status::Busy(busy.to_string()));
        let (store, saver, text_system) = (self.store.clone(), self.saver.clone(), cx.text_system().clone());
        let (sender, mut said) = futures::channel::mpsc::unbounded();
        let work = cx.background_spawn(async move {
            saver.flush();
            let book = read(&store, &move |words| drop(sender.unbounded_send(words)))?;
            note_opening(&store, &book.id)?;
            let cards = read_cards(&book, &text_system);
            anyhow::Ok((book, cards))
        });
        self.library.loading = Some(cx.spawn_in(window, async move |canvas, cx| {
            while let Some(words) = said.next().await {
                let _ = canvas.update(cx, |canvas, cx| {
                    canvas.library.status = Some(Status::Busy(words));
                    cx.notify();
                });
            }
            let result = work.await;
            let _ = canvas.update_in(cx, |canvas, window, cx| match result {
                Ok((book, cards)) => {
                    let root = book.root_id.clone();
                    let asks = may_ask && book.node(&root).is_some_and(|node| node.is_pending && node.origin["web_root_question"].is_string());
                    canvas.show(book, cards, window, cx);
                    if asks {
                        canvas.start_answer(&root, cx);
                    }
                }
                Err(error) => canvas.file_error(error, cx),
            });
        }));
        cx.notify();
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // A file that is open already is not read again, because the window may have newer changes.
        if let Some(id) = self.store.book_at(&path)
            && (self.has_book(&id) || window::showing(&id, cx).is_some())
        {
            self.close_entry(window, cx);
            return self.open_from_library(&id, window, cx);
        }
        // A file from elsewhere has the questions of someone else.
        self.load("Opening the file…", false, move |store, say| ingest::open(store, &path, say), window, cx);
    }

    pub(super) fn open_from_library(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Two windows with one book would overwrite each other's changes.
        if let Some(other) = window::showing(id, cx) {
            let _ = other.update(cx, |_, window, _| window.activate_window());
        } else if !self.has_book(id) {
            let id = id.to_string();
            self.load("Opening…", true, move |store, _| open_saved(store, &id), window, cx);
        }
    }

    pub fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// Empties the canvas, for example after the open book was deleted.
    pub(super) fn show_nothing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave(window, cx);
        self.release_book(cx);
        self.cards.clear();
        self.order.clear();
        self.pins.clear();
        self.link_cards();
        self.current.clear();
        self.close_reader(window, cx);
        self.setup.is_ready = None;
        cx.notify();
    }

    pub(super) fn library_events(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let mark = cx.global::<Theme>().accent;
        view.drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(mark)).on_drop(cx.listener(|canvas, paths: &ExternalPaths, window, cx| {
            if let Some(path) = paths.paths().first() {
                canvas.open_path(path.clone(), window, cx);
            }
        }))
        .on_action(cx.listener(|canvas, _: &NewDocument, window, cx| canvas.new_document(window, cx)))
        .on_action(cx.listener(|canvas, _: &OpenFile, window, cx| canvas.choose_file(window, cx)))
    }

    pub(super) fn new_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.global::<Theme>();
        let new = button("new", "New Book · ⌘N", &theme).child(icon("new", &theme)).on_click(cx.listener(|canvas, _, window, cx| canvas.new_document(window, cx)));
        new.into_any_element()
    }

    pub(super) fn library_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.global::<Theme>();
        let mut layers = vec![];
        if self.book.is_none() && self.library.loading.is_none() && self.library.entry.is_none() {
            if self.setup.is_ready.is_none() {
                self.look_if_ready(cx);
            }
            layers.push(self.blank(&theme, cx));
        }
        layers.extend(self.entry(&theme, window, cx));
        if self.library.entry.is_none()
            && let Some(status) = self.library.status.clone()
        {
            let close = matches!(status, Status::Failed(_)).then(|| {
                button("dismiss-status", "Dismiss", &theme).child(icon("close", &theme)).on_click(cx.listener(|canvas, _, _, cx| {
                    canvas.library.status = None;
                    cx.notify();
                }))
            });
            let words = self.status(&status, &theme).max_w(px(560.)).shadow_md().occlude().flex().items_center().gap(px(10.)).children(close);
            layers.push(div().absolute().bottom(px(18.)).left(px(18.)).child(words).into_any_element());
        }
        layers
    }

    fn status(&self, status: &Status, theme: &Theme) -> Div {
        let (words, edge, background) = match status {
            Status::Busy(words) => (words, theme.accent.opacity(0.45), theme.bar),
            Status::Failed(words) => (words, theme.warn, theme.card.blend(theme.warn.opacity(0.1))),
        };
        div().rounded(px(6.)).border_1().border_color(edge).bg(background).px(px(11.)).py(px(9.)).font_family(".SystemUIFont").text_size(px(13.)).text_color(theme.text).child(div().min_w_0().child(words.clone()))
    }
}
