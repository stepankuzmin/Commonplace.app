//! Where the keyboard goes when something opens over the canvas view, and when it closes again.

use super::{CanvasView, note::NotePanel};
use gpui::{App, Context, Focusable, WeakFocusHandle, Window};

impl CanvasView {
    /// What has the keyboard, or had it before the panel that is open now.
    pub(super) fn had_keyboard(&self, window: &Window, cx: &App) -> Option<WeakFocusHandle> {
        let panel = self.palette.as_ref().map(|palette| &palette.before).or(self.shortcuts.as_ref().map(|shortcuts| &shortcuts.before));
        panel.cloned().unwrap_or_else(|| window.focused(cx).map(|focus| focus.downgrade()))
    }

    /// Closes the search and the shortcuts for something that takes the keyboard. Returns false if words could not be kept.
    pub(super) fn dismiss_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.palette.is_none() && self.shortcuts.is_none() {
            return true;
        }
        self.palette = None;
        self.shortcuts = None;
        cx.notify();
        // The field already lost focus. It will not get a second blur when the panel goes away.
        if let Some(field) = self.writing_in()
            && !self.keep_all_text(window, cx)
        {
            window.focus(&field.focus_handle(cx), cx);
            return false;
        }
        true
    }

    /// Returns the keyboard to what had it before something opened over it. If that is gone, it goes to the settings, the form for a new canvas, the open note or the canvas view.
    pub(in crate::canvas) fn give_back(&self, before: Option<WeakFocusHandle>, window: &mut Window, cx: &mut Context<Self>) {
        let before = before.and_then(|focus| focus.upgrade()).or_else(|| self.setup.sheet().map(|sheet| sheet.focus_handle(cx))).or_else(|| self.entry_focus(cx));
        // The field of a note is gone after a save, but the note is still open.
        let rest = || self.note.as_ref().map_or_else(|| self.focus.clone(), NotePanel::focus);
        window.focus(&before.unwrap_or_else(rest), cx);
    }
}
