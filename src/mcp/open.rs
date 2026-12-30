//! Opening documents for an agent and answering its questions, as far as that happens outside the app: the agent's files are
//! checked and copied here, and the app is started when it does not run.

use super::{
    Call, check_base_url,
    socket::{App, Lost},
    stored::id,
};
use crate::{
    book::{Book, assets, ids, tools::Refusal},
    pdf::{Source, convert, draw::Document, page::Page},
    store::Store,
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

const MB: usize = 1024 * 1024;
const MOST_FILES: usize = 50;
/// The largest text file.
const TEXT: u64 = 16 * MB as u64;
/// How long the app may take to start.
const START: Duration = Duration::from_secs(20);

/// Checks the files an agent wants to add, and returns their names and places.
fn check_files(args: &Value) -> Result<Vec<(String, PathBuf)>> {
    let files = args["assets"].as_array().map_or(&[][..], Vec::as_slice);
    ensure!(files.len() <= MOST_FILES, "assets must contain at most {MOST_FILES} entries");
    let named: Result<Vec<(String, &str)>> = files
        .iter()
        .enumerate()
        .map(|(index, file)| {
            let name = assets::check_name(file["name"].as_str().unwrap_or_default(), &format!("assets[{index}].name"))?;
            let path = file["file_path"].as_str().unwrap_or_default();
            ensure!(!path.is_empty(), "assets[{index}].file_path is required");
            Ok((name.to_string(), path))
        })
        .collect();
    named?
        .into_iter()
        .enumerate()
        .map(|(index, (name, path))| {
            let label = format!("assets[{index}].file_path");
            let file = Path::new(path).metadata().ok().with_context(|| format!("{label} does not exist: {path}"))?;
            ensure!(file.is_file(), "{label} must be a file: {path}");
            // An export that failed must not take the place of a good picture.
            ensure!(file.len() > 0, "{label} is empty: {path}");
            let limit = assets::size_limit(&name);
            ensure!(file.len() <= limit as u64, "{label} exceeds {} MB: {path}", limit / MB);
            Ok((name, PathBuf::from(path)))
        })
        .collect()
}

/// Copies files into a document. A file with the same name is replaced.
fn add_files(store: &Store, book: &str, files: &[(String, PathBuf)]) -> Result<()> {
    let mut ready = Vec::new();
    for (name, path) in files {
        let bytes = std::fs::read(path)?;
        // Another program may write it at this moment.
        ensure!(!bytes.is_empty(), "Asset {name} is empty");
        ensure!(bytes.len() <= assets::size_limit(name), "Asset {name} is too large");
        let before = match std::fs::read(store.asset(book, name)?) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            result => Some(result?),
        };
        ready.push((name, bytes, before));
    }
    // A book that does not fit in its file could never be saved again.
    store.check_room(book, &ready.iter().map(|(name, bytes, _)| (name.as_str(), bytes.len())).collect::<Vec<_>>())?;
    for (i, (name, bytes, _)) in ready.iter().enumerate() {
        if let Err(error) = store.replace_asset(book, name, bytes) {
            for (name, _, before) in ready[..i].iter().rev() {
                match before {
                    Some(bytes) => store.replace_asset(book, name, bytes)?,
                    None => store.delete_asset(book, name)?,
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

/// Files that a change brings into a book. The names are new, so nothing that is there is replaced.
pub struct NewFiles {
    book: String,
    files: Vec<(String, PathBuf)>,
}

pub fn new_files(store: &Store, args: &Value) -> Result<NewFiles> {
    let (book, mut files) = (id(args, "book").unwrap_or_default(), check_files(args)?);
    ensure!(files.is_empty() || store.is_saved(&book)?, "There is no book {book}");
    let mut known = vec![];
    for (name, path) in &files {
        let there = store.asset(&book, name)?;
        if there.exists() {
            // A repeated call brings the same file again.
            ensure!(std::fs::read(there)? == std::fs::read(path)?, "The book already has another file {name}");
            known.push(name.clone());
        }
    }
    files.retain(|(name, _)| !known.contains(name));
    Ok(NewFiles { book, files })
}

impl NewFiles {
    pub fn add(&self, store: &Store) -> Result<()> {
        if self.files.is_empty() { Ok(()) } else { add_files(store, &self.book, &self.files) }
    }

    pub fn remove(&self, store: &Store) {
        for (name, _) in &self.files {
            // A file that stays only takes up space.
            let _ = store.delete_asset(&self.book, name);
        }
    }
}

fn has_pdf_name(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".pdf")
}

fn is_json_canvas(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".canvas")
}

fn is_pdf(path: &str) -> bool {
    let mut start = [0; 4];
    has_pdf_name(path) || File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok_and(|()| &start == b"%PDF")
}

/// Checks what the schema of the tool cannot say.
fn check_open(args: &Value) -> Result<()> {
    check_base_url(args)?;
    check_files(args)?;
    if id(args, "book_id").is_some() {
        return Ok(());
    }
    let has = |name: &str| args[name].as_str().is_some_and(|text| !text.is_empty());
    ensure!(has("title") || args["file_path"].as_str().is_some_and(|path| is_json_canvas(path) || is_pdf(path)), "title is required when starting a new Markdown book");
    ensure!(has("content") || has("file_path"), "Provide content or file_path when starting a new book");
    Ok(())
}

fn read_text(path: &str) -> Result<String> {
    let failed = |error: std::io::Error| match error.kind() {
        ErrorKind::NotFound => anyhow!("ENOENT: no such file or directory, open '{path}'"),
        ErrorKind::PermissionDenied => anyhow!("EACCES: permission denied, open '{path}'"),
        ErrorKind::IsADirectory => anyhow!("EISDIR: illegal operation on a directory, read"),
        _ => error.into(),
    };
    let mut bytes = vec![];
    File::open(path).map_err(failed)?.take(TEXT + 1).read_to_end(&mut bytes).map_err(failed)?;
    ensure!(bytes.len() as u64 <= TEXT, "file_path exceeds {} MB: {path}", TEXT / MB as u64);
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn new_id(store: &Store) -> String {
    std::iter::repeat_with(ids::short).find(|id| !store.exists(id)).expect("there are more ids than documents")
}

fn new_pdf(store: &Store, path: &str, title: &str) -> Result<Book> {
    let path = std::path::absolute(path)?;
    let shown = path.display();
    let file = path.metadata().ok().filter(|file| file.is_file()).with_context(|| format!("PDF file does not exist: {shown}"))?;
    ensure!(file.len() <= crate::pdf::MAX_BYTES as u64, "PDF file exceeds the 100 MB limit: {shown}");
    let bytes = std::fs::read(&path)?;
    ensure!(bytes.starts_with(b"%PDF"), "file_path is not a PDF: {shown}");
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    crate::pdf::import_pdf(store, bytes, crate::pdf::Name { title, fallback: &stem, label: &shown.to_string(), id: Some(new_id(store)) }, None, |_, _| {})
}

/// Starts a new book from Markdown or a PDF.
fn new_document(store: &Store, args: &Value) -> Result<Book> {
    let title = args["title"].as_str().unwrap_or_default();
    let content = args["content"].as_str().filter(|text| !text.is_empty());
    let path = args["file_path"].as_str().unwrap_or_default();
    let files = check_files(args)?;
    if content.is_none() && is_pdf(path) {
        let book = new_pdf(store, path, title)?;
        add_files_to_new(store, &book, &files)?;
        return Ok(book);
    }
    let markdown = content.map_or_else(|| read_text(path), |text| Ok(text.to_string()))?;
    let mut book = Book::new(if title.is_empty() { "Document" } else { title }, &markdown, args["base_url"].as_str());
    book.id = new_id(store);
    // The document comes first, because its text takes room in the file too.
    store.save(&book, &book.updated_at)?;
    add_files_to_new(store, &book, &files)?;
    Ok(book)
}

/// Without its files the agent starts again, so nothing of the book stays.
fn add_files_to_new(store: &Store, book: &Book, files: &[(String, PathBuf)]) -> Result<()> {
    add_files(store, &book.id, files).inspect_err(|_| drop(store.delete(&book.id)))
}

/// Starts the app and connects to it.
fn start_app(call: &Call, book: &str) -> Result<Arc<App>> {
    let own = std::env::current_exe()?;
    let bundle = own.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app"));
    let bundle = bundle.context("Commonplace does not run. Open the app and try again.")?;
    let store = &call.server.store;
    // The app opens with this document and not with the one that was open last.
    store.set_preference(crate::canvas::library::LAST, Some(book))?;
    let mut command = Command::new("/usr/bin/open");
    // Tests must not take the keyboard away from the person at this Mac.
    #[cfg(feature = "bench")]
    command.arg("-g");
    if let Some(folder) = std::env::var_os("COMMONPLACE_APP_DIR") {
        // Another folder needs its own copy of the app.
        let mut setting = std::ffi::OsString::from("COMMONPLACE_APP_DIR=");
        setting.push(folder);
        command.args(["-n", "--env"]).arg(setting);
    }
    ensure!(command.arg(bundle).status()?.success(), "Commonplace could not be started.");
    let start = Instant::now();
    while start.elapsed() < START && !call.stop.is_stopped() {
        if let Some(app) = call.server.app() {
            return Ok(app);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    bail!("Commonplace did not start in time.")
}

/// Applies changes only after the book and its pictures have been read.
pub(super) fn apply_changes(store: &Store, book: &mut Book, changes: &Value) -> Result<()> {
    add_files(store, &book.id, &check_files(changes)?)?;
    if let Some(title) = changes["title"].as_str().filter(|title| !title.is_empty()) {
        book.title = title.into();
    }
    Ok(())
}

/// The running app owns changes to a saved book. Otherwise save them before the app tidies its working copies.
/// `open` has the books that the app holds, if it runs.
fn prepare_open(store: &Store, args: &Value, open: Option<Vec<String>>) -> Result<Value> {
    let is_running = open.is_some();
    let saved = id(args, "book_id");
    let has_content = saved.is_none() && args["content"].as_str().is_some_and(|text| !text.is_empty());
    let path = args["file_path"].as_str().unwrap_or_default();
    let mut request = json!({ "focus": args["focus"] == true, "has_content": has_content });
    let mut title = None;
    let book = if let Some(book) = saved {
        ensure!(store.is_saved(&book)?, "Book {book} not found.");
        book
    } else if !has_content && is_json_canvas(path) {
        let path = Path::new(path);
        ensure!(path.metadata()?.len() <= 160 * MB as u64, "Import failed: file exceeds 160 MB.");
        title = args["title"].as_str().filter(|title| !title.is_empty());
        match store.book_at(path) {
            // Another book may have taken the place of the file.
            Some(id) if open.as_ref().is_some_and(|open| if open.contains(&id) { !store.is_replaced(&id) } else { !store.is_changed_elsewhere(&id) }) => id,
            _ => store.keeping(open.unwrap_or_default()).open_file(path)?.id,
        }
    } else {
        request["book"] = new_document(store, args)?.id.into();
        return Ok(request);
    };
    let files = check_files(args)?;
    if title.is_some() || !files.is_empty() {
        // The app may have a different working directory.
        let mut assets = Vec::new();
        for (name, path) in files {
            assets.push(json!({"name": name, "file_path": std::path::absolute(path)?}));
        }
        let changes = json!({"title": title, "assets": assets});
        if is_running {
            request["changes"] = changes;
        } else {
            let mut book = store.load(&book)?.context("The book is gone.")?;
            apply_changes(store, &mut book, &changes)?;
            store.save(&book, &ids::now().into())?;
        }
    }
    request["book"] = book.into();
    Ok(request)
}

/// Opens a new or a saved document. It takes a while, so it has its own thread.
pub fn open(call: Call, sent: &Value) {
    if ["book", "path", "content"].iter().filter(|name| sent.get(**name).is_some()).count() != 1 {
        return call.end(Ok(Refusal::new("invalid_action", "Give exactly one of book, path and content.").write()));
    }
    let args = json!({ "book_id": sent["book"], "file_path": sent["path"], "content": sent["content"], "title": sent["title"], "base_url": sent["base_url"], "assets": sent["assets"], "focus": sent["show"] });
    if let Err(error) = check_open(&args) {
        return call.end(Err(error));
    }
    std::thread::spawn(move || {
        let app = call.server.app();
        let prepare = || -> Result<_> {
            let is_new = id(&args, "book_id").is_none() && (args["content"].as_str().is_some_and(|text| !text.is_empty()) || !is_json_canvas(args["file_path"].as_str().unwrap_or_default()));
            // First the turn, then the question who has the book. A long PDF needs neither.
            let turn = (!is_new).then(|| call.server.store.wait_for_turn()).transpose()?;
            let open = app.as_ref().map(|app| Ok::<_, anyhow::Error>(serde_json::from_value(app.ask("open_ids", &Value::Null)?)?)).transpose()?;
            let request = prepare_open(&call.server.store, &args, open)?;
            drop(turn);
            let app = app.map_or_else(|| start_app(&call, request["book"].as_str().unwrap()), Ok)?;
            Ok((request, app))
        };
        match prepare() {
            Ok((request, app)) => {
                call.forward(&app, "open", &request);
            }
            Err(error) => call.end(Err(error)),
        }
    });
}

/// Ends a call with an event whose pictures have to be drawn first.
pub fn with_pictures(call: Call, app: &Arc<App>, mut event: Value) {
    let (pictures, store) = (&call.server.pictures, &call.server.store);
    if !event["asset"].is_string() {
        let event = pictures.draw_region(store, event);
        return call.end(Ok(event));
    }
    match pictures.draw_pages(store, &mut event) {
        Ok(()) => call.end(Ok(event)),
        Err(error) => {
            // Without its pages the agent can do nothing. The person sees the PDF again, and the agent waits for the next question.
            eprintln!("[commonplace] the pages of a PDF could not be drawn: {error}");
            let _ = app.ask("give_up_text", &event);
            call.forward(app, "next", &json!({ "book": event["book"] }));
        }
    }
}

/// Says what is wrong with an answer that fits the schema.
fn check_answer(args: &Value) -> Result<()> {
    if args["delegate"].is_boolean() {
        let is_alone = ["sequence", "text", "final", "title", "base_url", "assets"].iter().all(|name| args.get(*name).is_none());
        ensure!(is_alone, "delegate goes only with book and request");
        return Ok(());
    }
    ensure!(["sequence", "text", "final"].iter().all(|name| args.get(*name).is_some()), "sequence, text and final are required");
    check_base_url(args)?;
    check_files(args).map(drop)
}

/// Sends an answer to the app. Parts arrive in the order in which the agent wrote them. `by` is the agent.
pub fn answer(call: Call, sent: &Value, by: &str) {
    if let Err(error) = check_answer(sent) {
        return call.end(Ok(Refusal::new("invalid_action", format!("{error}.")).write()));
    }
    let request = id(sent, "request").unwrap_or_default();
    let is_end = sent["final"] == true;
    let is_text = is_end && call.server.pictures.is_text(&request);
    if is_end {
        call.server.pictures.forget(&request);
    }
    let Some(app) = call.server.app() else {
        return call.end(Ok(Refusal::new("session_closed", "Commonplace was closed. Call open_book again.").write()));
    };
    if !is_text && sent["assets"].as_array().is_none_or(Vec::is_empty) {
        call.forward(&app, "answer", &json!({ "sent": sent, "by": by }));
        return;
    }
    let (mut sent, by) = (sent.clone(), by.to_string());
    std::thread::spawn(move || {
        let mut copy = || -> Result<()> {
            // Files are only copied for a question that still waits.
            let target = match app.ask("files_for", &sent) {
                Err(error) if error.is::<Lost>() => return Ok(()),
                target => target?,
            };
            let Some(book) = target["book"].as_str() else { return Ok(()) };
            let store = &call.server.store;
            if !is_text {
                return add_files(store, book, &check_files(&sent)?);
            }
            let text = format!("{}{}", target["text"].as_str().unwrap_or_default(), sent["text"].as_str().unwrap_or_default());
            let pages: Vec<Page> = target["pages"].as_array().into_iter().flatten().filter_map(Page::read).collect();
            let source = Source { asset: target["asset"].as_str().unwrap_or_default().to_string(), sha256: String::new(), pages, is_scan: false };
            let document = Document::open(&store.asset(book, &source.asset)?)?;
            sent["whole"] = convert::with_figures(&document, &source, store, book, &text, 0, &mut 0).into();
            Ok(())
        };
        match copy() {
            Ok(()) => {
                sent["assets"] = Value::Null;
                call.forward(&app, "answer", &json!({ "sent": sent, "by": by }));
            }
            Err(error) => call.end(Err(error)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepared_book(store: &Store, args: &Value, is_running: bool) -> Result<Book> {
        let request = prepare_open(store, args, is_running.then(Vec::new))?;
        store.load(request["book"].as_str().unwrap())?.context("Missing book")
    }

    #[test]
    fn a_json_canvas_is_opened_in_its_place() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("Documents/lineage.canvas");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus/05-deep-lineage.canvas"), &path).unwrap();
        let args = json!({"file_path":path});
        check_open(&args).unwrap();
        let book = prepared_book(&store, &args, false).unwrap();
        assert_eq!(book.nodes.len(), 7);
        assert_eq!(store.load(&book.id).unwrap().unwrap().nodes, book.nodes);
        let named = prepared_book(&store, &json!({"file_path":path, "title":"My title"}), false).unwrap();
        assert_eq!((named.id, store.load(&book.id).unwrap().unwrap().title), (book.id.clone(), "My title".to_string()));
        assert!(std::fs::read_to_string(&path).unwrap().contains("My title"));
        // While the app has the file open, a change of the same book by another app is for the app to notice.
        std::fs::write(&path, r#"{"commonplace":{"id":"corpus-deep"},"nodes":[],"edges":[]}"#).unwrap();
        let request = prepare_open(&store, &args, Some(vec![book.id.clone()])).unwrap();
        assert_eq!(request["book"], book.id);
        assert!(store.is_changed_elsewhere(&book.id));
        let app = store.keeping(vec![book.id.clone()]);
        assert_eq!(app.load(&book.id).unwrap().unwrap().nodes.len(), 7);
        let agent = Store::at(store.folder().to_owned());
        assert!(prepared_book(&agent, &args, false).unwrap().nodes.is_empty());
        // Another book in its place opens as itself, also while the app runs without it.
        std::fs::write(&path, include_str!("../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
        assert_eq!(prepared_book(&agent, &args, true).unwrap().id, "corpus-empty");
        assert!(prepared_book(&agent, &json!({"book_id":book.id}), true).is_err());
        // Text of an agent starts a book without a file.
        let new = prepared_book(&store, &json!({"title":"Rivers", "content":"Wet"}), false).unwrap();
        assert!(store.file_of(&new.id).is_none());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_bad_picture_leaves_the_other_pictures_alone() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        store.put_asset("book", "old.png", b"old").unwrap();
        let image = store.folder().join("picture.png");
        std::fs::write(&image, b"new").unwrap();
        let files = [("old.png".into(), image.clone()), ("new.png".into(), image.clone()), ("last.png".into(), store.folder().join("missing"))];
        assert!(add_files(&store, "book", &files).is_err());
        assert_eq!(std::fs::read(store.asset("book", "old.png").unwrap()).unwrap(), b"old");
        assert!(!store.asset("book", "new.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_failed_write_restores_replaced_pictures_and_removes_new_ones() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        store.put_asset("book", "old.png", b"old").unwrap();
        store.put_asset("book", "locked.png", b"locked").unwrap();
        let image = store.folder().join("picture.png");
        std::fs::write(&image, b"new").unwrap();
        let files = ["old.png", "new.png", "locked.png"].map(|name| (name.into(), image.clone()));
        let locked = store.asset("book", "locked.png").unwrap();
        let flag = |name| Command::new("/usr/bin/chflags").arg(name).arg(&locked).status().unwrap().success();
        assert!(flag("uchg"));
        let result = add_files(&store, "book", &files);
        assert!(flag("nouchg"));
        assert!(result.is_err());
        assert_eq!(std::fs::read(store.asset("book", "old.png").unwrap()).unwrap(), b"old");
        assert!(!store.asset("book", "new.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn canvas_attachments_survive() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        let image = store.folder().join("river.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        std::fs::write(&image, b"picture").unwrap();
        let args = json!({"file_path":path, "assets":[{"name":"river.png","file_path":image}]});
        let book = prepared_book(&store, &args, false).unwrap();
        store.tidy();
        assert!(!store.asset(&book.id, "river.png").unwrap().exists());
        let again = store.load(&book.id).unwrap().unwrap();
        assert_eq!(std::fs::read(store.asset(&again.id, "river.png").unwrap()).unwrap(), b"picture");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_renames_the_live_book_without_replacing_newer_words() {
        use crate::mcp::{Event, Host, Message, connection};
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        let mut book = store.open_file(&path).unwrap();
        Arc::make_mut(book.nodes.get_mut(&book.root_id).unwrap()).markdown = "New words".into();
        let original = std::fs::read(&path).unwrap();
        let args = prepare_open(&store, &json!({"file_path":path,"title":"Water"}), Some(vec![])).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let mut host = Host::new(store.clone());
        let (connection, _heard) = connection(1);
        let message = Message::Call { id: 1, name: "open".into(), args };
        host.receive(Event { connection, message }, std::slice::from_mut(&mut book));
        assert_eq!(book.title, "Water");
        assert_eq!(book.nodes[&book.root_id].markdown, "New words");
        assert!(host.take_changes().iter().any(|change| matches!(change, crate::mcp::Change::Save(id) if *id == book.id)));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_book_that_an_agent_opens_by_its_file_is_the_one_in_the_file() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        // Another book, and a canvas that no Commonplace has written.
        for text in [include_str!("../../tests/fixtures/corpus/05-deep-lineage.canvas"), r#"{"nodes":[],"edges":[]}"#] {
            let shown = store.open_file(&path).unwrap().id;
            std::fs::write(&path, text).unwrap();
            let request = prepare_open(&store, &json!({"file_path":path}), Some(vec![shown.clone()])).unwrap();
            assert_ne!(request["book"], shown);
            // The window keeps its own book, which has no file now.
            assert!(store.load(&shown).unwrap().is_some() && store.file_of(&shown).is_none());
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_cannot_add_more_pictures_than_a_file_can_have() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let image = store.folder().join("water.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::write(&image, b"new").unwrap();
        (0..199).for_each(|at| store.put_asset("book", &format!("{at}.png"), b"old").unwrap());
        let add = |names: &[&str]| add_files(&store, "book", &names.iter().map(|name| (name.to_string(), image.clone())).collect::<Vec<_>>());
        assert!(add(&["a.png", "b.png"]).unwrap_err().to_string().contains("200"));
        assert_eq!(store.files("book").unwrap().len(), 199);
        // One that replaces another takes no room.
        assert!(add(&["a.png", "1.png"]).is_ok() && add(&["2.png"]).is_ok() && add(&["b.png"]).is_err());
        // Base64 takes a third more room, so this PDF leaves none for the picture.
        std::fs::File::create(store.asset("large", "sea.pdf").inspect(|path| std::fs::create_dir_all(path.parent().unwrap()).unwrap()).unwrap()).unwrap().set_len(100 * MB as u64).unwrap();
        std::fs::File::create(&image).unwrap().set_len(15 * MB as u64).unwrap();
        assert!(add_files(&store, "large", &[("water.png".into(), image.clone())]).unwrap_err().to_string().contains("150 MB"));
        assert!(!store.asset("large", "water.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_book_that_an_agent_could_not_open_is_not_held() {
        use crate::mcp::{Change, Event, Host, Message, connection};
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        let id = store.open_file(&path).unwrap().id;
        let mut host = Host::new(store.clone());
        let (connection, _heard) = connection(1);
        let args = json!({"book_id":id, "changes":{"assets":[{"name":"water.png","file_path":store.folder().join("gone.png")}]}});
        host.receive(Event { connection, message: Message::Call { id: 1, name: "open".into(), args } }, &mut []);
        let Some(Change::Load(opening)) = host.take_changes().pop() else { panic!("The closed book must load first") };
        host.open(opening, store.load(&id).transpose(), &mut []);
        assert!(host.parked(&id).is_none() && host.is_empty());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn the_text_of_a_new_book_counts_as_much_as_its_pictures() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir_all(store.folder()).unwrap();
        let (text, image) = (store.folder().join("sea.md"), store.folder().join("sea.png"));
        std::fs::write(&text, "a".repeat(10 * MB)).unwrap();
        std::fs::File::create(&image).unwrap().set_len(18 * MB as u64).unwrap();
        let assets: Vec<Value> = (0..6).map(|at| json!({"name":format!("{at}.png"), "file_path":image})).collect();
        assert!(new_document(&store, &json!({"title":"Sea", "file_path":text, "assets":assets})).unwrap_err().to_string().contains("150 MB"));
        assert!(store.drafts().is_empty(), "nothing is left of it");
        assert!(new_document(&store, &json!({"title":"Sea", "file_path":text, "assets":assets[..2]})).is_ok());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_empty_picture_does_not_take_the_place_of_a_good_one() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let image = store.folder().join("water.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::write(&image, b"").unwrap();
        let error = check_files(&json!({"assets":[{"name":"water.png","file_path":image}]})).unwrap_err();
        assert!(error.to_string().starts_with("assets[0].file_path is empty: "));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_that_opens_a_book_leaves_the_cards_that_others_add_at_the_same_time() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        let id = store.open_file(&path).unwrap().id;
        std::thread::scope(|scope| {
            for agent in 0..8 {
                let (store, id, path) = (Store::at(store.folder().to_owned()), id.clone(), path.clone());
                scope.spawn(move || {
                    if agent % 2 == 0 {
                        let _turn = store.wait_for_turn().unwrap();
                        prepare_open(&store, &json!({"file_path":path,"title":format!("Title {agent}")}), None).unwrap();
                    } else {
                        crate::mcp::change_in_turn(&store, &id, agent);
                    }
                });
            }
        });
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!([1, 3, 5, 7].iter().all(|agent| saved.contains(&format!("Card {agent}"))) && saved.contains("Title "));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_replaces_and_adds_pictures_in_a_closed_book() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        let image = store.folder().join("water.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        std::fs::write(&image, b"old").unwrap();
        let book = prepared_book(&store, &json!({"file_path":path,"assets":[{"name":"old.png","file_path":image}]}), false).unwrap();
        let args = json!({"book_id":book.id,"assets":[{"name":"old.png","file_path":image},{"name":"new.png","file_path":image}]});
        for running in [true, false] {
            store.tidy();
            let bytes = if running { b"one" } else { b"two" };
            std::fs::write(&image, bytes).unwrap();
            let request = prepare_open(&store, &args, running.then(Vec::new)).unwrap();
            if running {
                use crate::mcp::{Change, Event, Host, Message, connection};
                let mut host = Host::new(store.clone());
                let (connection, _heard) = connection(1);
                let message = Message::Call { id: 1, name: "open".into(), args: request };
                host.receive(Event { connection, message }, &mut []);
                let Some(Change::Load(opening)) = host.take_changes().pop() else { panic!("The closed book must load first") };
                host.open(opening, store.load(&book.id).transpose(), &mut []);
                assert!(host.take_changes().iter().any(|change| matches!(change, Change::Save(id) if *id == book.id)));
                let saver = crate::store::Saver::new(store.clone(), |_| {});
                saver.save(host.unpark(&book.id).unwrap(), false);
                assert!(saver.flush().is_none());
            }
            store.tidy();
            store.load(&book.id).unwrap().unwrap();
            for name in ["old.png", "new.png"] {
                assert_eq!(std::fs::read(store.asset(&book.id, name).unwrap()).unwrap(), bytes);
            }
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
