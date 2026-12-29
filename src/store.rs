//! One JSON Canvas file per document in the library.

use crate::book::{Book, assets, json_canvas, ids, portable, portable::Files};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
}

/// What the list of books shows, without reading the documents.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub updated_at: String,
    pub count: u64,
}

fn summary(book: &Book, updated_at: &Value) -> Value {
    json!({ "book_id": book.id, "title": book.title, "updated_at": updated_at, "node_count": book.nodes.len() })
}

fn read_summary(value: &Value) -> Option<Summary> {
    let text = |name: &str| value[name].as_str().map(str::to_string);
    Some(Summary { id: text("book_id")?, title: text("title")?, updated_at: text("updated_at").unwrap_or_default(), count: value["node_count"].as_u64()? })
}

/// Ids come from files, so one that could lead out of the folder is refused.
fn check_id(id: &str) -> Result<&str> {
    let is_safe = id.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if !is_safe {
        bail!("Invalid book id: {}", Value::from(id));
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

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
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
        Store { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    fn document(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join(format!("{}.canvas", check_id(id)?)))
    }

    fn summary(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join(format!("{}.summary.json", check_id(id)?)))
    }

    /// Where the person was, when only that changed since the document was saved.
    fn view(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join("views").join(format!("{}.json", check_id(id)?)))
    }

    /// Which texts may load pictures from the web.
    fn loads(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join("loads").join(format!("{}.json", check_id(id)?)))
    }

    fn assets(&self, id: &str) -> Result<PathBuf> {
        Ok(self.folder.join("assets").join(check_id(id)?))
    }

    pub fn exists(&self, id: &str) -> bool {
        self.is_saved(id).unwrap_or(false)
    }

    /// Like `exists`, but an id that is not possible is an error.
    pub fn is_saved(&self, id: &str) -> Result<bool> {
        Ok(self.document(id)?.exists())
    }

    /// Every book, the one that changed last first.
    pub fn list(&self) -> Vec<Summary> {
        let names = fs::read_dir(&self.folder).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
        let ids = names.filter_map(|name| Some(name.strip_suffix(".canvas")?.to_string()));
        let mut found: Vec<Summary> = ids.filter_map(|id| self.summarize(&id)).collect();
        found.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        found
    }

    fn summarize(&self, id: &str) -> Option<Summary> {
        let saved = fs::read(self.summary(id).ok()?).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        if let Some(summary) = saved.as_ref().and_then(read_summary) {
            return Some(summary);
        }
        let book = self.load(id).ok()??;
        let value = summary(&book, &book.updated_at);
        let _ = write(&self.summary(id).ok()?, value.to_string().as_bytes());
        read_summary(&value)
    }

    pub fn load(&self, id: &str) -> Result<Option<Book>> {
        let bytes = match fs::read(self.document(id)?) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            bytes => bytes?,
        };
        let mut book = json_canvas::read(serde_json::from_slice(&bytes)?)?;
        book.id = id.to_owned();
        let view = fs::read(self.view(id)?).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        if let Some(view) = view.filter(|view| view["book_id"] == id) {
            book.set_view_state(&view["view_state"]);
        }
        if let Some(loads) = fs::read(self.loads(id)?).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()) {
            book.read_loads(&loads);
        }
        Ok(Some(book))
    }

    pub fn save(&self, book: &Book, updated_at: &Value) -> Result<()> {
        let (document, summary_file) = (self.document(&book.id)?, self.summary(&book.id)?);
        // The list must never know more than the document, so the old summary goes first.
        remove(&summary_file)?;
        write(&document, json_canvas::write(book, updated_at).to_string().as_bytes())?;
        write(&summary_file, summary(book, updated_at).to_string().as_bytes())?;
        remove(&self.view(&book.id)?)
    }

    pub fn save_view(&self, id: &str, view_state: &Value) -> Result<()> {
        write(&self.view(id)?, json!({ "book_id": id, "view_state": view_state }).to_string().as_bytes())
    }

    pub fn save_loads(&self, book: &Book) -> Result<()> {
        write(&self.loads(&book.id)?, book.write_loads().to_string().as_bytes())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        for path in [self.document(id)?, self.summary(id)?, self.view(id)?, self.loads(id)?] {
            remove(&path)?;
        }
        match fs::remove_dir_all(self.assets(id)?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Takes a book out of the list. Its files stay on the disk until `forget_removed`, so that it can come back.
    pub fn set_aside(&self, id: &str) -> Result<()> {
        let places = self.aside(id)?;
        fs::create_dir_all(places[0].1.parent().expect("a file is in a folder"))?;
        for (from, to) in places {
            match fs::rename(&from, &to) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error).with_context(|| format!("{} could not be removed", from.display())),
                _ => {}
            }
        }
        remove(&self.summary(id)?)
    }

    pub fn bring_back(&self, id: &str) -> Result<()> {
        for (to, from) in self.aside(id)? {
            match fs::rename(&from, &to) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error).with_context(|| format!("{} could not be written", to.display())),
                _ => {}
            }
        }
        Ok(())
    }

    pub fn forget_removed(&self) {
        let _ = fs::remove_dir_all(self.folder.join("removed"));
    }

    /// Where the files of a book are, and where they wait after it was removed.
    fn aside(&self, id: &str) -> Result<[(PathBuf, PathBuf); 4]> {
        let folder = self.folder.join("removed").join(check_id(id)?);
        Ok([(self.document(id)?, folder.join("document.canvas")), (self.view(id)?, folder.join("view.json")), (self.loads(id)?, folder.join("loads.json")), (self.assets(id)?, folder.join("assets"))])
    }

    /// Where a file of a book is. It may not exist.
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
        write(&path, bytes)
    }

    /// Writes a file of a book over the one that has its name.
    pub fn replace_asset(&self, id: &str, name: &str, bytes: &[u8]) -> Result<()> {
        write(&self.asset(id, name)?, bytes)
    }

    pub fn delete_asset(&self, id: &str, name: &str) -> Result<()> {
        remove(&self.asset(id, name)?)
    }

    pub fn files(&self, id: &str) -> Result<Files> {
        let names = fs::read_dir(self.assets(id)?).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().into_string().ok());
        names.filter(|name| assets::check_name(name, "").is_ok()).map(|name| Ok((name.clone(), fs::read(self.asset(id, &name)?)?))).collect()
    }

    /// Adds a copy of a `.canvas` file or a snapshot.
    pub fn import(&self, text: &str) -> Result<Book> {
        let (mut book, files) = portable::import(text)?;
        portable::avoid_id(&mut book, |id| self.exists(id));
        // A file from elsewhere must not ask anything when it opens.
        book.cancel_imported_requests();
        let updated_at = if book.updated_at.is_string() { book.updated_at.clone() } else { ids::now().into() };
        let saved = self.save(&book, &updated_at).and_then(|()| files.iter().try_for_each(|(name, bytes)| self.put_asset(&book.id, name, bytes)));
        if let Err(error) = saved {
            let _ = self.delete(&book.id);
            return Err(error);
        }
        Ok(book)
    }

    pub fn export(&self, id: &str) -> Result<String> {
        let book = self.load(id)?.context("That book no longer exists.")?;
        Ok(portable::export(&book, &self.files(id)?))
    }
}

/// After a save failed, for example because the disk is full, the next try waits this long.
const RETRY: Duration = Duration::from_secs(2);

enum Job {
    /// The book as it is now, and whether only the place where the person was changed.
    Save(Box<Book>, bool),
    /// Which texts of the book may load pictures from the web.
    SaveLoads(Box<Book>),
    Flush(mpsc::Sender<Option<String>>),
}

/// Choices that are not part of a document, in the form of the original: a name and a text for each.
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

/// Saves on its own thread, so that the canvas never waits for the disk.
#[derive(Clone)]
pub struct Saver {
    jobs: mpsc::Sender<Job>,
}

impl Saver {
    /// `report` gets the error of every save that failed, and none after one that worked.
    pub fn new(store: Store, report: impl Fn(Option<anyhow::Error>) + Send + 'static) -> Saver {
        let (jobs, received) = mpsc::channel();
        std::thread::Builder::new().name("saver".into()).spawn(move || run(&store, &received, report)).expect("a thread can start");
        Saver { jobs }
    }

    pub fn save(&self, book: Book, is_only_view: bool) {
        let _ = self.jobs.send(Job::Save(Box::new(book), is_only_view));
    }

    pub fn save_loads(&self, book: Book) {
        let _ = self.jobs.send(Job::SaveLoads(Box::new(book)));
    }

    /// Returns when everything is on disk, or the error that kept it from there.
    pub fn flush(&self) -> Option<String> {
        let (done, wait) = mpsc::channel();
        let _ = self.jobs.send(Job::Flush(done));
        wait.recv().unwrap_or_else(|_| Some("The thread that saves has ended.".into()))
    }
}

fn run(store: &Store, jobs: &mpsc::Receiver<Job>, report: impl Fn(Option<anyhow::Error>)) {
    // The book to save, whether only its view changed, and when to save it.
    let mut waiting: Option<(Box<Book>, bool, Instant)> = None;
    let save = |waiting: &mut Option<(Box<Book>, bool, Instant)>| {
        let (book, is_only_view, _) = waiting.take()?;
        // A view alone is only worth something beside its document.
        let result = if is_only_view && store.exists(&book.id) { store.save_view(&book.id, &book.view_state) } else { store.save(&book, &ids::now().into()) };
        match result {
            Ok(()) => {
                report(None);
                None
            }
            Err(error) => {
                // The next save writes all of it again.
                *waiting = Some((book, false, Instant::now() + RETRY));
                let words = format!("{error:#}");
                report(Some(error));
                Some(words)
            }
        }
    };
    loop {
        // Everything that has arrived goes into one save.
        let job = match &waiting {
            None => jobs.recv().map_err(|_| mpsc::RecvTimeoutError::Disconnected),
            Some((_, _, not_before)) => jobs.recv_timeout(not_before.saturating_duration_since(Instant::now())),
        };
        match job {
            Ok(Job::Save(book, is_only_view)) => {
                if waiting.as_ref().is_some_and(|(before, ..)| before.id != book.id) {
                    save(&mut waiting);
                }
                let (was_only_view, not_before) = waiting.as_ref().map_or((true, Instant::now()), |(_, only, not_before)| (*only, *not_before));
                waiting = Some((book, is_only_view && was_only_view, not_before));
            }
            // Without this file the person is only asked again.
            Ok(Job::SaveLoads(book)) => drop(store.save_loads(&book)),
            Ok(Job::Flush(done)) => {
                let _ = done.send(save(&mut waiting));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => drop(save(&mut waiting)),
            Err(mpsc::RecvTimeoutError::Disconnected) => return drop(save(&mut waiting)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Update;
    use std::sync::Arc;

    pub fn temporary() -> Store {
        Store::at(std::env::temp_dir().join(format!("commonplace-test-{}", ids::short())))
    }

    #[test]
    fn a_saved_book_comes_back_with_the_last_place() {
        let store = temporary();
        let mut book = Book::new("Title", "# Text", None);
        store.save(&book, &ids::now().into()).unwrap();
        book.set_view_state(&json!({ "mode": "canvas", "node_id": book.root_id, "view": { "x": 4, "y": 5.5, "scale": 1 } }));
        store.save_view(&book.id, &book.view_state).unwrap();
        assert_eq!(store.load(&book.id).unwrap().unwrap(), book);
        assert_eq!(store.list().iter().map(|s| (s.title.as_str(), s.count)).collect::<Vec<_>>(), [("Title", 1)]);
        assert!(store.load("missing").unwrap().is_none() && store.load("../x").is_err());
        store.delete(&book.id).unwrap();
        assert!(store.list().is_empty() && store.load(&book.id).unwrap().is_none());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_removed_book_comes_back_whole_with_its_files() {
        let store = temporary();
        let mut book = store.import(include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas")).unwrap();
        // The click on "Load" goes away and comes back with the document.
        let root = book.root_id.clone();
        book.allow_pictures(&root, ["https://e.org/a.png".to_string()]);
        store.save_loads(&book).unwrap();
        assert!(!store.export(&book.id).unwrap().contains("https://e.org/a.png"));
        let (before, files, list) = (store.load(&book.id).unwrap(), store.files(&book.id).unwrap(), store.list());
        assert_eq!((list[0].title.as_str(), list[0].updated_at.as_str()), (book.title.as_str(), book.updated_at.as_str().unwrap()));
        store.set_aside(&book.id).unwrap();
        assert!(store.list().is_empty() && store.load(&book.id).unwrap().is_none() && store.files(&book.id).unwrap().is_empty());
        store.bring_back(&book.id).unwrap();
        assert_eq!((store.load(&book.id).unwrap(), store.files(&book.id).unwrap(), store.list()), (before, files, list));
        store.set_aside(&book.id).unwrap();
        store.forget_removed();
        store.bring_back(&book.id).unwrap();
        assert!(store.list().is_empty() && !store.loads(&book.id).unwrap().exists());
        store.save_loads(&book).unwrap();
        store.delete(&book.id).unwrap();
        assert!(!store.loads(&book.id).unwrap().exists());
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn importing_the_same_file_twice_makes_two_books() {
        let store = temporary();
        let text = include_str!("../tests/fixtures/corpus/04-assets-png-svg.canvas");
        let (first, second) = (store.import(text).unwrap(), store.import(text).unwrap());
        assert_eq!(first.id, "corpus-assets");
        assert_ne!(first.id, second.id);
        assert_eq!(store.files(&first.id).unwrap(), store.files(&second.id).unwrap());
        assert_eq!(store.files(&first.id).unwrap().len(), 2);
        fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn the_last_of_many_changes_is_saved() {
        let store = temporary();
        let errors = Arc::new(Mutex::new(vec![]));
        let seen = errors.clone();
        let saver = Saver::new(store.clone(), move |error| seen.lock().unwrap().extend(error));
        let mut book = Book::new("Title", "text", None);
        for step in 0..50 {
            book.update(&book.root_id.clone(), Update { position: Some((step as f64, 0.)), ..Default::default() });
            saver.save(book.clone(), false);
        }
        saver.flush();
        assert_eq!(store.load(&book.id).unwrap().unwrap().nodes[&book.root_id].position.0, 49.);
        assert!(errors.lock().unwrap().is_empty());
        fs::remove_dir_all(store.folder()).unwrap();
    }
}
