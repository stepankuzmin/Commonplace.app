//! Working copies of the canvases that are open or have no file yet, and the way to the `.canvas` files of the person.
//!
//! A canvas with a file is written to its working copy first, and then to the file. The copy goes away when the canvas is closed, and
//! only the state stays here, because the file has none of it.

mod saver;
pub use saver::Saver;

use crate::book::{Canvas, assets, ids, portable, portable::Files, state::{self, Saved}};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use objc2_foundation::{NSData, NSFileManager, NSFileManagerItemReplacementOptions, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant, UNIX_EPOCH},
};

pub(crate) const LAST: &str = "last-book";

#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
    /// Where the working copies are.
    canvases: PathBuf,
    opening: std::sync::Arc<Mutex<()>>,
    /// Canvases the app still holds when it starts a read.
    kept: Vec<String>,
    /// Damaged working copies with changes that no file has, until the person knows about them.
    damaged: std::sync::Arc<Mutex<Vec<PathBuf>>>,
}

/// What the list of canvases shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub count: u64,
}

fn summary(canvas: &Canvas, updated_at: &Value) -> Value {
    json!({ "book_id": canvas.id, "title": canvas.title, "updated_at": updated_at, "node_count": canvas.documents.len() })
}

fn read_summary(value: &Value) -> Option<Summary> {
    let text = |name: &str| value[name].as_str().map(str::to_string);
    Some(Summary { id: text("book_id")?, title: text("title")?, updated_at: text("updated_at").unwrap_or_default(), count: value["node_count"].as_u64()? })
}

/// Ids come from files, so one that could lead out of the folder is refused.
fn check_id(id: &str) -> Result<&str> {
    let is_safe = id.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !is_safe {
        bail!("Invalid canvas id: {}", Value::from(id));
    }
    Ok(id)
}

/// Writes a file so that a crash leaves either the old one or the new one.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().expect("a file is in a folder");
    fs::create_dir_all(folder)?;
    let temporary = folder.join(format!(".{}.tmp", ids::short()));
    let result = fs::write(&temporary, bytes).and_then(|()| fs::rename(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.with_context(|| format!("{} could not be written", path.display()))
}

/// Writes a file of the person over the one that is there. Its tags and its date of creation stay.
fn replace(home: &Home, bytes: &[u8]) -> Result<()> {
    let path = &home.path;
    let new = path.with_file_name(format!(".{}.tmp", ids::short()));
    let address = |path: &Path| NSURL::from_file_path(path).with_context(|| format!("{} is not a place for a file", path.display()));
    let failed = || format!("{} could not be written", path.display());
    let replaced = fs::write(&new, bytes).with_context(failed).and_then(|()| {
        home.check_file()?;
        let (files, usual) = (NSFileManager::defaultManager(), NSFileManagerItemReplacementOptions::empty());
        let result = files.replaceItemAtURL_withItemAtURL_backupItemName_options_resultingItemURL_error(&*address(path)?, &*address(&new)?, None, usual, None);
        result.map_err(|error| anyhow::anyhow!("{}", error.localizedDescription())).with_context(failed)
    });
    if replaced.is_err() {
        let _ = fs::remove_file(&new);
    }
    replaced
}

/// Tells one state of a file from another: when it changed, and how long it is.
fn stamp(path: &Path) -> Option<String> {
    let file = path.metadata().ok()?;
    let changed = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(format!("{}-{}", changed.as_nanos(), file.len()))
}

/// Autosave replaces the file atomically. An open handle still reads the version from before the first replacement.
pub(crate) struct Original {
    file: fs::File,
    home: Home,
}

/// The file of the person that a canvas belongs to.
struct Home {
    path: PathBuf,
    /// The id in the file, if it has one. A file with another id or none is another canvas, such as after someone put it in this place.
    file_id: Option<String>,
    /// The file as the app read or wrote it last.
    stamp: Option<String>,
    /// What was in the file then. None if the file still has the state in it, as files had before.
    content: Option<String>,
    /// Whether the app has changes that are not in the file.
    is_behind: bool,
    /// When the person opened it last, in nanoseconds since 1970.
    opened_at: u64,
    /// Finds the file after the person has moved or renamed it.
    bookmark: Option<String>,
}

impl Home {
    fn is_replaced_by(&self, file_id: Option<&str>) -> bool {
        file_id != self.file_id.as_deref()
    }

    fn check_file(&self) -> Result<()> {
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let Some(now) = stamp(&self.path) else { bail!("{name} was moved or deleted. Choose Save As to keep this canvas in a file.") };
        if self.stamp.as_ref() != Some(&now) {
            bail!("Another app changed {name}. Choose Save As to keep your version in another file.");
        }
        Ok(())
    }
}

fn bookmark(path: &Path) -> Option<String> {
    let address = NSURL::from_file_path(path)?;
    let data = address.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(NSURLBookmarkCreationOptions::empty(), None, None).ok()?;
    Some(BASE64.encode(data.to_vec()))
}

fn follow(bookmark: &str) -> Option<PathBuf> {
    let data = NSData::with_bytes(&BASE64.decode(bookmark).ok()?);
    let quietly = NSURLBookmarkResolutionOptions::WithoutUI | NSURLBookmarkResolutionOptions::WithoutMounting;
    // SAFETY: Null says that nobody asks whether the bookmark is old.
    let address = unsafe { NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(&data, quietly, None, std::ptr::null_mut()) };
    let path = address.ok()?.to_file_path()?.canonicalize().ok()?;
    // A file in the trash is deleted for the person.
    (!path.iter().any(|part| part == ".Trash")).then_some(path)
}

fn now() -> u64 {
    UNIX_EPOCH.elapsed().map_or(0, |time| time.as_nanos() as u64)
}

/// How long the app waits for an agent that changes a canvas.
const LONGEST_WAIT: Duration = Duration::from_secs(2);
/// How many files `Open Recent` has.
const MOST_RECENT: usize = 10;
/// How many closed files the app remembers. All of them are looked at each time a window comes to the front.
const MOST_KNOWN: usize = 500;

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error).with_context(|| format!("{} could not be removed", path.display())),
        _ => Ok(()),
    }
}

fn remove_folder(path: &Path) -> Result<()> {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error).with_context(|| format!("{} could not be removed", path.display())),
        _ => Ok(()),
    }
}

/// Where the app keeps its data without COMMONPLACE_APP_DIR.
pub fn app_folder() -> PathBuf {
    std::env::home_dir().unwrap_or_default().join("Library/Application Support/Commonplace")
}

impl Store {
    /// The app's folder, or the one in COMMONPLACE_APP_DIR, which tests use.
    pub fn standard() -> Store {
        Store::at(std::env::var_os("COMMONPLACE_APP_DIR").map_or_else(app_folder, PathBuf::from))
    }

    pub fn at(folder: PathBuf) -> Store {
        Store { canvases: folder.join("books"), folder, opening: Default::default(), kept: vec![], damaged: Default::default() }
    }

    pub(crate) fn keeping(&self, ids: Vec<String>) -> Store {
        Store { kept: ids, ..self.clone() }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn working_copy(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join(format!("{}.canvas", check_id(id)?)))
    }

    fn summary(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join(format!("{}.summary.json", check_id(id)?)))
    }

    /// What only the app knows about a canvas that is closed.
    fn state(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join("states").join(format!("{}.json", check_id(id)?)))
    }

    /// Where the person was, when only that changed since the canvas was saved.
    fn view(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join("views").join(format!("{}.json", check_id(id)?)))
    }

    fn assets(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join("assets").join(check_id(id)?))
    }

    pub fn exists(&self, id: &str) -> bool {
        self.is_saved(id).unwrap_or(false)
    }

    /// Like `exists`, but an id that is not possible is an error.
    pub fn is_saved(&self, id: &str) -> Result<bool> {
        Ok(self.has_copy(id)? || self.home(id)?.is_some_and(|home| home.path.exists()))
    }

    /// A file on a disconnected drive still owns its id.
    fn id_taken(&self, id: &str) -> bool {
        self.has_copy(id).unwrap_or(true) || self.home_file(id).is_ok_and(|path| path.exists())
    }

    fn has_copy(&self, id: &str) -> Result<bool> {
        Ok(self.working_copy(id)?.exists())
    }

    /// Canvases that only the app has, such as after it was ended.
    pub fn drafts(&self) -> Vec<String> {
        self.copies().filter(|id| self.home(id).ok().flatten().is_none_or(|home| home.is_behind || !home.path.is_file())).collect()
    }

    /// Whether the file of a canvas has everything that was saved.
    pub fn is_safe(&self, id: &str) -> bool {
        self.check_saved(id).is_ok()
    }

    pub(crate) fn check_saved(&self, id: &str) -> Result<()> {
        let home = self.home(id)?.context("Choose Save As to keep this canvas in a file.")?;
        home.check_file()?;
        if home.is_behind {
            bail!("Choose Save As to keep your version in another file.");
        }
        Ok(())
    }

    /// Whether the file of a canvas is not the one that this app read or wrote last.
    pub fn is_changed_elsewhere(&self, id: &str) -> bool {
        self.home(id).ok().flatten().is_some_and(|home| home.check_file().is_err())
    }

    fn copies(&self) -> impl Iterator<Item = String> {
        let names = fs::read_dir(&self.canvases).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
        names.filter_map(|name| Some(name.strip_suffix(".canvas")?.to_string()))
    }

    /// Every canvas that is open or was opened before, the one that changed last first.
    pub fn list(&self) -> Vec<Summary> {
        let mut homes: HashMap<_, _> = self.homes().into_iter().collect();
        let mut found: Vec<_> = self.copies().filter_map(|id| self.summarize(&id, homes.remove(&id))).collect();
        found.extend(homes.into_iter().filter_map(|(id, home)| self.summarize(&id, Some(home))));
        found.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        found
    }

    fn summarize(&self, id: &str, home: Option<Home>) -> Option<Summary> {
        if let Some(home) = home {
            let current = stamp(&home.path);
            if current.is_none() && !self.has_copy(id).ok()? {
                return None;
            }
            if current.is_some() && current != home.stamp && !self.keeps_copy(id, &home) {
                // Leave the cached summary with its stamp in case the original returns.
                let (mut canvas, _) = portable::import(&String::from_utf8_lossy(&fs::read(&home.path).ok()?)).ok()?;
                if home.is_replaced_by(canvas.file_id.as_deref()) {
                    return None;
                }
                canvas.id = id.to_owned();
                return read_summary(&summary(&canvas, &canvas.updated_at));
            }
        }
        let saved = fs::read(self.summary(id).ok()?).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        if let Some(summary) = saved.as_ref().and_then(read_summary) {
            return Some(summary);
        }
        let canvas = self.load(id).ok()??;
        let value = summary(&canvas, &canvas.updated_at);
        let _ = write(&self.summary(id).ok()?, value.to_string().as_bytes());
        read_summary(&value)
    }

    /// A clean copy is only a cache unless an agent still works on it.
    fn keeps_copy(&self, id: &str, home: &Home) -> bool {
        home.is_behind || self.kept.iter().any(|kept| kept == id)
    }

    pub fn load(&self, id: &str) -> Result<Option<Canvas>> {
        let Some(home) = self.home(id)? else { return self.load_copy(id) };
        if !home.path.exists() {
            return self.load_copy(id);
        }
        if (self.keeps_copy(id, &home) || home.stamp == stamp(&home.path))
            && let Some(canvas) = self.load_copy_beside_file(id, &home)?
        {
            return Ok(Some(canvas));
        }
        // A canvas that took the place of this one has its own id. Reading it is not yet opening it for the person.
        Ok(Some(self.read_file(&home.path, home.opened_at)?).filter(|canvas| canvas.id == id))
    }

    /// A closed canvas loses its working copy. Opening it again then reads the file.
    pub(crate) fn is_current(&self, canvas: &Canvas) -> bool {
        canvas.copy_stamp == self.working_copy(&canvas.id).ok().and_then(|path| stamp(&path))
    }

    /// Reads the working copy of a canvas that has a file. A damaged one is put aside, so that the file opens.
    fn load_copy_beside_file(&self, id: &str, home: &Home) -> Result<Option<Canvas>> {
        let copy = self.working_copy(id)?;
        self.load_copy(id).or_else(|error| {
            // Then the copy itself may be fine.
            if error.is::<io::Error>() {
                return Err(error);
            }
            eprintln!("The working copy {} is damaged. {error:#}", copy.display());
            let aside = copy.with_extension("damaged");
            fs::rename(&copy, &aside)?;
            if home.is_behind {
                self.damaged.lock().expect("no thread panics with it").push(aside);
            }
            Ok(None)
        })
    }

    /// A working copy with changes that could not be read. Each one is told once.
    pub fn take_damaged(&self) -> Option<PathBuf> {
        self.damaged.lock().expect("no thread panics with it").pop()
    }

    fn load_copy(&self, id: &str) -> Result<Option<Canvas>> {
        let path = self.working_copy(id)?;
        let copy_stamp = stamp(&path);
        let bytes = match fs::read(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };
        let mut canvas = Saved::from_copy(serde_json::from_slice(&bytes)?).open()?;
        canvas.copy_stamp = copy_stamp;
        canvas.id = id.to_owned();
        self.restore_place(&mut canvas)?;
        Ok(Some(canvas))
    }

    /// The place where the person was. It is not in the file.
    fn restore_place(&self, canvas: &mut Canvas) -> Result<()> {
        let id = canvas.id.clone();
        let view = fs::read(self.view(&id)?).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if let Some(view) = view.filter(|view| view["book_id"] == *id) {
            canvas.set_view_state(&view["view_state"]);
        }
        Ok(())
    }

    /// A new canvas can change on disk before its first window is ready too.
    pub(crate) fn save_new(&self, canvas: &mut Canvas) -> Result<()> {
        self.save(canvas, &canvas.updated_at)?;
        canvas.copy_stamp = stamp(&self.working_copy(&canvas.id)?);
        Ok(())
    }

    /// Lets one agent at a time look who has a canvas and change it, until the answer is dropped. Every agent has a process of its own.
    pub fn wait_for_turn(&self) -> Result<fs::File> {
        let turn = self.turn()?;
        turn.lock()?;
        Ok(turn)
    }

    fn turn(&self) -> Result<fs::File> {
        fs::create_dir_all(&self.canvases)?;
        Ok(fs::File::create(self.canvases.join("turn"))?)
    }

    /// The same for the app before it reads a canvas. The person does not wait long for an agent that hangs.
    pub(crate) fn turn_soon(&self) -> Option<fs::File> {
        let (turn, start) = (self.turn().ok()?, Instant::now());
        while turn.try_lock().is_err() {
            if start.elapsed() > LONGEST_WAIT {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        Some(turn)
    }

    pub(crate) fn turn_now(&self) -> Option<fs::File> {
        let turn = self.turn().ok()?;
        turn.try_lock().ok().map(|()| turn)
    }

    /// Whether the file of an open canvas has another canvas now.
    pub(crate) fn is_replaced(&self, id: &str) -> bool {
        let Some(home) = self.home(id).ok().flatten().filter(|home| stamp(&home.path).is_some_and(|now| home.stamp.as_ref() != Some(&now))) else { return false };
        let read = fs::read(&home.path).ok().and_then(|bytes| portable::read(&String::from_utf8_lossy(&bytes)).ok());
        read.is_some_and(|(file, _)| home.is_replaced_by(file.file_id()))
    }

    /// Whether the file of a canvas could still be written with these pictures and PDFs in it.
    pub(crate) fn check_room(&self, id: &str, new: &[(&str, usize)]) -> Result<()> {
        let there = fs::read_dir(self.assets(id)?).into_iter().flatten().flatten().filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.metadata().ok()?.len() as usize)));
        let all: HashMap<String, usize> = there.chain(new.iter().map(|(name, size)| (name.to_string(), *size))).collect();
        let working_copy = self.working_copy(id)?.metadata().map_or(0, |file| file.len() as usize);
        portable::check_room(working_copy, &all.into_values().collect::<Vec<_>>())
    }

    /// Saves a canvas in the folder of the app, and then in the file it belongs to.
    pub fn save(&self, canvas: &Canvas, updated_at: &Value) -> Result<()> {
        self.save_copy(canvas, updated_at)?;
        self.save_file(canvas, updated_at)
    }

    /// A retry need only finish the part of a save that did not reach the file.
    pub(crate) fn finish_save(&self, canvas: &Canvas) -> Result<()> {
        self.save_file(canvas, &canvas.updated_at)
    }

    /// Writes a working copy to its file if an earlier save did not get that far, such as before a crash.
    fn catch_up(&self, id: &str) -> Result<()> {
        if self.home(id)?.is_some_and(|home| home.is_behind)
            && let Some(canvas) = self.load_copy(id)?
        {
            self.finish_save(&canvas)?;
        }
        Ok(())
    }

    /// Writes a canvas to the file it belongs to, unless something else has happened to the file.
    fn save_file(&self, canvas: &Canvas, updated_at: &Value) -> Result<()> {
        let Some(home) = self.home(&canvas.id)?.filter(|home| home.is_behind) else { return Ok(()) };
        // A save that failed is tried again every two seconds, and a canvas can be large.
        home.check_file()?;
        let mut canvas = canvas.clone();
        canvas.updated_at = updated_at.clone();
        replace(&home, portable::export(&canvas, &self.files(&canvas.id)?)?.as_bytes())?;
        self.write_home(&canvas.id, &Home { file_id: Some(canvas.id.clone()), stamp: stamp(&home.path), bookmark: bookmark(&home.path), content: Some(self.content(&canvas)?), is_behind: false, ..home })
    }

    /// Opens a `.canvas` file of the person. From now on, changes to the canvas go to this file.
    pub fn open_file(&self, path: &Path) -> Result<Canvas> {
        self.read_file(path, now())
    }

    fn read_file(&self, path: &Path, opened_at: u64) -> Result<Canvas> {
        let path = path.canonicalize()?;
        // Two windows opening the same file must find the same canvas id.
        let _opening = self.opening.lock();
        // Taken before the file is read, so that a change in between is noticed.
        let stamp = stamp(&path);
        let known = self.homes().into_iter().find(|(_, home)| home.path == path);
        if let Some((id, home)) = &known
            && home.stamp == stamp
            && let Some(canvas) = self.load_copy_beside_file(id, home)?
        {
            self.finish_save(&canvas)?;
            if let Some(home) = self.home(id)? {
                self.write_home(id, &Home { opened_at, ..home })?;
            }
            return Ok(canvas);
        }
        let (file, files) = portable::read(&String::from_utf8_lossy(&fs::read(&path)?))?;
        let is_same = known.as_ref().is_some_and(|(_, home)| home.stamp == stamp);
        // A canvas with changes of its own, or whose place another one has taken, is not the one in this file any more.
        let has_changes = |id: &str, home: &Home| Ok::<_, anyhow::Error>(self.keeps_copy(id, home) && self.has_copy(id)?);
        let (own, other) = match known {
            Some((id, home)) if !is_same && (has_changes(&id, &home)? || home.is_replaced_by(file.file_id())) => (None, Some((id, home))),
            known => (known.map(|(id, _)| id), None),
        };
        let file_id = file.file_id().map(str::to_string);
        let id = own.unwrap_or_else(|| portable::free_id(file_id.clone().unwrap_or_else(ids::whimsical), |id| self.id_taken(id)));
        let is_old = file.is_old();
        let mut canvas = match self.load_state(&id)? {
            Some(state) => file.with_state(state, !is_same),
            None => file,
        }
        .open()?;
        canvas.id = id;
        match other {
            Some((id, home)) if has_changes(&id, &home)? => remove(&self.home_file(&id)?)?,
            Some((id, _)) => self.forget(&id)?,
            None => self.close(&canvas.id)?,
        }
        self.unpack(&mut canvas, &files)?;
        let content = if is_old { None } else { Some(self.content(&canvas)?) };
        self.write_home(&canvas.id, &Home { file_id, bookmark: bookmark(&path), path, stamp, content, is_behind: false, opened_at })?;
        self.restore_place(&mut canvas)?;
        Ok(canvas)
    }

    /// Writes the working copy of a canvas that was read from a file.
    fn unpack(&self, canvas: &mut Canvas, files: &Files) -> Result<()> {
        if !canvas.updated_at.is_string() {
            canvas.updated_at = ids::now().into();
        }
        let copy = self.working_copy(&canvas.id)?;
        let saved = self.write_copy(canvas, &canvas.updated_at).and_then(|()| files.iter().try_for_each(|(name, bytes)| self.replace_asset(&canvas.id, name, bytes)));
        if saved.is_err() {
            let _ = remove(&copy);
        }
        canvas.copy_stamp = stamp(&copy);
        saved
    }

    /// The state of a canvas, from its working copy or from when it was closed.
    fn load_state(&self, id: &str) -> Result<Option<Value>> {
        let read = |path: PathBuf| fs::read(path).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let copy = read(self.working_copy(id)?).map(|copy| Saved::from_copy(copy).state);
        Ok(copy.or(read(self.state(id)?)))
    }

    /// Takes away the working copy and keeps the state, with the pictures that only the state has.
    fn close(&self, id: &str) -> Result<()> {
        if !self.has_copy(id)? {
            return Ok(());
        }
        let copy: Value = serde_json::from_slice(&fs::read(self.working_copy(id)?)?)?;
        let state = Saved::from_copy(copy).state;
        let keep = portable::references(&state);
        write(&self.state(id)?, &serde_json::to_vec(&state)?)?;
        remove(&self.working_copy(id)?)?;
        let folder = self.assets(id)?;
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            if !entry.file_name().to_str().is_some_and(|name| keep.contains(name)) {
                remove(&entry.path())?;
            }
        }
        // It stays if something is in it.
        let _ = fs::remove_dir(folder);
        Ok(())
    }

    /// Forgets a canvas whose file is gone or was opened long ago. Words that only the app has wait until the file is opened again.
    fn forget(&self, id: &str) -> Result<()> {
        self.close(id)?;
        if self.load_state(id)?.is_some_and(|state| state::has_words(&state)) {
            remove(&self.summary(id)?)?;
            return remove(&self.home_file(id)?);
        }
        self.delete(id)
    }

    /// Names what the file of a canvas has in it. A change of the state alone leaves the name as it is.
    fn content(&self, canvas: &Canvas) -> Result<String> {
        let file = Saved::of(canvas, &Value::Null).file;
        let pictures = fs::read_dir(self.assets(&canvas.id)?).into_iter().flatten().flatten().filter_map(|entry| Some((entry.file_name().into_string().ok()?, stamp(&entry.path())?)));
        let mut names = portable::references(&file);
        names.extend(canvas.state.attachments.iter().cloned());
        let shown: std::collections::BTreeMap<_, _> = pictures.filter(|(name, _)| names.contains(name)).collect();
        Ok(crate::book::loads::digest(&format!("{file}{shown:?}")))
    }

    /// Removes the working copy of a canvas that is closed and whose file has everything.
    fn release(&self, id: &str) -> Result<()> {
        // An agent may have read it already and still be writing. Then the next start removes the copy, because waiting here could stop the main thread.
        match self.turn_now() {
            Some(_turn) => self.release_now(id),
            None => Ok(()),
        }
    }

    fn release_now(&self, id: &str) -> Result<()> {
        if !self.is_safe(id) {
            return Ok(());
        }
        self.close(id)
    }

    /// Removes working copies that the last run of the app has left.
    pub fn tidy(&self) {
        // The next start is soon enough if an agent is writing.
        let Some(_turn) = self.turn_now() else { return };
        // Older versions remembered here which pictures from the web the person had loaded.
        let _ = remove_folder(&self.canvases.join("loads"));
        // Only these can have something to remove. Everything that was ever opened would make the start slower.
        for id in self.copies().collect::<Vec<_>>() {
            let _ = self.release_now(&id);
        }
    }

    /// Forgets the place where the person was in the files that were opened longest ago. The files stay, and so does every canvas that is open or not saved.
    pub fn forget_oldest(&self) {
        let mut homes = self.homes();
        homes.sort_by_key(|(_, home)| std::cmp::Reverse(home.opened_at));
        for (id, old) in homes.into_iter().skip(MOST_KNOWN) {
            let _opening = self.opening.lock();
            let is_same = self.home(&id).ok().flatten().is_some_and(|home| home.opened_at == old.opened_at && !home.is_behind);
            if is_same && self.has_copy(&id).is_ok_and(|has_copy| !has_copy) {
                let _ = self.forget(&id);
            }
        }
    }

    /// Puts a canvas into a file that the person has chosen. From now on, changes go there.
    fn save_to(&self, canvas: &Canvas, path: &Path) -> Result<()> {
        self.save_copy(canvas, &canvas.updated_at)?;
        write(path, portable::export(canvas, &self.files(&canvas.id)?)?.as_bytes())?;
        let path = path.canonicalize()?;
        // A canvas that had this file before stays in the app and does not write to it any more.
        if let Some(other) = self.canvas_at(&path).filter(|other| *other != canvas.id) {
            remove(&self.home_file(&other)?)?;
        }
        self.write_home(&canvas.id, &Home { file_id: Some(canvas.id.clone()), stamp: stamp(&path), bookmark: bookmark(&path), path, content: Some(self.content(canvas)?), is_behind: false, opened_at: now() })
    }

    pub(crate) fn original(&self, id: &str) -> Option<Original> {
        let home = self.home(id).ok()??;
        home.check_file().ok()?;
        let file = fs::File::open(&home.path).ok()?;
        Some(Original { file, home })
    }

    pub(crate) fn changed_since_open(&self, id: &str, original: &Original) -> bool {
        self.home(id).ok().flatten().is_some_and(|home| home.content != original.home.content)
    }

    pub(crate) fn revert(&self, id: &str, original: &Original) -> Result<()> {
        use io::{Read, Seek};
        let _turn = self.turn_now().context("An agent is saving the canvas. Try again.")?;
        let home = self.home(id)?.context("The canvas no longer has a file.")?;
        home.check_file()?;
        if home.is_behind || home.path != original.home.path {
            bail!("The file changed. Close it again to review your changes.");
        }
        let mut bytes = vec![];
        let mut file = &original.file;
        file.rewind()?;
        file.read_to_end(&mut bytes)?;
        self.close(id)?;
        replace(&home, &bytes)?;
        remove(&self.summary(id)?)?;
        // On the next open, reconcile local drafts with the restored file as for any external edit.
        self.write_home(id, &Home { file_id: original.home.file_id.clone(), stamp: None, content: original.home.content.clone(), bookmark: bookmark(&home.path), ..home })
    }

    /// The file that a canvas belongs to. A new canvas has none.
    pub fn file_of(&self, id: &str) -> Option<PathBuf> {
        Some(self.home(id).ok()??.path)
    }

    /// The canvas of a file that was opened before.
    pub fn canvas_at(&self, path: &Path) -> Option<String> {
        let path = path.canonicalize().ok()?;
        self.homes().into_iter().find(|(id, home)| home.path == path && self.exists(id)).map(|(id, _)| id)
    }

    /// The files that were opened last, the last one first.
    pub fn recent(&self) -> Vec<PathBuf> {
        let mut homes = self.homes();
        homes.sort_by_key(|(_, home)| std::cmp::Reverse(home.opened_at));
        homes.into_iter().map(|(_, home)| home.path).filter(|path| path.exists()).take(MOST_RECENT).collect()
    }

    fn homes(&self) -> Vec<(String, Home)> {
        let names = fs::read_dir(self.canvases.join("homes")).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
        names.filter_map(|name| name.strip_suffix(".json").map(str::to_string)).filter_map(|id| self.home(&id).ok().flatten().map(|home| (id, home))).collect()
    }

    fn home_file(&self, id: &str) -> Result<PathBuf> {
        Ok(self.canvases.join("homes").join(format!("{}.json", check_id(id)?)))
    }

    fn home(&self, id: &str) -> Result<Option<Home>> {
        let saved = fs::read(self.home_file(id)?).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let text = |saved: &Value, name: &str| saved[name].as_str().map(str::to_string);
        Ok(saved.and_then(|saved| {
            let (path, bookmark) = (PathBuf::from(text(&saved, "path")?), text(&saved, "bookmark"));
            let path = if path.exists() { path } else { bookmark.as_deref().and_then(follow).unwrap_or(path) };
            Some(Home { path, bookmark, file_id: text(&saved, "file_id"), stamp: text(&saved, "stamp"), content: text(&saved, "content"), is_behind: saved["is_behind"] == true, opened_at: saved["opened_at"].as_u64().unwrap_or_default() })
        }))
    }

    fn write_home(&self, id: &str, home: &Home) -> Result<()> {
        let path = home.path.to_str().context("The name of the file has letters that cannot be saved.")?;
        write(&self.home_file(id)?, json!({ "path": path, "file_id": home.file_id, "stamp": home.stamp, "content": home.content, "is_behind": home.is_behind, "opened_at": home.opened_at, "bookmark": home.bookmark }).to_string().as_bytes())
    }

    fn save_copy(&self, canvas: &Canvas, updated_at: &Value) -> Result<()> {
        // Until the file is written, the copy is the newer one, even if Save As fails. The file does not change with the state.
        if let Some(home) = self.home(&canvas.id)?.filter(|home| !home.is_behind)
            && home.content != Some(self.content(canvas)?)
        {
            self.write_home(&canvas.id, &Home { is_behind: true, ..home })?;
        }
        self.write_copy(canvas, updated_at)?;
        remove(&self.view(&canvas.id)?)
    }

    fn write_copy(&self, canvas: &Canvas, updated_at: &Value) -> Result<()> {
        let (working_copy, summary_file) = (self.working_copy(&canvas.id)?, self.summary(&canvas.id)?);
        // The list must never know more than the working copy, so the old summary goes first.
        remove(&summary_file)?;
        write(&working_copy, Saved::of(canvas, updated_at).into_copy().to_string().as_bytes())?;
        write(&summary_file, summary(canvas, updated_at).to_string().as_bytes())
    }

    pub fn save_view(&self, id: &str, view_state: &Value) -> Result<()> {
        write(&self.view(id)?, json!({ "book_id": id, "view_state": view_state }).to_string().as_bytes())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        for path in [self.working_copy(id)?, self.summary(id)?, self.state(id)?, self.view(id)?, self.home_file(id)?] {
            remove(&path)?;
        }
        remove_folder(&self.assets(id)?)
    }

    /// Where a file of a canvas is. It may not exist.
    pub fn asset(&self, id: &str, name: &str) -> Result<PathBuf> {
        Ok(self.assets(id)?.join(assets::check_name(name, "asset name")?))
    }

    pub fn put_asset(&self, id: &str, name: &str, bytes: &[u8]) -> Result<()> {
        if bytes.len() > assets::size_limit(name) {
            bail!("asset {name} exceeds {} MB", assets::size_limit(name) / 1024 / 1024);
        }
        let path = self.asset(id, name)?;
        if path.exists() {
            bail!("Asset {name} already exists");
        }
        self.check_room(id, &[(name, bytes.len())])?;
        write(&path, bytes)
    }

    /// Writes a file of a canvas over the one that has its name.
    pub fn replace_asset(&self, id: &str, name: &str, bytes: &[u8]) -> Result<()> {
        write(&self.asset(id, name)?, bytes)
    }

    pub fn delete_asset(&self, id: &str, name: &str) -> Result<()> {
        remove(&self.asset(id, name)?)
    }

    pub fn files(&self, id: &str) -> Result<Files> {
        let entries = match fs::read_dir(self.assets(id)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Files::new()),
            entries => entries?,
        };
        let mut files = Files::new();
        for entry in entries {
            let entry = entry?;
            if let Ok(name) = entry.file_name().into_string()
                && assets::check_name(&name, "").is_ok()
            {
                files.insert(name, fs::read(entry.path())?);
            }
        }
        Ok(files)
    }

    /// Starts a canvas with what a snapshot or a `.canvas` text has.
    pub fn import(&self, text: &str) -> Result<Canvas> {
        let (mut canvas, files) = portable::import(text)?;
        canvas.id = portable::free_id(canvas.id, |id| self.id_taken(id));
        if let Err(error) = self.unpack(&mut canvas, &files) {
            let _ = self.delete(&canvas.id);
            return Err(error);
        }
        Ok(canvas)
    }

    pub fn export(&self, id: &str) -> Result<String> {
        let canvas = self.load(id)?.context("That canvas no longer exists.")?;
        portable::export(&canvas, &self.files(id)?)
    }
}

/// Choices that are not part of a canvas: a name and a text for each.
impl Store {
    pub fn preferences(&self) -> Map<String, Value> {
        let saved = fs::read(self.folder.join("preferences.json")).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let values = saved.filter(|saved| saved["version"] == 1).map(|mut saved| saved["values"].take());
        values.and_then(|values| values.as_object().cloned()).unwrap_or_default()
    }

    /// Changes one choice, or removes it.
    pub fn set_preference(&self, name: &str, value: Option<&str>) -> Result<()> {
        // Each change reads the file and writes it again, so two at once would lose one.
        static CHANGING: Mutex<()> = Mutex::new(());
        let _changing = CHANGING.lock();
        let mut values = self.preferences();
        match value {
            Some(value) => drop(values.insert(name.to_string(), value.into())),
            None => drop(values.shift_remove(name)),
        }
        write(&self.folder.join("preferences.json"), json!({ "version": 1, "values": values }).to_string().as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Ask, Update};
    use std::sync::Arc;

    pub fn temporary() -> Store {
        Store::at(std::env::temp_dir().join(format!("commonplace-test-{}", ids::short())))
    }

    #[test]
    fn unsent_words_and_pictures_survive_close_without_touching_the_file() {
        use crate::book::versions::Field;
        let store = temporary();
        let path = file(&store, "");
        let mut canvas = Canvas::new("Title", "Done", None);
        store.save_to(&canvas, &path).unwrap();
        let original = fs::read(&path).unwrap();
        store.put_asset(&canvas.id, "draft.png", b"picture").unwrap();
        canvas.set_unsent(Field::Reader, "Private ![](asset:draft.png)");
        store.save(&canvas, &ids::now().into()).unwrap();
        store.release(&canvas.id).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(!store.has_copy(&canvas.id).unwrap());
        let again = store.open_file(&path).unwrap();
        assert_eq!(again.unsent(Field::Reader), canvas.unsent(Field::Reader));
        assert_eq!(store.files(&again.id).unwrap()["draft.png"], b"picture");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_saved_canvas_comes_back_with_the_last_place() {
        let store = temporary();
        let mut canvas = Canvas::new("Title", "# Text", None);
        store.save(&canvas, &ids::now().into()).unwrap();
        canvas.set_view_state(&json!({ "mode": "canvas", "node_id": canvas.root_id, "view": { "x": 4, "y": 5.5, "scale": 1 } }));
        store.save_view(&canvas.id, &canvas.state.view_state).unwrap();
        assert_eq!(store.load(&canvas.id).unwrap().unwrap(), canvas);
        assert_eq!(store.list().iter().map(|s| (s.title.as_str(), s.count)).collect::<Vec<_>>(), [("Title", 1)]);
        assert!(store.load("missing").unwrap().is_none() && store.load("../x").is_err());
        store.delete(&canvas.id).unwrap();
        assert!(store.list().is_empty() && store.load(&canvas.id).unwrap().is_none());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_closed_canvas_leaves_only_its_file_and_comes_back_as_it_was() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        // The place where the person was is not in the file.
        let root = canvas.root_id.clone();
        canvas.set_view_state(&json!({ "mode": "canvas", "node_id": root, "view": { "x": 4, "y": 5.5, "scale": 1 } }));
        store.save_view(&canvas.id, &canvas.state.view_state).unwrap();
        let (before, files, list) = (store.load(&canvas.id).unwrap().unwrap(), store.files(&canvas.id).unwrap(), store.list());
        store.release(&canvas.id).unwrap();
        assert!(!store.has_copy(&canvas.id).unwrap() && store.files(&canvas.id).unwrap().is_empty());
        assert_eq!((list.len(), store.list()), (1, list), "agents still find it");
        let again = store.load(&canvas.id).unwrap().unwrap();
        assert_eq!((again.state.view_state.clone(), again.documents.clone(), again.id.clone()), (before.state.view_state, before.documents, before.id));
        assert_eq!(store.files(&canvas.id).unwrap(), files);
        // A canvas without a file, or with changes that are not in it, is not taken away.
        let draft = store.import(include_str!("../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
        fs::write(&path, "{}").unwrap();
        assert!(store.save(&again, &ids::now().into()).is_err());
        let loads = store.canvases.join("loads");
        fs::create_dir(&loads).unwrap();
        store.tidy();
        assert!(!loads.exists(), "nothing remembers which pictures were loaded");
        let mut drafts = store.drafts();
        drafts.sort();
        assert_eq!((drafts, store.has_copy(&again.id).unwrap()), (vec![again.id.clone(), draft.id], true));
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_canvas_whose_file_is_gone_is_a_draft_again() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let canvas = store.open_file(&path).unwrap();
        assert!(store.is_safe(&canvas.id) && store.drafts().is_empty());
        fs::remove_file(&path).unwrap();
        assert_eq!((store.is_safe(&canvas.id), store.drafts()), (false, vec![canvas.id.clone()]));
        fs::write(&path, "{}").unwrap();
        assert!(!store.is_safe(&canvas.id), "another app wrote it");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn saving_a_snapshot_imported_while_the_original_is_away_leaves_the_original_alone() {
        let store = temporary();
        let canvas = Canvas::new("Original", "Text", None);
        let path = file(&store, "");
        store.save_to(&canvas, &path).unwrap();
        let snapshot = portable::snapshot(&canvas, &Files::new());
        store.release(&canvas.id).unwrap();
        let original = fs::read(&path).unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        fs::remove_file(&path).unwrap();
        assert!(!store.exists(&canvas.id));
        let mut imported = store.import(&snapshot).unwrap();
        fs::write(&path, &original).unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        move_root(&mut imported, 70.);
        store.save(&imported, &ids::now().into()).unwrap();
        assert!(
            fs::read(&path).unwrap() == original,
            "saving the import overwrote the original"
        );
        assert_ne!(imported.id, canvas.id);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn opening_a_copy_while_the_original_is_away_keeps_my_place_in_the_original() {
        let store = temporary();
        let path = file(
            &store,
            include_str!("../tests/fixtures/corpus/01-empty-root.canvas"),
        );
        let mut canvas = store.open_file(&path).unwrap();
        canvas.set_view_state(&json!({ "mode": "canvas", "node_id": canvas.root_id, "view": { "x": 4, "y": 5.5, "scale": 1 } }));
        store.save_view(&canvas.id, &canvas.state.view_state).unwrap();
        store.release(&canvas.id).unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        let copy = path.with_file_name("copy.canvas");
        fs::copy(&path, &copy).unwrap();
        fs::remove_file(&path).unwrap();
        let other = store.open_file(&copy).unwrap();
        store.save(&other, &ids::now().into()).unwrap();
        fs::write(
            &path,
            include_bytes!("../tests/fixtures/corpus/01-empty-root.canvas"),
        )
        .unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(store.open_file(&path).unwrap().state.view_state, canvas.state.view_state);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_closed_canvas_lists_the_title_and_count_of_its_replacement() {
        let store = temporary();
        let path = file(
            &store,
            include_str!("../tests/fixtures/corpus/01-empty-root.canvas"),
        );
        let id = store.open_file(&path).unwrap().id;
        store.release(&id).unwrap();
        let original = fs::read(&path).unwrap();
        let modified = path.metadata().unwrap().modified().unwrap();
        fs::write(
            &path,
            include_str!("../tests/fixtures/corpus/05-deep-lineage.canvas").replace("corpus-deep", "corpus-empty"),
        )
        .unwrap();
        let listed = store.list();
        assert_eq!(
            (listed[0].title.as_str(), listed[0].count),
            ("Deep lineage", 7)
        );
        assert_eq!(listed[0].id, id);
        fs::write(&path, original).unwrap();
        fs::File::open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(store.list()[0].title, "Empty root");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn importing_the_same_file_twice_makes_two_canvases() {
        let store = temporary();
        let text = include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas");
        let (first, second) = (store.import(text).unwrap(), store.import(text).unwrap());
        assert_eq!(first.id, "corpus-assets");
        assert_ne!(first.id, second.id);
        assert_eq!(store.files(&first.id).unwrap(), store.files(&second.id).unwrap());
        assert_eq!(store.files(&first.id).unwrap().len(), 2);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    /// A file of the person, outside the folder of the app.
    fn file(store: &Store, text: &str) -> PathBuf {
        let path = store.folder().join("Documents/river.canvas");
        write(&path, text.as_bytes()).unwrap();
        path
    }

    fn move_root(canvas: &mut Canvas, x: f64) {
        canvas.update(&canvas.root_id.clone(), Update { position: Some((x, 0.)), ..Default::default() });
    }

    fn root_x(path: &Path) -> f64 {
        let (canvas, _) = portable::import(&fs::read_to_string(path).unwrap()).unwrap();
        canvas.documents[&canvas.root_id].position.0
    }

    #[test]
    fn a_file_is_changed_in_its_place_with_its_pictures() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        move_root(&mut canvas, 70.);
        store.save(&canvas, &ids::now().into()).unwrap();
        assert_eq!(root_x(&path), 70.);
        assert_eq!(portable::import(&fs::read_to_string(&path).unwrap()).unwrap().1, store.files(&canvas.id).unwrap());
        // A second look at the same file is the same canvas.
        assert_eq!((store.canvas_at(&path), store.open_file(&path).unwrap().id), (Some(canvas.id.clone()), canvas.id.clone()));
        // Deleting the copy of the app leaves the file alone.
        store.delete(&canvas.id).unwrap();
        assert!(path.exists() && store.canvas_at(&path).is_none());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn only_a_file_of_this_app_still_has_the_question_that_waits_for_its_passage() {
        let mut canvas = Canvas::new("Title", "Text", None);
        let root = canvas.root_id.clone();
        let mut ask = |id: &str, parent: &str, words: &str| {
            let anchor = if words.is_empty() { Value::Null } else { json!({ "offset_start": 4, "offset_end": 11 }) };
            canvas.ask(Ask { document_id: id.into(), parent_id: Some(parent.into()), question: "Why?".into(), selected_text: words.into(), anchor, ..Default::default() }, "1").unwrap();
            canvas.answer(id, None, Some("All rabbits can dig."), None);
        };
        ask("a", &root, "");
        ask("b", "a", "rabbits");
        canvas.ask_again("a", true);
        canvas.begin_ready("2");
        canvas.answer("a", None, Some("Many cats sleep."), None);
        canvas.set_passage("b", None, None);
        let is_waiting = |canvas: &Canvas| canvas.asking("b").is_some_and(|asking| asking.is_waiting());
        assert!(is_waiting(&canvas));

        let store = temporary();
        let path = file(&store, "");
        store.save_to(&canvas, &path).unwrap();
        store.release(&canvas.id).unwrap();
        assert!(is_waiting(&store.open_file(&path).unwrap()), "the person can still select the passage");
        let other = temporary();
        for _ in 0..2 {
            let read = other.open_file(&path).unwrap();
            assert!(!is_waiting(&read), "someone else did not ask for it, also when they open it again");
            other.release(&read.id).unwrap();
        }
        // After a change of their own, a question that waits is theirs.
        let mut theirs = other.open_file(&path).unwrap();
        theirs.ask_again("b", false);
        other.save(&theirs, &ids::now().into()).unwrap();
        other.release(&theirs.id).unwrap();
        let is_kept = |canvas: &Canvas| canvas.asking("b").is_some();
        assert_eq!(is_kept(&other.open_file(&path).unwrap()), is_kept(&theirs));
        [store, other].iter().for_each(|store| fs::remove_dir_all(store.folder()).unwrap());
    }

    #[test]
    fn a_clean_copy_follows_the_file_under_the_same_id() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let id = store.open_file(&path).unwrap().id;
        store.release(&id).unwrap();
        let agent = Store::at(store.folder().to_owned());
        agent.load(&id).unwrap().unwrap();
        let same_id = include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas").replace("corpus-assets", "corpus-empty");
        assert!(same_id.contains("corpus-empty"));
        fs::write(&path, same_id).unwrap();
        assert!(store.drafts().is_empty());
        let read = agent.load(&id).unwrap().unwrap();
        assert_eq!((read.id, agent.files(&id).unwrap().len()), (id.clone(), 2));
        fs::write(&path, include_str!("../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
        assert_eq!(store.open_file(&path).unwrap().id, id);
        assert!(store.drafts().is_empty() && store.files(&id).unwrap().is_empty());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn another_canvas_in_the_place_of_a_file_gets_its_own_id() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let old = store.open_file(&path).unwrap();
        store.tidy();
        fs::write(&path, include_str!("../tests/fixtures/corpus/05-deep-lineage.canvas")).unwrap();
        assert!(store.list().is_empty(), "nobody has opened the new canvas yet");
        assert!(store.load(&old.id).unwrap().is_none());
        assert_eq!(store.open_file(&path).unwrap().id, "corpus-deep");
        assert!(!store.exists(&old.id) && store.load("corpus-deep").unwrap().is_some());
        // So does one that no Commonplace has written.
        store.tidy();
        fs::write(&path, r#"{"nodes":[],"edges":[]}"#).unwrap();
        assert!(store.load("corpus-deep").unwrap().is_none());
        let plain = store.open_file(&path).unwrap().id;
        // Only the place tells such files apart, so a change by its own app keeps the id.
        store.tidy();
        fs::write(&path, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
        assert_eq!(store.load(&plain).unwrap().unwrap().documents.len(), 1);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_parked_canvas_cannot_overwrite_a_file_changed_while_it_was_closed() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas"));
        let mut parked = store.open_file(&path).unwrap();
        let mut other = parked.clone();
        move_root(&mut other, 50.);
        fs::write(&path, portable::export(&other, &store.files(&parked.id).unwrap()).unwrap()).unwrap();
        let reopened = store.keeping(vec![parked.id.clone()]).open_file(&path).unwrap();
        move_root(&mut parked, 70.);
        store.save(&parked, &parked.updated_at).unwrap();
        assert_eq!(root_x(&path), 50.);
        assert_ne!(parked.id, reopened.id);
        assert!(store.file_of(&parked.id).is_none());
        assert_eq!(store.files(&parked.id).unwrap(), store.files(&reopened.id).unwrap());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn what_another_app_wrote_to_a_file_is_never_overwritten() {
        let store = temporary();
        let path = file(&store, r#"{"nodes":[{"id":"a","type":"text","text":"Mine","x":0,"y":0,"width":300,"height":200,"other":1}],"edges":[]}"#);
        let mut canvas = store.open_file(&path).unwrap();
        let theirs = r#"{"nodes":[{"id":"a","type":"text","text":"Theirs","x":5,"y":0,"width":300,"height":200}],"edges":[]}"#;
        fs::write(&path, theirs).unwrap();
        move_root(&mut canvas, 70.);
        let error = store.save(&canvas, &ids::now().into()).unwrap_err().to_string();
        assert!(error.contains("river.canvas") && fs::read_to_string(&path).unwrap() == theirs, "{error}");
        // The file opens as it is now, and the own changes stay in a canvas without a file.
        let reopened = store.open_file(&path).unwrap();
        assert_eq!(reopened.documents[&reopened.root_id].markdown, "Theirs");
        assert_eq!((store.load(&canvas.id).unwrap().unwrap().documents["a"].position.0, store.canvas_at(&path)), (70., Some(reopened.id)));
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_canvas_gets_a_file_and_moves_to_another() {
        let store = temporary();
        let saver = Saver::new(store.clone(), |_| {});
        let mut canvas = store.import(include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas")).unwrap();
        assert!(store.file_of(&canvas.id).is_none());
        let [first, second] = ["first", "second"].map(|name| store.folder().join(format!("Documents/{name}.canvas")));
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        saver.save_to(canvas.clone(), first.clone()).recv().unwrap().unwrap();
        move_root(&mut canvas, 70.);
        saver.save(canvas.clone(), false);
        assert!(saver.flush().is_none());
        assert_eq!((root_x(&first), store.file_of(&canvas.id)), (70., Some(first.canonicalize().unwrap())));
        // The second file takes the place of what was there, and the first one stays as it was.
        fs::write(&second, "old").unwrap();
        move_root(&mut canvas, 90.);
        saver.save_to(canvas.clone(), second.clone()).recv().unwrap().unwrap();
        assert_eq!((root_x(&first), root_x(&second)), (70., 90.));
        // Another canvas that had this file does not write to it any more.
        let other = store.import(include_str!("../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
        saver.save_to(other.clone(), second.clone()).recv().unwrap().unwrap();
        assert_eq!((store.file_of(&canvas.id), store.canvas_at(&second)), (None, Some(other.id)));
        // A place that cannot be written changes nothing.
        assert!(saver.save_to(canvas.clone(), "/dev/null/a.canvas".into()).recv().unwrap().is_err() && store.file_of(&canvas.id).is_none());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn the_file_that_was_opened_last_comes_first() {
        let store = temporary();
        let place = |name: &str| store.folder().canonicalize().unwrap().join("Documents").join(name);
        file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let mut names: Vec<String> = (0..12).map(|at| format!("{at}.canvas")).collect();
        for name in &names {
            fs::copy(place("river.canvas"), place(name)).unwrap();
            store.open_file(&place(name)).unwrap();
        }
        store.open_file(&place("5.canvas")).unwrap();
        fs::remove_file(place("11.canvas")).unwrap();
        names.retain(|name| !["5.canvas", "11.canvas"].contains(&name.as_str()));
        names.push("5.canvas".into());
        let expected: Vec<PathBuf> = names.iter().rev().take(10).map(|name| place(name)).collect();
        assert_eq!(store.recent(), expected);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn only_closed_files_opened_long_ago_are_forgotten() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let home = |opened_at: usize, is_behind| Home { path: path.clone(), file_id: None, content: None, stamp: stamp(&path), is_behind, opened_at: opened_at as u64, bookmark: None };
        for at in 0..MOST_KNOWN + 3 {
            store.write_home(&format!("b{at}"), &home(at, at == 1)).unwrap();
        }
        // The second one was not saved, and the third one is open.
        let mut canvas = Canvas::new("Open", "Text", None);
        canvas.id = "b2".into();
        store.write_copy(&canvas, &ids::now().into()).unwrap();
        store.forget_oldest();
        assert_eq!(["b0", "b1", "b2", "b3"].map(|id| store.file_of(id).is_some()), [false, true, true, true]);
        assert!(path.exists());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_canvas_follows_its_file_to_another_folder_but_not_to_the_trash() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        // The app writes the file before the person moves it, which gives it another place on the disk.
        store.save(&canvas, &ids::now().into()).unwrap();
        let moved = store.folder().canonicalize().unwrap().join("Trips/water.canvas");
        fs::create_dir_all(moved.parent().unwrap()).unwrap();
        fs::rename(&path, &moved).unwrap();
        move_root(&mut canvas, 70.);
        store.save(&canvas, &ids::now().into()).unwrap();
        assert_eq!((root_x(&moved), path.exists(), store.file_of(&canvas.id)), (70., false, Some(moved.clone())));
        assert_eq!((store.open_file(&moved).unwrap().id, store.recent()), (canvas.id.clone(), vec![moved.clone()]));
        let trash = store.folder().join(".Trash/water.canvas");
        fs::create_dir_all(trash.parent().unwrap()).unwrap();
        fs::rename(&moved, &trash).unwrap();
        move_root(&mut canvas, 90.);
        assert!(store.save(&canvas, &ids::now().into()).is_err() && root_x(&trash) == 70.);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_file_keeps_its_tags() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let xattr = |arguments: &[&str]| std::process::Command::new("xattr").args(arguments).arg(&path).output().unwrap();
        assert!(xattr(&["-w", "com.apple.metadata:_kMDItemUserTags", "(Red)"]).status.success());
        let mut canvas = store.open_file(&path).unwrap();
        move_root(&mut canvas, 70.);
        store.save(&canvas, &ids::now().into()).unwrap();
        assert_eq!((root_x(&path), xattr(&["-p", "com.apple.metadata:_kMDItemUserTags"]).stdout), (70., b"(Red)\n".to_vec()));
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_file_that_is_gone_is_not_made_again() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let canvas = store.open_file(&path).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(store.save(&canvas, &ids::now().into()).is_err() && !path.exists());
        assert!(store.load(&canvas.id).unwrap().is_some(), "the app still has it");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn changes_that_a_crash_kept_from_the_file_are_there_again() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        move_root(&mut canvas, 70.);
        // The app ended after its own copy was written and before the file was.
        store.write_home(&canvas.id, &Home { is_behind: true, ..store.home(&canvas.id).unwrap().unwrap() }).unwrap();
        store.save_copy(&canvas, &ids::now().into()).unwrap();
        let again = store.open_file(&path).unwrap();
        assert_eq!((again.id.as_str(), root_x(&path)), (canvas.id.as_str(), 70.));
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_flush_writes_what_a_crash_kept_from_the_file_but_not_over_another_app() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        let saver = Saver::new(store.clone(), |_| {});
        move_root(&mut canvas, 70.);
        store.save_copy(&canvas, &ids::now().into()).unwrap();
        assert_eq!(saver.flush_for(Some(canvas.id.clone())), None);
        assert_eq!((root_x(&path), store.is_safe(&canvas.id)), (70., true));
        store.save_copy(&canvas, &ids::now().into()).unwrap();
        fs::write(&path, "Theirs").unwrap();
        saver.flush_for(Some(canvas.id.clone()));
        assert_eq!((fs::read_to_string(&path).unwrap().as_str(), store.is_safe(&canvas.id)), ("Theirs", false));
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_save_that_must_not_reach_the_file_leaves_its_folder_alone() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let canvas = store.open_file(&path).unwrap();
        fs::write(&path, "Theirs").unwrap();
        let folder = path.parent().unwrap();
        let before = folder.metadata().unwrap().modified().unwrap();
        assert!(store.save(&canvas, &ids::now().into()).unwrap_err().to_string().starts_with("Another app changed"));
        assert_eq!(folder.metadata().unwrap().modified().unwrap(), before, "not even for a moment");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn nobody_cleans_up_behind_an_agent_that_is_still_writing() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas"));
        let canvas = store.open_file(&path).unwrap();
        let turn = store.wait_for_turn().unwrap();
        store.tidy();
        assert_eq!(store.files(&canvas.id).unwrap().len(), 2);
        std::thread::scope(|scope| {
            // The thread that saves must not wait either, because the main thread can wait for it.
            let start = Instant::now();
            scope.spawn(|| store.release(&canvas.id).unwrap()).join().unwrap();
            assert!(start.elapsed() < Duration::from_secs(1));
        });
        assert_eq!(store.files(&canvas.id).unwrap().len(), 2);
        drop(turn);
        assert_eq!(store.load(&canvas.id).unwrap().unwrap(), canvas);
        // A program that another test starts at this moment holds a copy of the turn until it runs, and then nothing is tidied.
        let start = Instant::now();
        while !store.files(&canvas.id).unwrap().is_empty() && start.elapsed() < Duration::from_secs(2) {
            store.tidy();
        }
        assert!(store.files(&canvas.id).unwrap().is_empty());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_file_that_was_just_opened_is_the_same_as_its_working_copy() {
        // The last one is what other apps write. It has neither an id nor a date.
        let plain = std::env::temp_dir().join(format!("{}.canvas", ids::uuid()));
        fs::write(&plain, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
        for entry in fs::read_dir("tests/fixtures/corpus").unwrap().map(|entry| entry.unwrap().path()).chain([plain.clone()]) {
            let store = temporary();
            let Ok(text) = fs::read_to_string(entry) else { continue };
            let path = file(&store, &text);
            let Ok(canvas) = store.open_file(&path) else { continue };
            assert!(store.is_current(&canvas));
            let copy = store.load_copy(&canvas.id).unwrap().unwrap();
            assert_eq!((&copy, &copy.updated_at), (&canvas, &canvas.updated_at));
            fs::remove_dir_all(store.folder()).unwrap();
        }
    }

    #[test]
    fn a_file_that_only_an_agent_reads_does_not_come_first_in_open_recent() {
        let store = temporary();
        let ids = [0, 1].map(|at| {
            let path = store.folder().join(format!("{at}.canvas"));
            write(&path, include_str!("../tests/fixtures/corpus/01-empty-root.canvas").replace("corpus-empty", &format!("b{at}")).as_bytes()).unwrap();
            store.open_file(&path).unwrap().id
        });
        store.tidy();
        let before = store.recent();
        store.load(&ids[0]).unwrap().unwrap();
        assert_eq!(store.recent(), before);
        store.open_file(&before[1]).unwrap();
        assert_eq!(store.recent()[0], before[1]);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn the_first_start_does_not_wait_for_anybody() {
        let (store, start) = (temporary(), Instant::now());
        assert!(store.turn_soon().is_some() && start.elapsed() < LONGEST_WAIT);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_copy_that_cannot_be_reached_is_not_put_aside() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let canvas = store.open_file(&path).unwrap();
        let copy = store.working_copy(&canvas.id).unwrap();
        fs::remove_file(&copy).unwrap();
        fs::create_dir(&copy).unwrap();
        assert!(store.load(&canvas.id).is_err() && store.open_file(&path).is_err());
        assert!(copy.exists() && !copy.with_extension("damaged").exists());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_damaged_working_copy_does_not_keep_the_file_from_opening() {
        for changed_elsewhere in [false, true] {
            let store = temporary();
            let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
            let mut canvas = store.open_file(&path).unwrap();
            store.save_copy(&canvas, &ids::now().into()).unwrap();
            // The Mac lost power while the copy was written.
            let copy = store.working_copy(&canvas.id).unwrap();
            fs::write(&copy, "{\"nodes\":[{").unwrap();
            if changed_elsewhere {
                move_root(&mut canvas, 70.);
                fs::write(&path, portable::export(&canvas, &Files::new()).unwrap()).unwrap();
            }
            assert!(store.load(&canvas.id).unwrap().is_some());
            assert_eq!(store.open_file(&path).unwrap().id, canvas.id);
            assert_eq!(fs::read_to_string(copy.with_extension("damaged")).unwrap(), "{\"nodes\":[{");
            assert!(store.drafts().is_empty());
            assert_eq!((store.take_damaged(), store.take_damaged()), (Some(copy.with_extension("damaged")), None));
            // Without changes of its own, a damaged copy is nobody's concern.
            let clean = store.working_copy(&store.open_file(&path).unwrap().id).unwrap();
            fs::write(clean, "{").unwrap();
            assert!(store.open_file(&path).is_ok() && store.take_damaged().is_none());
            fs::remove_dir_all(store.folder()).unwrap();
        }
    }

    #[test]
    fn the_last_of_many_changes_is_saved() {
        let store = temporary();
        let errors = Arc::new(Mutex::new(vec![]));
        let seen = errors.clone();
        let saver = Saver::new(store.clone(), move |error| seen.lock().unwrap().extend(error));
        let mut canvas = Canvas::new("Title", "text", None);
        for step in 0..50 {
            canvas.update(&canvas.root_id.clone(), Update { position: Some((step as f64, 0.)), ..Default::default() });
            saver.save(canvas.clone(), false);
        }
        saver.flush();
        assert_eq!(store.load(&canvas.id).unwrap().unwrap().documents[&canvas.root_id].position.0, 49.);
        assert!(errors.lock().unwrap().is_empty());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn failed_canvas_retries() {
        let store = temporary();
        let saver = Saver::new(store.clone(), |_| {});
        let a = Canvas::new("A", "First", None);
        let b = Canvas::new("B", "Second", None);
        let blocked = store.working_copy(&a.id).unwrap();
        fs::create_dir_all(&blocked).unwrap();
        saver.save(a.clone(), false);
        assert!(saver.flush().is_some());
        saver.save(b.clone(), false);
        let error = saver.flush();
        assert_eq!(store.load(&b.id).unwrap().unwrap().title, "B");
        assert!(error.is_some());
        assert_eq!(saver.flush_for(Some(b.id.clone())), None);
        saver.release(&b.id);
        saver.save_to(b, store.folder().join("b.canvas")).recv().unwrap().unwrap();
        assert!(saver.flush().is_some());
        fs::remove_dir(blocked).unwrap();
        assert_eq!(saver.flush(), None);
        assert_eq!(store.load(&a.id).unwrap().unwrap().title, "A");
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn concurrent_file_change() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let mut canvas = store.open_file(&path).unwrap();
        move_root(&mut canvas, 70.);
        let pipe = store.asset(&canvas.id, "image.png").unwrap();
        fs::create_dir_all(pipe.parent().unwrap()).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
        // Opening the writer waits until the save reads the attachment.
        let other = path.clone();
        let writer = std::thread::spawn(move || {
            let _attachment = fs::File::create(pipe).unwrap();
            fs::write(other, "Theirs").unwrap();
        });
        let result = store.save(&canvas, &ids::now().into());
        writer.join().unwrap();
        assert_eq!(result.unwrap_err().to_string(), "Another app changed river.canvas. Choose Save As to keep your version in another file.");
        assert_eq!(fs::read_to_string(path).unwrap(), "Theirs");
        assert!(store.home(&canvas.id).unwrap().unwrap().is_behind);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn concurrent_opens_share_an_id() {
        let store = temporary();
        let path = file(&store, r#"{"nodes":[{"id":"a","type":"text","text":"River","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#);
        let start = std::sync::Barrier::new(2);
        let open = || {
            start.wait();
            store.open_file(&path).unwrap().id
        };
        std::thread::scope(|scope| {
            let other = scope.spawn(open);
            assert_eq!(open(), other.join().unwrap());
        });
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_file_over_the_asset_limit_keeps_the_working_copy() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/01-empty-root.canvas"));
        let original = fs::read(&path).unwrap();
        let mut canvas = store.open_file(&path).unwrap();
        for i in 0..201 {
            canvas.state.attachments.insert(format!("{i}.png"));
            store.replace_asset(&canvas.id, &format!("{i}.png"), b"picture").unwrap();
        }
        for save_as in [true, false] {
            canvas.title = format!("New {save_as}");
            let result = if save_as { store.save_to(&canvas, &path) } else { store.save(&canvas, &canvas.updated_at) };
            assert!(result.unwrap_err().to_string().contains("200 assets"));
            assert_eq!(fs::read(&path).unwrap(), original);
            assert!(!store.is_safe(&canvas.id));
            store.tidy();
            assert_eq!(store.load(&canvas.id).unwrap().unwrap().title, canvas.title);
        }
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_folder_error_leaves_the_pictures_in_the_file() {
        let store = temporary();
        let path = file(&store, include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas"));
        let original = fs::read(&path).unwrap();
        let canvas = store.open_file(&path).unwrap();
        let folder = store.assets(&canvas.id).unwrap();
        fs::rename(&folder, folder.with_extension("old")).unwrap();
        fs::write(folder, "not a folder").unwrap();
        assert!(store.save(&canvas, &canvas.updated_at).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
        fs::remove_dir_all(store.folder()).unwrap();
    }
}
