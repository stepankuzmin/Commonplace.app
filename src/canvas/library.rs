//! Every way to get a canvas in the canvas view: from a file, from the web or from a question.

mod recent;
mod start;
#[cfg(test)]
mod tests;

use super::{
    CanvasView,
    card::read_cards,
    setup::After,
    taskbar::{button, icon},
};
use crate::{window, book::Canvas, ingest, settings_sheet::Purpose, store::{LAST, Store}, theme::Theme};
pub(super) use recent::ago;
use anyhow::{Result, bail, ensure};
use futures::StreamExt;
use gpui::{
    AnyElement, AppContext, Context, Div, ExternalPaths, InteractiveElement, IntoElement, ParentElement, PathPromptOptions, StatefulInteractiveElement, Styled, Task, Window, actions,
    div, px,
};
use std::{path::PathBuf, sync::Arc};

actions!(library, [NewCanvas, OpenFile]);

/// The one that is being opened now. It is still there at the next start if opening it ended the app.
pub(crate) const OPENING: &str = "opening-book";
/// After this long nothing of a canvas is new any more, not even an image from the web.
pub(super) const SETTLED: std::time::Duration = std::time::Duration::from_secs(10);

#[derive(PartialEq)]
enum Origin {
    Entry(gpui::SharedString),
    File,
    /// A file that another app changed, in place of this version of it. The person agreed that the version goes away.
    Changed(Box<Canvas>),
    /// A canvas that the app knows already.
    Known,
}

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
    /// Whether the dialog that starts a canvas is open.
    pub(super) fn has_entry(&self) -> bool {
        self.entry.is_some()
    }
}

#[derive(Default)]
pub(super) struct Library {
    entry: Option<start::Entry>,
    status: Option<Status>,
    /// What is being opened. The reading looks at the second part to see whether it is still wanted.
    loading: Option<(Task<()>, Arc<()>)>,
}

impl Library {
    pub(super) fn is_busy(&self) -> bool {
        matches!(self.status, Some(Status::Busy(_)))
    }

    /// Forgets what was being opened, because something is open now.
    pub fn end(&mut self) {
        (self.status, self.loading) = (None, None);
    }
}

/// The canvas to open at the start: the last one, or the one that changed last.
pub fn first(store: &Store) -> Option<String> {
    let last = store.preferences().get(LAST).and_then(|id| id.as_str()).map(str::to_string);
    last.filter(|id| store.exists(id)).or_else(|| store.list().into_iter().next().map(|summary| summary.id))
}

/// A canvas that was just made and that no window has taken yet. If none does, it is forgotten, because without a file it would come back at the next start.
pub struct Made(Option<(Store, String)>);

impl Made {
    pub fn new(store: &Store, canvas: &Canvas) -> Made {
        Made(Some((store.clone(), canvas.id.clone())))
    }

    pub fn keep(mut self) {
        self.0 = None;
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        let Some((store, id)) = self.0.take() else { return };
        note_opened(&store, &id);
        if store.file_of(&id).is_none() {
            let _ = store.delete(&id);
        }
    }
}

pub fn note_opening(store: &Store, id: &str) -> Result<()> {
    store.set_preference(OPENING, Some(id))?;
    store.set_preference(LAST, Some(id))
}

pub fn note_opened(store: &Store, id: &str) {
    if store.preferences().get(OPENING).is_some_and(|opening| opening == id) {
        let _ = store.set_preference(OPENING, None);
    }
}

pub fn open_saved(store: &Store, id: &str) -> Result<Canvas> {
    let _turn = store.turn_soon();
    let file = store.file_of(id).filter(|file| file.exists());
    let mut canvas = match (store.load(id)?, file) {
        (Some(canvas), _) => canvas,
        // Another canvas took its place. The person chose the file, whatever is in it.
        (None, Some(file)) => store.open_file(&file)?,
        (None, None) => bail!("That canvas no longer exists."),
    };
    // The app may have ended in the middle of an answer.
    canvas.give_up_unfinished();
    Ok(canvas)
}

impl CanvasView {
    /// Says why something could not be opened: in the dialog if it is there, and below the canvas view otherwise.
    pub fn file_error(&mut self, error: anyhow::Error, cx: &mut Context<Self>) {
        self.library.status = Some(Status::Failed(format!("{error:#}")));
        cx.notify();
    }

    /// Says that the last change is not on the disk.
    pub fn say_unsaved(&mut self, error: &str, cx: &mut Context<Self>) {
        self.show_toast(format!("Your last change is not saved yet. {error}"), cx);
    }

    /// Starts another canvas, or first the setup without which nobody could answer in it.
    pub fn new_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library.has_entry() {
            self.dismiss_panels(window, cx);
            return self.focus_entry(window, cx);
        }
        if self.setup.is_ready == Some(true) {
            return self.open_entry(window, cx);
        }
        let store = self.store.clone();
        let look = cx.background_spawn(async move { crate::settings::is_ready(&store) });
        cx.spawn_in(window, async move |canvas_view, cx| {
            let is_ready = look.await;
            let _ = canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.setup.is_ready = Some(is_ready);
                if is_ready { canvas_view.open_entry(window, cx) } else { canvas_view.open_setup(Purpose::Setup, Some(After::New), window, cx) }
            });
        })
        .detach();
    }

    /// Reads a canvas on another thread and shows it. `read` may say what it is doing.
    /// The canvas that is open must be safe before.
    fn load(&mut self, busy: &'static str, from: Origin, read: impl FnOnce(&Store, &dyn Fn(String)) -> Result<Canvas> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let settled = self.can_replace(&from, window, cx);
        cx.spawn_in(window, async move |canvas_view, cx| {
            if settled.await {
                let _ = canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.load_now(busy, from, read, window, cx));
            }
        })
        .detach();
    }

    /// The submitted form stays until its canvas arrives. Everything else must be safe to leave.
    fn can_replace(&mut self, from: &Origin, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        match from {
            Origin::Entry(sent) if *sent == self.entry_text(cx) => self.let_go_of_canvas(window, cx),
            Origin::Changed(seen) if !self.has_entry_text(cx) && self.keep_all_text(window, cx) && self.has_same_words(seen) => Task::ready(true),
            _ => self.let_go(window, cx),
        }
    }

    /// Whether nothing but the place of the person has changed since then.
    fn has_same_words(&self, seen: &Canvas) -> bool {
        let mut seen = seen.clone();
        self.canvas.as_ref().is_some_and(|canvas| {
            seen.view_state = canvas.view_state.clone();
            *canvas == seen
        })
    }

    fn load_now(&mut self, busy: &str, from: Origin, read: impl FnOnce(&Store, &dyn Fn(String)) -> Result<Canvas> + Send + 'static, window: &mut Window, cx: &mut Context<Self>) {
        // The one that is open may be the one to read, so its last change goes to the disk first.
        self.save();
        self.library.status = Some(Status::Busy(busy.to_string()));
        let (store, saver, text_system) = (super::agent::store_for_opening(&self.store, cx), self.saver.clone(), cx.text_system().clone());
        let (sender, mut said) = futures::channel::mpsc::unbounded();
        let loads = self.loads.clone();
        let (is_new, wanted) = (from != Origin::Known, Arc::new(()));
        let is_wanted = Arc::downgrade(&wanted);
        let work = cx.background_spawn(async move {
            saver.flush();
            let canvas = read(&store, &move |words| drop(sender.unbounded_send(words)))?;
            let made = is_new.then(|| Made::new(&store, &canvas));
            ensure!(is_wanted.strong_count() > 0, "Something else was opened.");
            note_opening(&store, &canvas.id)?;
            let cards = read_cards(&canvas, &loads, &text_system);
            anyhow::Ok((canvas, cards, made))
        });
        let loading = cx.spawn_in(window, async move |canvas_view, cx| {
            while let Some(words) = said.next().await {
                let _ = canvas_view.update(cx, |canvas_view, cx| {
                    canvas_view.library.status = Some(Status::Busy(words));
                    cx.notify();
                });
            }
            let result = work.await;
            // Nothing may come between the last question to the person and the canvas, so the window waits for an agent before.
            let Ok(store) = canvas_view.read_with(cx, |canvas_view, _| canvas_view.store.clone()) else { return };
            let is_quiet = cx.background_spawn(async move { store.turn_soon().is_some() }).await;
            // A save may have failed or someone may have written more during the read.
            if let Ok((canvas, ..)) = &result {
                let Ok(answer) = canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.can_replace(&from, window, cx)) else { return };
                if !answer.await {
                    let _ = canvas_view.update(cx, |canvas_view, cx| {
                        note_opened(&canvas_view.store, &canvas.id);
                        canvas_view.library.end();
                        cx.notify();
                    });
                    return;
                }
            }
            let _ = canvas_view.update_in(cx, |canvas_view, window, cx| match result {
                Ok((canvas, cards, made)) => {
                    // An agent that has heard that nobody has this canvas may still be writing. It is done by now, unless it has just begun.
                    let turn = canvas_view.store.turn_now();
                    made.into_iter().for_each(Made::keep);
                    if window::activate_canvas(&canvas.id, cx) {
                        canvas_view.library.end();
                        cx.notify();
                        return;
                    }
                    // The main thread never waits for an agent, because the agent may wait for the main thread. One that hangs keeps nobody from the canvas.
                    if !canvas_view.store.is_current(&canvas) || is_quiet && turn.is_none() {
                        return canvas_view.reload(canvas.id, from, window, cx);
                    }
                    let root = canvas.root_id.clone();
                    // Only a question that the person has just sent. A file can have the one of someone else.
                    let asks = matches!(from, Origin::Entry(_)) && canvas.document(&root).is_some_and(|document| document.is_pending && document.origin["web_root_question"].is_string());
                    if matches!(from, Origin::Changed(_)) {
                        canvas_view.discard_canvas(window, cx);
                    }
                    canvas_view.show(canvas, cards, window, cx);
                    if asks {
                        canvas_view.start_answer(&root, cx);
                    }
                }
                Err(error) => canvas_view.file_error(error, cx),
            });
        });
        self.library.loading = Some((loading, wanted));
        cx.notify();
    }

    /// Read the saved canvas again without repeating an import or sending a second question.
    fn reload(&mut self, id: String, from: Origin, window: &mut Window, cx: &mut Context<Self>) {
        self.load_now("Opening…", from, move |store, _| open_saved(store, &id), window, cx);
    }

    pub fn open_path(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // A file that is open already is not read again, because the window may have newer changes.
        if let Some(id) = self.store.canvas_at(&path)
            && (self.has_canvas(&id) || window::showing(&id, cx).is_some())
        {
            if !self.has_entry_text(cx) {
                self.close_entry(window, cx);
            }
            if !self.store.is_changed_elsewhere(&id) {
                return self.open_known(&id, window, cx);
            }
            if self.has_canvas(&id) {
                return self.offer_new_version(path, window, cx);
            }
            if let Some(other) = window::showing(&id, cx) {
                let _ = other.update(cx, |canvas_view, window, cx| {
                    window.activate_window();
                    canvas_view.offer_new_version(path, window, cx);
                });
            }
            return;
        }
        // A file from elsewhere has the questions of someone else.
        self.load("Opening the file…", Origin::File, move |store, say| ingest::open(store, &path, say), window, cx);
    }

    /// Reads a file again that another app changed while it was open here.
    pub(super) fn show_new_version(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keep_all_text(window, cx) {
            return;
        }
        self.save();
        let Some(seen) = self.canvas.clone() else { return };
        // The version here keeps its own id until it goes away, so that nothing of it gets into the changed file.
        let id = seen.id.clone();
        self.load("Opening the file…", Origin::Changed(Box::new(seen)), move |store, say| ingest::open(&store.keeping(vec![id]), &path, say), window, cx);
    }

    /// Only the person can retry a canvas that ended the app while it was opening.
    pub fn offer_reopen(&mut self, id: String, cx: &mut Context<Self>) {
        self.show_toast_with("Commonplace quit while opening this canvas. It was skipped this time.", "Open Again", move |canvas_view, window, cx| canvas_view.open_known(&id, window, cx), cx);
    }

    pub(super) fn open_known(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // Two windows with one canvas would overwrite each other's changes.
        if !self.has_canvas(id) && !window::activate_canvas(id, cx) {
            let id = id.to_string();
            self.load("Opening…", Origin::Known, move |store, _| open_saved(store, &id), window, cx);
        }
    }

    pub fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open".into()) });
        cx.spawn_in(window, async move |canvas_view, cx| {
            let result = chosen.await.map_err(anyhow::Error::from).and_then(|result| result);
            let _ = canvas_view.update_in(cx, |canvas_view, window, cx| match result {
                Ok(paths) => {
                    if let Some(path) = paths.and_then(|mut paths| paths.pop()) {
                        canvas_view.open_path(path, window, cx);
                    }
                }
                Err(error) => canvas_view.file_error(error, cx),
            });
        })
        .detach();
    }

    /// Empties the canvas view, for example after the open canvas was deleted.
    pub(super) fn show_nothing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.leave(window, cx) {
            return;
        }
        self.release_canvas(cx);
        self.cards.clear();
        self.order.clear();
        self.pins.clear();
        self.link_cards();
        self.current.clear();
        self.close_reader(window, cx);
        self.focus_entry(window, cx);
        self.setup.is_ready = None;
        cx.notify();
    }

    pub(super) fn library_events(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let mark = cx.global::<Theme>().accent;
        view.drag_over::<ExternalPaths>(move |style, _, _, _| style.border_2().border_color(mark)).on_drop(cx.listener(|canvas_view, paths: &ExternalPaths, window, cx| {
            if let Some(path) = paths.paths().first() {
                canvas_view.open_path(path.clone(), window, cx);
            }
        }))
        .on_action(cx.listener(|canvas_view, _: &NewCanvas, window, cx| canvas_view.new_canvas(window, cx)))
        .on_action(cx.listener(|canvas_view, _: &OpenFile, window, cx| canvas_view.choose_file(window, cx)))
    }

    pub(super) fn new_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.global::<Theme>();
        let new = button("new", "New Canvas · ⌘N", &theme).child(icon("new", &theme)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.new_canvas(window, cx)));
        new.into_any_element()
    }

    pub(super) fn library_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.global::<Theme>();
        let mut layers = vec![];
        if self.canvas.is_none() && self.library.loading.is_none() && self.library.entry.is_none() {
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
                button("dismiss-status", "Dismiss", &theme).child(icon("close", &theme)).on_click(cx.listener(|canvas_view, _, _, cx| {
                    canvas_view.library.status = None;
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
