//! Saving the open canvas, and choosing the file it belongs to.

use super::{CanvasView, shared};
use crate::{book::portable, composer, text::figure::Web};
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

/// The files that a canvas can be saved as: the ending and the name of each. The first one is chosen at the start.
const FORMATS: [(&str, &str); 2] = [("canvas", "JSON Canvas"), ("html", "HTML Snapshot")];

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

impl CanvasView {
    /// Writes the open canvas to its file now and says when it is there. A new canvas first gets a file.
    pub(super) fn save_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.keep_all_text(window, cx) {
            return;
        }
        // An older file can still contain private state even when nothing was edited.
        self.saving = None;
        self.is_canvas_changed = true;
        self.write_changes();
        let Some(canvas) = &self.canvas else { return };
        let Some(file) = self.store.file_of(&canvas.id) else { return self.save_canvas_as(window, cx) };
        let saver = self.saver.clone();
        let id = canvas.id.clone();
        let store = self.store.clone();
        let saved = cx.background_spawn(async move {
            saver.flush_for(Some(id.clone())).or_else(|| store.check_saved(&id).err().map(|error| error.to_string()))
        });
        cx.spawn(async move |canvas_view, cx| {
            let error = saved.await;
            let _ = canvas_view.update(cx, |canvas_view, cx| match error {
                None => canvas_view.show_toast(format!("Saved {}.", name_of(&file)), cx),
                Some(error) => canvas_view.say_unsaved(&error, cx),
            });
        })
        .detach();
    }

    /// Asks for a place and a format, and puts the open canvas there.
    pub(super) fn save_canvas_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_with_panel(window, cx).detach();
    }

    /// The place chosen in the sheet belongs only to the canvas that asked for it.
    pub(super) fn save_with_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if self.is_asking || !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        let Some(canvas) = &self.canvas else { return Task::ready(false) };
        let name = self.store.file_of(&canvas.id).map_or_else(|| portable::file_name(&canvas.title, FORMATS[0].0), |file| name_of(&file));
        let Some(chosen) = choose_place(&name, window) else { return Task::ready(false) };
        self.save_when_chosen(chosen, window, cx)
    }

    fn save_when_chosen(&mut self, chosen: oneshot::Receiver<Option<PathBuf>>, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        let Some(id) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return Task::ready(false) };
        self.is_asking = true;
        cx.spawn_in(window, async move |canvas_view, cx| {
            let path = chosen.await.ok().flatten();
            let Ok(saved) = canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.is_asking = false;
                let Some(path) = path.filter(|_| canvas_view.has_canvas(&id)) else { return Task::ready(false) };
                canvas_view.save_canvas_to(path, window, cx)
            }) else { return false };
            saved.await
        })
    }

    /// Puts the open canvas into a `.canvas` file, which it belongs to from now on, or writes a snapshot as a copy. The ending of the name says which.
    /// The answer is whether it worked.
    pub(super) fn save_canvas_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        if !self.keep_all_text(window, cx) {
            return Task::ready(false);
        }
        let state = self.view_state();
        let Some(mut canvas) = self.canvas.clone() else { return Task::ready(false) };
        canvas.set_view_state(&state);
        let id = canvas.id.clone();
        let is_page = path.extension().is_some_and(|ending| ending.eq_ignore_ascii_case("html") || ending.eq_ignore_ascii_case("htm"));
        let work = if is_page {
            let (store, loads) = (self.store.clone(), self.loads.clone());
            if self.cards.iter().any(|card| card.parsed.figures.iter().any(|figure| figure.web == Web::Open)) {
                self.show_toast(format!("Downloading the web images for {}…", name_of(&path)), cx);
            }
            cx.background_spawn(async move {
                let files = store.files(&canvas.id)?;
                let (page, left_out) = shared::page(canvas, files, &loads, shared::PATIENCE, shared::fetch)?;
                crate::store::write(&path, page.as_bytes())?;
                anyhow::Ok((path, left_out))
            })
        } else {
            let wait = self.saver.save_to(canvas, path.clone());
            cx.background_spawn(async move {
                wait.recv().context("The thread that saves has ended.")??;
                anyhow::Ok((path, 0))
            })
        };
        cx.spawn(async move |canvas_view, cx| {
            let result = work.await;
            let is_saved = result.is_ok();
            let _ = canvas_view.update(cx, |canvas_view, cx| match result {
                Ok((path, left_out)) => {
                    if !is_page && canvas_view.has_canvas(&id) {
                        canvas_view.original = canvas_view.store.original(&id);
                    }
                    canvas_view.look_for_recent(cx);
                    let missing = match left_out {
                        0 => String::new(),
                        1 => " 1 web image is not in it.".into(),
                        count => format!(" {count} web images are not in it."),
                    };
                    canvas_view.show_toast_with(format!("Saved {}.{missing}", name_of(&path)), "Show in Finder", move |_, _, cx| cx.reveal_path(&path), cx);
                }
                Err(error) => canvas_view.show_toast(format!("Couldn't save the file. {error:#}"), cx),
            });
            is_saved
        })
    }

    /// Takes over everything that someone still writes, because the canvas goes away now.
    pub(super) fn keep_all_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        // A field that still makes a picture ready would take it later, and then the canvas is gone.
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
fn a_snapshot_that_waits_for_pictures_says_so_and_leaves_the_undo_of_a_removal(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = super::tests::open(cx);
    let path = super::tests::store_of(&canvas_view, cx).folder().join("page.html");
    let says = |words: &str, canvas_view: &CanvasView| canvas_view.toasts.iter().any(|toast| toast.starts_with(words));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_canvas_to(path.clone(), window, cx).detach();
        assert!(!says("Downloading", canvas_view), "there is nothing to wait for");
        canvas_view.add_note(1, None, "![a cat](https://127.0.0.1:9/cat.png)", true, cx);
        let note = canvas_view.cards.len() - 1;
        canvas_view.load_pictures(note, cx);
    });
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.remove_branch(canvas_view.index_of("placed").unwrap(), window, cx);
        canvas_view.save_canvas_to(path.clone(), window, cx).detach();
        assert!(says("Downloading the web images for page.html…", canvas_view) && canvas_view.removal.is_some());
    });
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(says("Saved page.html. 1 web image is not in it.", canvas_view)));
}

#[gpui::test]
fn a_save_panel_cannot_save_the_canvas_that_replaced_its_own(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = super::tests::open(cx);
    let path = super::tests::store_of(&canvas_view, cx).folder().join("first.canvas");
    let (reply, chosen) = oneshot::channel();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_when_chosen(chosen, window, cx).detach();
        assert!(canvas_view.needs_answer_to_leave(cx));
        let other = crate::book::Canvas::new("Other", "Text", None);
        let cards = super::card::read_cards(&other, &Default::default(), cx.text_system());
        canvas_view.show(other, cards, window, cx);
    });
    reply.send(Some(path.clone())).unwrap();
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(!canvas_view.is_asking);
        assert!(canvas_view.saver.flush().is_none());
        assert!(!path.exists());
    });
}
