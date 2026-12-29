//! What happens to a book before it leaves the screen. One without a file is saved, deleted or kept open, as the person says.

use super::{Canvas, agent::Agents, save};
use gpui::{Context, PromptButton, PromptLevel, Task, Window};

impl Canvas {
    /// Whether only the person can say what happens to the open book, because no file has all of it.
    pub fn needs_answer(&self) -> bool {
        let Some(book) = self.book.as_ref().filter(|book| !book.nodes.is_empty()) else { return false };
        // A change may still be on its way to the file.
        self.saver.flush_for(Some(book.id.clone())).is_some() || !self.store.is_safe(&book.id)
    }

    /// Makes the open book safe. The answer is whether it may leave the screen now.
    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        self.save();
        if !self.needs_answer() {
            return Task::ready(true);
        }
        // One question at a time.
        if std::mem::replace(&mut self.is_asking, true) {
            return Task::ready(false);
        }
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
        cx.spawn_in(window, async move |canvas, cx| {
            let answer = answer.await;
            let _ = canvas.update(cx, |canvas, _| canvas.is_asking = false);
            match answer {
                Ok(0) => {
                    let Ok(Some(chosen)) = canvas.update_in(cx, |canvas, window, _| save::choose_place(&canvas.name_for_file(), window)) else { return false };
                    let Ok(Some(path)) = chosen.await else { return false };
                    let Ok(saved) = canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path, window, cx)) else { return false };
                    // A web page is a copy, so the book still needs an answer.
                    saved.await && canvas.update(cx, |canvas, _| !canvas.needs_answer()).unwrap_or(false)
                }
                Ok(1) => canvas.update_in(cx, |canvas, window, cx| canvas.discard_book(window, cx)).is_ok(),
                _ => false,
            }
        })
    }

    /// Deletes the open book, which no file has.
    fn discard_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
