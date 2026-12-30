//! What happens to a book before it leaves the screen. One without a file is saved, deleted or kept open, as the person says.

use super::{Canvas, agent::Agents};
use gpui::{Context, PromptButton, PromptLevel, Task, Window};
use std::path::PathBuf;

impl Canvas {
    /// Whether only the person can say what happens to the open book, because no file has all of it.
    pub fn needs_answer(&self) -> bool {
        let Some(book) = self.book.as_ref().filter(|book| !book.nodes.is_empty()) else { return false };
        // A change may still be on its way to the file.
        self.saver.flush_for(Some(book.id.clone())).is_some() || !self.store.is_safe(&book.id)
    }

    pub fn needs_answer_to_leave(&self, cx: &gpui::App) -> bool {
        self.is_asking || self.has_entry_text(cx) || self.saving.is_some() || self.writing.is_some()
            || self.renaming.is_some() || self.note.as_ref().is_some_and(|note| note.is_editing()) || self.needs_answer()
    }

    /// Makes the open book safe. The answer is whether it may leave the screen now.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.has_entry_text(cx) {
            return self.let_go_of_book(window, cx);
        }
        if std::mem::replace(&mut self.is_asking, true) {
            return Task::ready(false);
        }
        let buttons = [PromptButton::cancel("Keep Writing"), PromptButton::new("Discard")];
        let answer = window.prompt(PromptLevel::Warning, "Discard the text for the new book?", None, &buttons, cx);
        cx.spawn_in(window, async move |canvas, cx| {
            let discard = matches!(answer.await, Ok(1));
            let Ok(settled) = canvas.update_in(cx, |canvas, window, cx| {
                canvas.is_asking = false;
                if !discard {
                    return Task::ready(false);
                }
                canvas.close_entry(window, cx);
                canvas.let_go_of_book(window, cx)
            }) else { return false };
            settled.await
        })
    }

    /// Submitting the form uses its words, so only the book underneath needs an answer.
    pub(super) fn let_go_of_book(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if self.is_asking || !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        self.save();
        if !self.needs_answer() {
            return Task::ready(true);
        }
        self.is_asking = true;
        let title = self.book.as_ref().map(|book| book.title.clone()).filter(|title| !title.is_empty()).unwrap_or("Untitled".into());
        let id = self.book.as_ref().map_or("", |book| &book.id);
        let detail = if self.store.is_changed_elsewhere(id) {
            "Another app has changed, moved or deleted its file. You can save this version in another file, or delete it now. You can’t undo deleting it."
        } else if self.store.file_of(id).is_some() {
            "Its last changes could not be saved in its file. You can save this version in another file, or delete it now. You can’t undo deleting it."
        } else {
            "You can save it in a file, or delete it now. You can’t undo deleting it."
        };
        let buttons = [PromptButton::ok("Save…"), PromptButton::new("Delete"), PromptButton::cancel("Cancel")];
        let answer = window.prompt(PromptLevel::Warning, &format!("Do you want to keep “{title}”?"), Some(detail), &buttons, cx);
        let id = id.to_owned();
        cx.spawn_in(window, async move |canvas, cx| {
            let answer = answer.await;
            let Ok(settled) = canvas.update_in(cx, |canvas, window, cx| {
                canvas.is_asking = false;
                if !canvas.has_book(&id) {
                    return Task::ready(false);
                }
                match answer {
                    Ok(0) => {
                        let saving = canvas.save_with_panel(window, cx);
                        canvas.settled_after(saving, id, cx)
                    }
                    Ok(1) => {
                        canvas.discard_book(window, cx);
                        Task::ready(canvas.book.is_none())
                    }
                    _ => Task::ready(false),
                }
            }) else { return false };
            settled.await
        })
    }

    /// Whether a file has all of a book after a save. A web page is only a copy, so the book still needs an answer.
    /// So do words that someone types in the form for a new book during a slow save.
    pub(super) fn settled_after(&self, saving: Task<bool>, id: String, cx: &mut Context<Self>) -> Task<bool> {
        let form = self.entry_text(cx);
        cx.spawn(async move |canvas, cx| saving.await && canvas.update(cx, |canvas, cx| canvas.has_book(&id) && canvas.entry_text(cx) == form && !canvas.needs_answer()).unwrap_or(false))
    }

    /// Asks before the version of another app takes the place of the one that is open here.
    pub(super) fn offer_new_version(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.book.as_ref().map(|book| book.id.clone()) else { return };
        if std::mem::replace(&mut self.is_asking, true) {
            return;
        }
        let question = format!("Another app changed “{}”. Do you want to show the new version?", path.file_name().unwrap_or_default().to_string_lossy());
        let detail = "It takes the place of the version in this window. You can’t undo that. To keep your version too, save it in another file first.";
        let buttons = [PromptButton::ok("Save Mine First…"), PromptButton::new("Show New Version"), PromptButton::cancel("Cancel")];
        let answer = window.prompt(PromptLevel::Warning, &question, Some(detail), &buttons, cx);
        cx.spawn_in(window, async move |canvas, cx| {
            let answer = answer.await;
            let saving = canvas.update_in(cx, |canvas, window, cx| {
                canvas.is_asking = false;
                match answer {
                    Ok(0) if canvas.has_book(&id) => {
                        let saving = canvas.save_with_panel(window, cx);
                        return canvas.settled_after(saving, id, cx);
                    }
                    Ok(1) if canvas.has_book(&id) => canvas.show_new_version(path.clone(), window, cx),
                    _ => {}
                }
                Task::ready(false)
            });
            if let Ok(saving) = saving && saving.await {
                let _ = canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
            }
        })
        .detach();
    }

    /// Deletes the open book, which no file has or which the person does not want any more.
    pub(super) fn discard_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.book.as_ref().map(|book| book.id.clone()) else { return };
        self.end_for_deleted(&id, cx);
        self.saving = None;
        self.show_nothing(window, cx);
        self.saver.delete(&id);
    }

    /// The book leaves the screen. Its file has everything, so the working copy goes away, unless an agent goes on with it.
    pub(super) fn release_book(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.book.as_ref().map(|book| book.id.clone()) else { return };
        self.put_away(cx);
        if !cx.global::<Agents>().has(&id) {
            self.saver.release(&id);
        }
    }
}
