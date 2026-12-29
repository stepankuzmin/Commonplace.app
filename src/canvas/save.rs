//! Saving the open book, and choosing the file it belongs to.

use super::Canvas;
use crate::{book::portable, composer};
use anyhow::Context as _;
use futures::channel::oneshot;
use gpui::{AppContext, Context, Focusable, Task, Window};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSModalResponseOK, NSOpenSavePanelDelegate, NSSavePanel, NSView};
use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSString};
use objc2_uniform_type_identifiers::UTType;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::Cell,
    path::{Path, PathBuf},
};

/// The files that a book can be saved as: the ending and the name of each. The first one is chosen at the start.
const FORMATS: [(&str, &str); 2] = [("canvas", "JSON Canvas"), ("html", "Web Page")];

define_class!(
    // SAFETY: NSObject has no rules for its subclasses, and this one has no fields.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    pub struct FormatNames;

    unsafe impl NSObjectProtocol for FormatNames {}

    unsafe impl NSOpenSavePanelDelegate for FormatNames {
        /// Without this, macOS shows the name that another app gave to the format.
        #[unsafe(method_id(panel:displayNameForType:))]
        fn name(&self, _: &NSObject, format: &UTType) -> Option<Retained<NSString>> {
            let ending = format.preferredFilenameExtension().map(|ending| ending.to_string());
            FORMATS.iter().find(|(known, _)| Some(*known) == ending.as_deref()).map(|(_, name)| NSString::from_str(name))
        }
    }
);

/// The panel that asks for a place and a format. It does not keep what names its formats, so the caller does.
pub fn panel(name: &str, main: MainThreadMarker) -> Option<(Retained<NSSavePanel>, Retained<FormatNames>)> {
    // SAFETY: It returns a panel, or nothing when macOS cannot make one, which the function of the library does not expect.
    let panel: Option<Retained<NSSavePanel>> = unsafe { msg_send![NSSavePanel::class(), savePanel] };
    let panel = panel?;
    // SAFETY: `init` of NSObject needs nothing.
    let names: Retained<FormatNames> = unsafe { msg_send![FormatNames::alloc(main), init] };
    let formats: Vec<_> = FORMATS.iter().filter_map(|(ending, _)| UTType::typeWithFilenameExtension(&NSString::from_str(ending))).collect();
    // SAFETY: The delegate has the type that the panel asks for.
    unsafe { panel.setDelegate(Some(ProtocolObject::from_ref(&*names))) };
    panel.setAllowedContentTypes(&NSArray::from_retained_slice(&formats));
    panel.setShowsContentTypes(true);
    panel.setNameFieldStringValue(&NSString::from_str(name));
    Some((panel, names))
}

/// Asks in a sheet of the window where to save a file and in which format. The answer is none after Cancel.
fn choose_place(name: &str, window: &Window) -> Option<oneshot::Receiver<Option<PathBuf>>> {
    let main = MainThreadMarker::new()?;
    let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else { return None };
    // SAFETY: The handle holds the live view of this window, and this runs on the main thread.
    let owner = unsafe { handle.ns_view.cast::<NSView>().as_ref() }.window()?;
    // One question at a time.
    if owner.attachedSheet().is_some() {
        return None;
    }
    let (panel, names) = panel(name, main)?;
    let (sender, chosen) = oneshot::channel();
    let sender = Cell::new(Some(sender));
    let shown = panel.clone();
    let answer = block2::RcBlock::new(move |response| {
        let _names = &names;
        let path = (response == NSModalResponseOK).then(|| shown.URL()?.to_file_path()).flatten();
        if let Some(sender) = sender.take() {
            let _ = sender.send(path);
        }
    });
    panel.beginSheetModalForWindow_completionHandler(&owner, &answer);
    Some(chosen)
}

fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

impl Canvas {
    /// Writes the open book to its file now and says when it is there. A new book first gets a file.
    pub(super) fn save_book(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keep_all_text(window, cx) {
            return;
        }
        self.save();
        let Some(book) = &self.book else { return };
        let Some(file) = self.store.file_of(&book.id) else { return self.save_book_as(window, cx) };
        let saver = self.saver.clone();
        let id = book.id.clone();
        let store = self.store.clone();
        let saved = cx.background_spawn(async move {
            saver.flush_for(Some(id.clone())).or_else(|| store.check_saved(&id).err().map(|error| error.to_string()))
        });
        cx.spawn(async move |canvas, cx| {
            let error = saved.await;
            let _ = canvas.update(cx, |canvas, cx| match error {
                None => canvas.show_toast(format!("Saved {}.", name_of(&file)), cx),
                Some(error) => canvas.say_unsaved(&error, cx),
            });
        })
        .detach();
    }

    /// Asks for a place and a format, and puts the open book there.
    pub(super) fn save_book_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_with_panel(window, cx).detach();
    }

    /// The place chosen in the sheet belongs only to the book that asked for it.
    pub(super) fn save_with_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if self.is_asking || !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        let Some(book) = &self.book else { return Task::ready(false) };
        let name = self.store.file_of(&book.id).map_or_else(|| portable::file_name(&book.title, FORMATS[0].0), |file| name_of(&file));
        let Some(chosen) = choose_place(&name, window) else { return Task::ready(false) };
        self.save_when_chosen(chosen, window, cx)
    }

    fn save_when_chosen(&mut self, chosen: oneshot::Receiver<Option<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(id) = self.book.as_ref().map(|book| book.id.clone()) else { return Task::ready(false) };
        self.is_asking = true;
        cx.spawn_in(window, async move |canvas, cx| {
            let path = chosen.await.ok().flatten();
            let Ok(saved) = canvas.update_in(cx, |canvas, window, cx| {
                canvas.is_asking = false;
                let Some(path) = path.filter(|_| canvas.has_book(&id)) else { return Task::ready(false) };
                canvas.save_book_to(path, window, cx)
            }) else { return false };
            saved.await
        })
    }

    /// Puts the open book into a `.canvas` file, which it belongs to from now on, or writes a web page as a copy. The ending of the name says which.
    /// The answer is whether it worked.
    pub(super) fn save_book_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        let state = self.view_state();
        let Some(mut book) = self.book.clone() else { return Task::ready(false) };
        book.set_view_state(&state);
        let is_page = path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("html") || ending.eq_ignore_ascii_case("htm"));
        let work = if is_page {
            let store = self.store.clone();
            cx.background_spawn(async move {
                crate::store::write(&path, portable::snapshot(&book, &store.files(&book.id)?).as_bytes())?;
                anyhow::Ok(path)
            })
        } else {
            let wait = self.saver.save_to(book, path.clone());
            cx.background_spawn(async move {
                wait.recv().context("The thread that saves has ended.")??;
                anyhow::Ok(path)
            })
        };
        cx.spawn(async move |canvas, cx| {
            let result = work.await;
            let is_saved = result.is_ok();
            let _ = canvas.update(cx, |canvas, cx| match result {
                Ok(path) => {
                    canvas.look_for_recent(cx);
                    canvas.show_toast_with(format!("Saved {}.", name_of(&path)), "Show in Finder", move |_, _, cx| cx.reveal_path(&path), cx);
                }
                Err(error) => canvas.show_toast(format!("Couldn't save the file. {error:#}"), cx),
            });
            is_saved
        })
    }

    /// Takes over everything that someone still writes, because the book goes away now.
    pub(super) fn keep_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A field that still makes a picture ready would take it later, and then the book is gone.
        self.finish_pictures(window, cx);
        self.keep_open_text(window, cx);
        self.writing_in().is_none()
    }

    /// Takes over a title and a note that someone still writes, as a click beside them does.
    fn keep_open_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.end_rename(true, window, cx);
        self.keep_note(window, cx);
        if let Some(field) = self.writing_in() {
            if field.focus_handle(cx).contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            self.writing_event(field, &composer::Event::Left, window, cx);
        }
    }
}

#[gpui::test]
fn a_save_panel_cannot_save_the_book_that_replaced_its_own(cx: &mut gpui::TestAppContext) {
    let (canvas, cx) = super::tests::open(cx);
    let path = super::tests::store_of(&canvas, cx).folder().join("first.canvas");
    let (reply, chosen) = oneshot::channel();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.save_when_chosen(chosen, window, cx).detach();
        assert!(canvas.needs_answer_to_leave(cx));
        let other = crate::book::Book::new("Other", "Text", None);
        let cards = super::card::read_cards(&other, cx.text_system());
        canvas.show(other, cards, window, cx);
    });
    reply.send(Some(path.clone())).unwrap();
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        assert!(!canvas.is_asking);
        assert!(canvas.saver.flush().is_none());
        assert!(!path.exists());
    });
}
