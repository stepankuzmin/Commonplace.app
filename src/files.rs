//! Opening and saving canvases. Changes are saved by themselves shortly after they are made.

use crate::{
    document::Document,
    mindmap::MindMap,
    settings::Settings,
    transfer,
};
use anyhow::{Context as _, Result};
use gpui::{AppContext, ClipboardItem, Context, Focusable, PathPromptOptions, Task, Window};
use std::{
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

const SAVE_AFTER: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Files {
    pub file: Option<PathBuf>,
    /// What the file held when it was last read or written.
    original: Vec<u8>,
    dirty: bool,
    timer: Option<Task<()>>,
    /// The result of the save that is running in the background.
    saving: Option<mpsc::Receiver<Result<Vec<u8>>>>,
    edited_during_save: bool,
}

/// What to do once the user has picked a place for the current canvas.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    NewCanvas,
}

/// The file of a canvas that nobody has saved yet.
fn draft(cx: &gpui::App) -> PathBuf {
    cx.global::<Settings>().folder().join("Untitled.canvas")
}

fn with_extension(file: PathBuf, extension: &str) -> Result<PathBuf> {
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        return Ok(file);
    }
    let mut name = file.into_os_string();
    name.push(format!(".{extension}"));
    let file = PathBuf::from(name);
    // The dialog asked about replacing the name without the extension, not this one.
    if file.exists() {
        anyhow::bail!("{} already exists. Choose it by its full name to replace it.", file.display());
    }
    Ok(file)
}

impl MindMap {
    pub fn save_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.saving.is_some() {
            self.files.edited_during_save = true;
        }
        if !std::mem::replace(&mut self.files.dirty, true) {
            window.set_window_edited(true);
        }
        self.files.timer = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SAVE_AFTER).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.files.timer = None;
                this.save_in_background(window, cx);
            });
        }));
    }

    fn save_in_background(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.files.dirty || self.files.saving.is_some() {
            return;
        }
        let Some(file) = self.files.file.clone() else {
            self.flush(window, cx);
            return;
        };
        let (document, original) = (self.document(), self.files.original.clone());
        let (sender, receiver) = mpsc::channel();
        self.files.saving = Some(receiver);
        self.files.edited_during_save = false;
        let work = cx.background_spawn(async move {
            let _ = sender.send(document.write(&file, Some(&original)));
        });
        cx.spawn_in(window, async move |this, cx| {
            work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match this.finish_save(window) {
                    Ok(()) if this.files.dirty && this.files.timer.is_none() => this.save_in_background(window, cx),
                    Ok(()) => cx.notify(),
                    Err(error) => this.report(format!("{error:#}"), cx),
                }
            });
        })
        .detach();
    }

    /// Waits for the save in the background, if there is one.
    fn finish_save(&mut self, window: &mut Window) -> Result<()> {
        let Some(saving) = self.files.saving.take() else { return Ok(()) };
        self.files.original = saving.recv().context("The canvas could not be saved.")??;
        if !self.files.edited_during_save {
            self.files.dirty = false;
            self.status = None;
            window.set_window_edited(false);
        }
        Ok(())
    }

    fn remember(&mut self, file: &Path, bytes: Vec<u8>, window: &mut Window, cx: &mut Context<Self>) {
        self.files.file = Some(file.into());
        self.files.original = bytes;
        self.files.dirty = false;
        self.files.timer = None;
        self.status = None;
        window.set_window_title(&file.file_name().unwrap_or_default().to_string_lossy());
        window.set_document_path(Some(file));
        window.set_window_edited(false);
        let saved = cx.global_mut::<Settings>().set("lastCanvas", file.to_string_lossy().as_ref());
        if let Err(error) = saved {
            self.report(format!("Settings could not be saved. {error:#}"), cx);
        }
    }

    fn write_to(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let is_same = self.files.file.as_deref() == Some(file);
        let original = is_same.then_some(self.files.original.as_slice());
        let bytes = self.document().write(file, original)?;
        if !is_same {
            self.history.copy_to(file);
        }
        self.remember(file, bytes, window, cx);
        Ok(())
    }

    /// Saves everything now. Returns whether it is safe to close or replace the canvas.
    pub fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.record(cx);
        self.files.timer = None;
        let result = self.finish_save(window).and_then(|()| {
            if !self.files.dirty {
                return Ok(true);
            }
            if let Some(file) = self.files.file.clone() {
                self.write_to(&file, window, cx)?;
            } else if draft(cx).exists() {
                self.save_as(window, cx);
                return Ok(false);
            } else {
                let draft = draft(cx);
                std::fs::create_dir_all(cx.global::<Settings>().folder())?;
                self.write_to(&draft, window, cx)?;
            }
            Ok(true)
        });
        result.unwrap_or_else(|error| {
            self.report(format!("{error:#}"), cx);
            false
        })
    }

    pub fn open(&mut self, file: &Path, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.flush(window, cx) {
            return false;
        }
        let result = (|| {
            let bytes = std::fs::read(file).with_context(|| format!("{} could not be opened.", file.display()))?;
            let document = Document::parse(&bytes)?;
            self.load(document, window, cx);
            self.remember(file, bytes, window, cx);
            self.history.open(file);
            Ok::<(), anyhow::Error>(())
        })();
        if let Err(error) = &result {
            self.report(format!("{error:#}"), cx);
        }
        result.is_ok()
    }

    pub fn pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_file(window, cx, |this, file, window, cx| {
            this.open(&file, window, cx);
        });
    }

    fn pick_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let answer = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = answer.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            let _ = this.update_in(cx, |this, window, cx| then(this, file, window, cx));
        })
        .detach();
    }

    /// Asks for a place for a new file.
    fn pick_place(
        &mut self,
        name: &str,
        extension: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) -> Result<()> + 'static,
    ) {
        let current = self.files.file.as_ref().filter(|file| **file != draft(cx)).and_then(|file| file.parent());
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Documents");
        let answer = cx.prompt_for_new_path(current.unwrap_or(&home), Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(file))) = answer.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                let result = with_extension(file, extension).and_then(|file| then(this, file, window, cx));
                if let Err(error) = result {
                    this.report(format!("{error:#}"), cx);
                }
            });
        })
        .detach();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.files.file.is_none() || self.files.file == Some(draft(cx)) {
            self.save_as(window, cx);
        } else {
            self.flush(window, cx);
        }
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_elsewhere(Then::Nothing, window, cx);
    }

    fn save_elsewhere(&mut self, next: Then, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.files.file.as_ref().and_then(|file| file.file_name()).map(|name| name.to_string_lossy().into_owned());
        let initial = self.files.file.clone();
        self.pick_place(&name.unwrap_or("Untitled.canvas".into()), "canvas", window, cx, move |this, file, window, cx| {
            if this.files.file != initial {
                return Ok(());
            }
            if let Err(error) = this.finish_save(window) {
                this.report(format!("{error:#}"), cx);
            }
            this.write_to(&file, window, cx)?;
            if next == Then::NewCanvas {
                this.new_canvas(window, cx);
            }
            Ok(())
        });
    }

    pub fn new_canvas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // People cannot see the folder of the untitled draft, so let them save it somewhere before leaving it.
        if self.files.file == Some(draft(cx)) && !self.cards.is_empty() {
            self.report("Save this canvas before you start a new one.", cx);
            return self.save_elsewhere(Then::NewCanvas, window, cx);
        }
        self.pick_place("Untitled.canvas", "canvas", window, cx, |this, file, window, cx| {
            if this.flush(window, cx) {
                crate::document::write_atomically(&file, br#"{"nodes":[],"edges":[]}"#)?;
                this.history.forget(&file);
                this.open(&file, window, cx);
            }
            Ok(())
        });
    }

    // MARK: Import and export

    pub fn import_file(&mut self, extensions: &'static [&'static str], window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        self.pick_file(window, cx, move |this, file, window, cx| {
            let known = file.extension().is_some_and(|e| extensions.iter().any(|known| e.eq_ignore_ascii_case(known)));
            if !known {
                return this.report(format!("Choose a file that ends in .{}.", extensions.join(" or .")), cx);
            }
            match transfer::read(&file) {
                Ok(text) => this.import(&text, window, cx),
                Err(error) => this.report(format!("{error:#}"), cx),
            }
        });
    }

    pub fn import_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        let text = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
        self.import(&text, window, cx);
    }

    pub fn import_webpage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = match transfer::webpage_address(self.address.read(cx).text()) {
            Ok(address) => address,
            Err(error) => return self.report(error.to_string(), cx),
        };
        self.close_popup(window, cx);
        let work = cx.background_spawn(async move { transfer::fetch(&address) });
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(text) => this.import(&text, window, cx),
                Err(error) => this.report(error.to_string(), cx),
            });
        })
        .detach();
    }

    pub fn close_popup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.popup = None;
        if self.address.read(cx).is_focused(window) {
            window.focus(&self.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Copies the selected card, or all cards that led to it, as Markdown.
    pub fn copy_cards(&mut self, whole_trail: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        let mut trail = self.focused.as_ref().map(|id| self.trail(id)).unwrap_or_default();
        if !whole_trail {
            trail = trail.pop().into_iter().collect();
        }
        if trail.is_empty() {
            return self.report("Select a card to copy.", cx);
        }
        let text = trail.iter().map(|&i| self.cards[i].raw()).collect::<Vec<_>>().join("\n\n---\n\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    pub fn export_html(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_popup(window, cx);
        self.pick_place("Snapshot.html", "html", window, cx, |this, file, _, _| crate::document::write_atomically(&file, this.snapshot()?.as_bytes()));
    }

    fn snapshot(&self) -> Result<String> {
        let title = |i: usize| {
            let card = &self.cards[i];
            let line = card.raw().lines().next().unwrap_or_default().trim_start_matches(['#', ' ']);
            let question = crate::document::string(&card.data, "mindMapQuestion");
            question.map(str::to_string).unwrap_or_else(|| line.chars().take(100).collect())
        };
        let all = 0..self.cards.len();
        let is_first = |i: &usize| !self.cards[*i].is_group() && !self.links.iter().any(|link| link.1 == *i);
        let first = all.clone().find(is_first).or_else(|| all.clone().find(|&i| !self.cards[i].is_group())).or(all.clone().next());
        let first = first.context("Add a card before exporting.")?;
        let children = |i: usize| self.links.iter().filter(|link| link.0 == i).map(|link| link.1).collect();
        let pages: Vec<_> = all
            .map(|i| transfer::Page { id: &self.cards[i].id, title: title(i), text: self.cards[i].raw(), children: children(i) })
            .collect();
        Ok(transfer::snapshot(&title(first), &pages))
    }
}
