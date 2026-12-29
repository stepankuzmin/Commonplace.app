//! Opening documents for an agent and answering its questions, as far as that happens outside the app: the agent's files are
//! checked and copied here, and the app is started when it does not run.

use super::{
    Call, check_base_url,
    socket::{App, Lost},
    stored::{id, required_id},
};
use crate::{
    book::{Book, assets, ids},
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
            let limit = assets::size_limit(&name);
            ensure!(file.len() <= limit as u64, "{label} exceeds {} MB: {path}", limit / MB);
            Ok((name, PathBuf::from(path)))
        })
        .collect()
}

/// Copies files into a document. A file with the same name is replaced.
fn add_files(store: &Store, book: &str, files: &[(String, PathBuf)]) -> Result<()> {
    for (name, path) in files {
        store.replace_asset(book, name, &std::fs::read(path)?)?;
    }
    Ok(())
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

/// Makes and saves the document an agent starts with. A `.canvas` file is the document itself. `is_running` is whether the app runs, which may have the file open.
fn new_document(store: &Store, args: &Value, is_running: bool) -> Result<Book> {
    let title = args["title"].as_str().unwrap_or_default();
    let content = args["content"].as_str().filter(|text| !text.is_empty());
    let path = args["file_path"].as_str().unwrap_or_default();
    let files = check_files(args)?;
    if content.is_none() && is_json_canvas(path) {
        let path = Path::new(path);
        ensure!(path.metadata()?.len() <= 160 * MB as u64, "Import failed: file exceeds 160 MB.");
        let known = store.book_at(path).filter(|_| is_running).map(|id| store.load(&id)).transpose()?.flatten();
        let mut book = known.map_or_else(|| store.open_file(path), Ok)?;
        if !title.is_empty() {
            book.title = title.into();
        }
        add_files(store, &book.id, &files)?;
        if !title.is_empty() || !files.is_empty() {
            store.save(&book, &ids::now().into())?;
        }
        return Ok(book);
    }
    if content.is_none() && is_pdf(path) {
        let book = new_pdf(store, path, title)?;
        add_files(store, &book.id, &files)?;
        return Ok(book);
    }
    let markdown = content.map_or_else(|| read_text(path), |text| Ok(text.to_string()))?;
    let mut book = Book::new(if title.is_empty() { "Document" } else { title }, &markdown, args["base_url"].as_str());
    book.id = new_id(store);
    add_files(store, &book.id, &files)?;
    store.save(&book, &book.updated_at)?;
    Ok(book)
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

/// Opens a new or a saved document. It takes a while, so it has its own thread.
pub fn open(call: Call, args: Value) {
    if let Err(error) = check_open(&args) {
        return call.end(Err(error));
    }
    std::thread::spawn(move || {
        let store = &call.server.store;
        let prepare = || -> Result<(String, Arc<App>)> {
            let book = match id(&args, "book_id") {
                Some(book) => {
                    // A mistake in the id must not start the app or leave files behind.
                    ensure!(store.is_saved(&book)?, "Book {book} not found.");
                    let files = check_files(&args)?;
                    add_files(store, &book, &files)?;
                    book
                }
                None => new_document(store, &args, call.server.app().is_some())?.id,
            };
            let app = call.server.app().map_or_else(|| start_app(&call, &book), Ok)?;
            Ok((book, app))
        };
        match prepare() {
            Ok((book, app)) => {
                let has_content = id(&args, "book_id").is_none() && args["content"].as_str().is_some_and(|text| !text.is_empty());
                call.forward(&app, "open", &json!({ "book_id": book, "focus": args["focus"] == true, "has_content": has_content }));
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
            call.forward(app, "open", &json!({ "book_id": event["book_id"] }));
        }
    }
}

fn check_answer(args: &Value) -> Result<()> {
    required_id(args, "session_id")?;
    required_id(args, "request_id")?;
    if args["delegated"].is_boolean() {
        let is_alone = ["title", "content", "base_url", "assets", "partial"].iter().all(|name| args.get(*name).is_none());
        ensure!(is_alone, "delegated is a state-only update; omit title, content, base_url, assets, and partial");
        return Ok(());
    }
    ensure!(args.get("content").is_some(), "content is required when answering a branch");
    check_base_url(args)?;
    check_files(args).map(drop)
}

/// Sends an answer to the app. Parts arrive in the order in which the agent wrote them.
pub fn answer(call: Call, args: &Value) {
    if let Err(error) = check_answer(args) {
        return call.end(Err(error));
    }
    let request = id(args, "request_id").unwrap_or_default();
    let is_end = args["partial"] != true && !args["delegated"].is_boolean();
    let is_text = is_end && call.server.pictures.is_text(&request);
    if is_end {
        call.server.pictures.forget(&request);
    }
    let Some(app) = call.server.app() else {
        return call.end(Ok(json!({ "status": "session_closed", "session_id": id(args, "session_id"), "reason": "session_closed" })));
    };
    if !is_text && args["assets"].as_array().is_none_or(Vec::is_empty) {
        return call.forward(&app, "answer", args);
    }
    let mut args = args.clone();
    std::thread::spawn(move || {
        let mut copy = || -> Result<()> {
            // Files are only copied for a question that still waits.
            let target = match app.ask("files_for", &args) {
                Err(error) if error.is::<Lost>() => return Ok(()),
                target => target?,
            };
            let Some(book) = target["book_id"].as_str() else { return Ok(()) };
            let store = &call.server.store;
            if !is_text {
                return add_files(store, book, &check_files(&args)?);
            }
            let text = format!("{}{}", target["text"].as_str().unwrap_or_default(), args["content"].as_str().unwrap_or_default());
            let pages: Vec<Page> = target["pages"].as_array().into_iter().flatten().filter_map(Page::read).collect();
            let source = Source { asset: target["asset"].as_str().unwrap_or_default().to_string(), sha256: String::new(), pages, is_scan: false };
            let document = Document::open(&store.asset(book, &source.asset)?)?;
            let whole = convert::with_figures(&document, &source, store, book, &text, 0, &mut 0);
            (args["content"], args["is_whole"]) = (whole.into(), true.into());
            Ok(())
        };
        match copy() {
            Ok(()) => {
                args["assets"] = Value::Null;
                call.forward(&app, "answer", &args);
            }
            Err(error) => call.end(Err(error)),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_json_canvas_is_opened_in_its_place() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("Documents/lineage.canvas");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus/05-deep-lineage.canvas"), &path).unwrap();
        let args = json!({"file_path":path});
        check_open(&args).unwrap();
        let book = new_document(&store, &args, false).unwrap();
        assert_eq!(book.nodes.len(), 7);
        assert_eq!(store.load(&book.id).unwrap().unwrap().nodes, book.nodes);
        let named = new_document(&store, &json!({"file_path":path, "title":"My title"}), false).unwrap();
        assert_eq!((named.id, store.load(&book.id).unwrap().unwrap().title), (book.id.clone(), "My title".to_string()));
        assert!(std::fs::read_to_string(&path).unwrap().contains("My title"));
        // While the app has the file open, a change by another app is for the app to notice.
        std::fs::write(&path, r#"{"nodes":[],"edges":[]}"#).unwrap();
        assert_eq!(new_document(&store, &args, true).unwrap().nodes.len(), 7);
        // Text of an agent starts a book without a file.
        let new = new_document(&store, &json!({"title":"Rivers", "content":"Wet"}), false).unwrap();
        assert!(store.file_of(&new.id).is_none());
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
        let book = new_document(&store, &args, false).unwrap();
        store.tidy();
        assert!(!store.asset(&book.id, "river.png").unwrap().exists());
        let again = store.load(&book.id).unwrap().unwrap();
        assert_eq!(std::fs::read(store.asset(&again.id, "river.png").unwrap()).unwrap(), b"picture");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
