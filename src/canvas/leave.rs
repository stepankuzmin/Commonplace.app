//! What happens to a canvas before it leaves the screen. One without a file is saved, deleted or kept open, as the person says.

use super::{CanvasView, agent::Agents};
use gpui::{Context, PromptButton, PromptLevel, Task, Window};
use std::path::PathBuf;

enum CloseQuestion {
    Save,
    Keep,
}

impl CanvasView {
    fn close_question(&self) -> Option<CloseQuestion> {
        let canvas = self.canvas.as_ref()?;
        if canvas.documents.is_empty() && self.original.is_none() {
            return None;
        }
        // A failed save can leave the file intact and the newest words only in this window.
        if self.saver.flush_for(Some(canvas.id.clone())).is_some() || !self.store.is_safe(&canvas.id) {
            return Some(CloseQuestion::Save);
        }
        let original = self.original.as_ref()?;
        (crate::settings::file_setting(&self.store, crate::settings::ASK_ON_CLOSE)
            && self.store.changed_since_open(&canvas.id, original)).then_some(CloseQuestion::Keep)
    }

    pub fn needs_answer(&self) -> bool {
        self.close_question().is_some()
    }

    pub fn needs_answer_to_leave(&self, cx: &gpui::App) -> bool {
        self.is_asking || self.has_entry_text(cx) || self.saving.is_some() || self.writing.is_some()
            || self.renaming.is_some() || self.note.as_ref().is_some_and(|note| note.is_editing()) || self.needs_answer()
    }

    /// Makes the open canvas safe. The answer is whether it may leave the screen now.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.has_entry_text(cx) {
            return self.let_go_of_canvas(window, cx);
        }
        if std::mem::replace(&mut self.is_asking, true) {
            return Task::ready(false);
        }
        let buttons = [PromptButton::cancel("Keep Writing"), PromptButton::new("Discard")];
        let answer = window.prompt(PromptLevel::Warning, "Discard the text for the new canvas?", None, &buttons, cx);
        cx.spawn_in(window, async move |canvas_view, cx| {
            let discard = matches!(answer.await, Ok(1));
            let Ok(settled) = canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.is_asking = false;
                if !discard {
                    return Task::ready(false);
                }
                canvas_view.close_entry(window, cx);
                canvas_view.let_go_of_canvas(window, cx)
            }) else { return false };
            settled.await
        })
    }

    /// Submitting the form uses its words, so only the canvas underneath needs an answer.
    pub(super) fn let_go_of_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if self.is_asking || !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        self.save();
        let Some(question) = self.close_question() else { return Task::ready(true) };
        self.is_asking = true;
        let title = self.canvas.as_ref().map(|canvas| canvas.title.clone()).filter(|title| !title.is_empty()).unwrap_or("Untitled".into());
        let id = self.canvas.as_ref().map_or("", |canvas| &canvas.id);
        if matches!(question, CloseQuestion::Keep) {
            return self.ask_keep_changes(id.to_owned(), title, window, cx);
        }
        let detail = if self.store.is_changed_elsewhere(id) {
            "Another app changed, moved or deleted its file. Save this version to another file, or delete it. You can’t undo deleting it."
        } else if self.store.file_of(id).is_some() {
            "The last changes are not in its file. Save this version to another file, or delete it. You can’t undo deleting it."
        } else {
            "You can’t undo deleting it."
        };
        let buttons = [PromptButton::ok("Save…"), PromptButton::new("Delete"), PromptButton::cancel("Cancel")];
        let answer = window.prompt(PromptLevel::Warning, &format!("Do you want to keep “{title}”?"), Some(detail), &buttons, cx);
        let id = id.to_owned();
        cx.spawn_in(window, async move |canvas_view, cx| {
            let answer = answer.await;
            let Ok(settled) = canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.is_asking = false;
                if !canvas_view.has_canvas(&id) {
                    return Task::ready(false);
                }
                match answer {
                    Ok(0) => {
                        let saving = canvas_view.save_with_panel(window, cx);
                        canvas_view.settled_after(saving, id, cx)
                    }
                    Ok(1) => {
                        canvas_view.discard_canvas(window, cx);
                        Task::ready(canvas_view.canvas.is_none())
                    }
                    _ => Task::ready(false),
                }
            }) else { return false };
            settled.await
        })
    }

    fn ask_keep_changes(&mut self, id: String, title: String, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let seen = self.canvas.clone();
        let buttons = [PromptButton::ok("Keep"), PromptButton::new("Revert"), PromptButton::cancel("Cancel")];
        let question = format!("Keep changes to “{title}”?");
        let answer = window.prompt(PromptLevel::Warning, &question, Some("Revert restores the file as it was when you opened it."), &buttons, cx);
        cx.spawn_in(window, async move |view, cx| {
            let answer = answer.await;
            view.update_in(cx, |view, window, cx| {
                view.is_asking = false;
                if view.canvas != seen || view.saving.is_some() || !view.store.is_safe(&id) {
                    return false;
                }
                match answer {
                    Ok(0) => {
                        view.original = view.store.original(&id);
                        true
                    }
                    Ok(1) => {
                        let Some(original) = &view.original else { return false };
                        if let Err(error) = view.store.revert(&id, original) {
                            view.show_toast(format!("Couldn't revert the file. {error}"), cx);
                            return false;
                        }
                        view.end_session(cx);
                        super::library::note_opened(&view.store, &id);
                        view.canvas = None;
                        view.original = None;
                        view.show_nothing(window, cx);
                        true
                    }
                    _ => false,
                }
            }).unwrap_or(false)
        })
    }

    /// Whether a file has all of a canvas after a save. A snapshot is only a copy, so the canvas still needs an answer.
    /// So do words that someone types in the form for a new canvas during a slow save.
    pub(super) fn settled_after(&self, saving: Task<bool>, id: String, cx: &mut Context<Self>) -> Task<bool> {
        let form = self.entry_text(cx);
        cx.spawn(async move |canvas_view, cx| saving.await && canvas_view.update(cx, |canvas_view, cx| canvas_view.has_canvas(&id) && canvas_view.entry_text(cx) == form && !canvas_view.needs_answer()).unwrap_or(false))
    }

    /// Asks before the version of another app takes the place of the one that is open here.
    pub(super) fn offer_new_version(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return };
        if std::mem::replace(&mut self.is_asking, true) {
            return;
        }
        let question = format!("Another app changed “{}”. Do you want to show the new version?", path.file_name().unwrap_or_default().to_string_lossy());
        let detail = "It replaces the version in this window, and you can’t undo that. To keep your version, save it first.";
        let buttons = [PromptButton::ok("Save Mine First…"), PromptButton::new("Show New Version"), PromptButton::cancel("Cancel")];
        let answer = window.prompt(PromptLevel::Warning, &question, Some(detail), &buttons, cx);
        cx.spawn_in(window, async move |canvas_view, cx| {
            let answer = answer.await;
            let saving = canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.is_asking = false;
                match answer {
                    Ok(0) if canvas_view.has_canvas(&id) => {
                        let saving = canvas_view.save_with_panel(window, cx);
                        return canvas_view.settled_after(saving, id, cx);
                    }
                    Ok(1) if canvas_view.has_canvas(&id) => canvas_view.show_new_version(path.clone(), window, cx),
                    _ => {}
                }
                Task::ready(false)
            });
            if let Ok(saving) = saving && saving.await {
                let _ = canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
            }
        })
        .detach();
    }

    /// Deletes the open canvas, which no file has or which the person does not want any more.
    pub(super) fn discard_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return };
        self.end_for_deleted(&id, cx);
        self.saving = None;
        self.show_nothing(window, cx);
        self.saver.delete(&id);
    }

    /// The canvas leaves the screen. Its file has everything, so the working copy goes away, unless an agent goes on with it.
    pub(super) fn release_canvas(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return };
        self.original = None;
        self.put_away(cx);
        if !cx.global::<Agents>().has(&id) {
            self.saver.release(&id);
        }
    }
}
