//! Opening documents for an agent and answering its questions, as far as that happens outside the app: the agent's files are
//! checked and copied here, and the app is started when it does not run.

use super::{
    Call, check_base_url,
    socket::{App, Lost},
    stored::id,
};
use crate::{
    book::{Canvas, TEXT_FILES, assets, ids, tools::Refusal},
    pdf::{Source, convert, draw::PdfFile, page::Page},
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

/// Copies files into a canvas. A file with the same name is replaced. Every file of an agent comes in here.
fn add_files(store: &Store, canvas: &str, files: &[(String, PathBuf)]) -> Result<()> {
    let mut ready = Vec::new();
    for (name, path) in files {
        let bytes = std::fs::read(path)?;
        // Another program may write it at this moment.
        ensure!(!bytes.is_empty(), "Asset {name} is empty");
        ensure!(bytes.len() <= assets::size_limit(name), "Asset {name} is too large");
        assets::check_content(name, &bytes)?;
        let before = match std::fs::read(store.asset(canvas, name)?) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            result => Some(result?),
        };
        ready.push((name, bytes, before));
    }
    // A canvas that does not fit in its file could never be saved again.
    store.check_room(canvas, &ready.iter().map(|(name, bytes, _)| (name.as_str(), bytes.len())).collect::<Vec<_>>())?;
    for (i, (name, bytes, _)) in ready.iter().enumerate() {
        if let Err(error) = store.replace_asset(canvas, name, bytes) {
            for (name, _, before) in ready[..i].iter().rev() {
                match before {
                    Some(bytes) => store.replace_asset(canvas, name, bytes)?,
                    None => store.delete_asset(canvas, name)?,
                }
            }
            return Err(error);
        }
    }
    Ok(())
}

/// Files that a change or an answer brings into a canvas. The names are new, so nothing that is there is replaced.
pub struct NewFiles {
    canvas: String,
    files: Vec<(String, PathBuf)>,
}

pub fn new_files(store: &Store, args: &Value) -> Result<NewFiles> {
    let (canvas, mut files) = (id(args, "canvas").unwrap_or_default(), check_files(args)?);
    ensure!(files.is_empty() || store.is_saved(&canvas)?, "There is no canvas {canvas}");
    let mut known = vec![];
    for (name, path) in &files {
        let there = store.asset(&canvas, name)?;
        if there.exists() {
            // A repeated call brings the same file again.
            ensure!(std::fs::read(there)? == std::fs::read(path)?, "The canvas already has another file {name}. Give yours another name");
            known.push(name.clone());
        }
    }
    files.retain(|(name, _)| !known.contains(name));
    Ok(NewFiles { canvas, files })
}

impl NewFiles {
    pub fn add(&self, store: &Store) -> Result<()> {
        if self.files.is_empty() { Ok(()) } else { add_files(store, &self.canvas, &self.files) }
    }

    pub fn remove(&self, store: &Store) {
        for (name, _) in &self.files {
            // A file that stays only takes up space.
            let _ = store.delete_asset(&self.canvas, name);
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
    // Reading a pipe could wait forever, and /dev/stdin has the messages of the agent.
    has_pdf_name(path) || Path::new(path).is_file() && File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok_and(|()| &start == b"%PDF")
}

/// Checks what the schema of the tool cannot say.
fn check_open(args: &Value) -> Result<()> {
    check_base_url(args)?;
    check_files(args)?;
    if id(args, "canvas_id").is_some() {
        return Ok(());
    }
    let has = |name: &str| args[name].as_str().is_some_and(|text| !text.is_empty());
    ensure!(has("title") || args["file_path"].as_str().is_some_and(|path| is_json_canvas(path) || is_pdf(path)), "title is required when starting a new Markdown canvas");
    ensure!(has("content") || has("file_path"), "Provide content or file_path when starting a new canvas");
    Ok(())
}

/// Finds a file for an agent, if the person can open one of this kind in the app too. A web page may have told the agent to open any file
/// of this Mac. A link can have any name, so the name of the file itself counts.
fn find_file(path: &str) -> Result<PathBuf> {
    let failed = |error: std::io::Error| match error.kind() {
        ErrorKind::NotFound => anyhow!("ENOENT: no such file or directory, open '{path}'"),
        ErrorKind::PermissionDenied => anyhow!("EACCES: permission denied, open '{path}'"),
        _ => error.into(),
    };
    let file = Path::new(path).canonicalize().map_err(failed)?;
    ensure!(file.is_file(), "path must be a file: {path}");
    let ending = file.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let is_known = ending == "canvas" || TEXT_FILES.contains(&ending.as_str());
    ensure!(is_known, "path must be a PDF or a file that ends in .{} or .canvas: {path}. Send other text with content", TEXT_FILES.join(", ."));
    Ok(file)
}

fn read_text(path: &str) -> Result<String> {
    let mut bytes = vec![];
    File::open(find_file(path)?)?.take(TEXT + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= TEXT, "file_path exceeds {} MB: {path}", TEXT / MB as u64);
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn new_id(store: &Store) -> String {
    std::iter::repeat_with(ids::short).find(|id| !store.exists(id)).expect("there are more ids than documents")
}

fn new_pdf(store: &Store, path: &str, title: &str) -> Result<Canvas> {
    let path = std::path::absolute(path)?;
    let shown = path.display();
    let file = path.metadata().ok().filter(|file| file.is_file()).with_context(|| format!("PDF file does not exist: {shown}"))?;
    ensure!(file.len() <= crate::pdf::MAX_BYTES as u64, "PDF file exceeds the 100 MB limit: {shown}");
    let bytes = std::fs::read(&path)?;
    ensure!(bytes.starts_with(b"%PDF"), "file_path is not a PDF: {shown}");
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    crate::pdf::import_pdf(store, bytes, crate::pdf::Name { title, fallback: &stem, label: &shown.to_string(), id: Some(new_id(store)) }, None, |_, _| {})
}

/// Starts a new canvas from Markdown or a PDF.
fn new_canvas(store: &Store, args: &Value) -> Result<Canvas> {
    let title = args["title"].as_str().unwrap_or_default();
    let content = args["content"].as_str().filter(|text| !text.is_empty());
    let path = args["file_path"].as_str().unwrap_or_default();
    let files = check_files(args)?;
    if content.is_none() && is_pdf(path) {
        let mut canvas = new_pdf(store, path, title)?;
        add_files_to_new(store, &mut canvas, &files)?;
        return Ok(canvas);
    }
    let markdown = content.map_or_else(|| read_text(path), |text| Ok(text.to_string()))?;
    let mut canvas = Canvas::new(if title.is_empty() { "Document" } else { title }, &markdown, args["base_url"].as_str());
    canvas.id = new_id(store);
    // The document comes first, because its text takes room in the file too.
    store.save(&canvas, &canvas.updated_at)?;
    add_files_to_new(store, &mut canvas, &files)?;
    Ok(canvas)
}

/// Without its files the agent starts again, so nothing of the canvas stays.
fn add_files_to_new(store: &Store, canvas: &mut Canvas, files: &[(String, PathBuf)]) -> Result<()> {
    if files.is_empty() {
        return Ok(());
    }
    canvas.state.attachments.extend(files.iter().map(|(name, _)| name.clone()));
    add_files(store, &canvas.id, files).and_then(|()| store.save(canvas, &canvas.updated_at)).inspect_err(|_| drop(store.delete(&canvas.id)))
}

/// Starts the app and connects to it.
fn start_app(call: &Call, canvas: &str) -> Result<Arc<App>> {
    let own = std::env::current_exe()?;
    let bundle = own.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app"));
    let bundle = bundle.context("Commonplace does not run. Open the app and try again.")?;
    let store = &call.server.store;
    // The app opens with this canvas and not with the one that was open last.
    store.set_preference(crate::store::LAST, Some(canvas))?;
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

/// Applies changes only after the canvas and its pictures have been read.
pub(super) fn apply_changes(store: &Store, canvas: &mut Canvas, changes: &Value) -> Result<()> {
    let files = check_files(changes)?;
    add_files(store, &canvas.id, &files)?;
    canvas.state.attachments.extend(files.into_iter().map(|(name, _)| name));
    if let Some(title) = changes["title"].as_str().filter(|title| !title.is_empty()) {
        canvas.title = title.into();
    }
    Ok(())
}

/// The running app owns changes to a saved canvas. Otherwise save them before the app tidies its working copies.
/// `open` has the canvases that the app holds, if it runs.
fn prepare_open(store: &Store, args: &Value, open: Option<Vec<String>>) -> Result<Value> {
    let is_running = open.is_some();
    let saved = id(args, "canvas_id");
    let has_content = saved.is_none() && args["content"].as_str().is_some_and(|text| !text.is_empty());
    let path = args["file_path"].as_str().unwrap_or_default();
    let mut request = json!({ "focus": args["focus"] == true, "has_content": has_content });
    let mut title = None;
    let canvas = if let Some(canvas) = saved {
        ensure!(store.is_saved(&canvas)?, "Canvas {canvas} not found.");
        canvas
    } else if !has_content && is_json_canvas(path) {
        let path = &find_file(path)?;
        ensure!(path.metadata()?.len() <= 160 * MB as u64, "Import failed: file exceeds 160 MB.");
        title = args["title"].as_str().filter(|title| !title.is_empty());
        match store.canvas_at(path) {
            // Another canvas may have taken the place of the file.
            Some(id) if open.as_ref().is_some_and(|open| if open.contains(&id) { !store.is_replaced(&id) } else { !store.is_changed_elsewhere(&id) }) => id,
            _ => store.keeping(open.unwrap_or_default()).open_file(path)?.id,
        }
    } else {
        request["canvas"] = new_canvas(store, args)?.id.into();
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
            let mut canvas = store.load(&canvas)?.context("The canvas is gone.")?;
            apply_changes(store, &mut canvas, &changes)?;
            store.save(&canvas, &ids::now().into())?;
        }
    }
    request["canvas"] = canvas.into();
    Ok(request)
}

/// Opens a new or a saved canvas. It takes a while, so it has its own thread.
pub fn open(call: Call, sent: &Value) {
    if ["canvas", "path", "content"].iter().filter(|name| sent.get(**name).is_some()).count() != 1 {
        return call.end(Ok(Refusal::new("invalid_action", "Give exactly one of canvas, path and content.").write()));
    }
    let args = json!({ "canvas_id": sent["canvas"], "file_path": sent["path"], "content": sent["content"], "title": sent["title"], "base_url": sent["base_url"], "assets": sent["assets"], "focus": sent["show"] });
    if let Err(error) = check_open(&args) {
        return call.end(Err(error));
    }
    std::thread::spawn(move || {
        let app = call.server.app();
        let prepare = || -> Result<_> {
            let is_new = id(&args, "canvas_id").is_none() && (args["content"].as_str().is_some_and(|text| !text.is_empty()) || !is_json_canvas(args["file_path"].as_str().unwrap_or_default()));
            // First the turn, then the question who has the canvas. A long PDF needs neither.
            let turn = (!is_new).then(|| call.server.store.wait_for_turn()).transpose()?;
            let open = app.as_ref().map(|app| Ok::<_, anyhow::Error>(serde_json::from_value(app.ask("open_ids", &Value::Null)?)?)).transpose()?;
            let request = prepare_open(&call.server.store, &args, open)?;
            drop(turn);
            let app = app.map_or_else(|| start_app(&call, request["canvas"].as_str().unwrap()), Ok)?;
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
        let event = pictures.draw_area(store, event);
        return call.end(Ok(event));
    }
    match pictures.draw_pages(store, &mut event) {
        Ok(()) => call.end(Ok(event)),
        Err(error) => {
            // Without its pages the agent can do nothing. The person sees the PDF again, and the agent waits for the next question.
            eprintln!("[commonplace] the pages of a PDF could not be drawn: {error}");
            let _ = app.ask("give_up_text", &event);
            call.forward(app, "next", &json!({ "canvas": event["canvas"] }));
        }
    }
}

/// Says what is wrong with an answer that fits the schema.
fn check_answer(args: &Value) -> Result<()> {
    if args["delegate"].is_boolean() {
        let is_alone = ["sequence", "text", "final", "title", "base_url", "assets"].iter().all(|name| args.get(*name).is_none());
        ensure!(is_alone, "delegate goes only with canvas and request");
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
        return call.end(Ok(Refusal::new("session_closed", "Commonplace was closed. Call open_canvas again.").write()));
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
            let Some(canvas) = target["canvas"].as_str() else { return Ok(()) };
            let store = &call.server.store;
            if !is_text {
                return new_files(store, &sent)?.add(store);
            }
            let text = format!("{}{}", target["text"].as_str().unwrap_or_default(), sent["text"].as_str().unwrap_or_default());
            let pages: Vec<Page> = target["pages"].as_array().into_iter().flatten().filter_map(Page::read).collect();
            let source = Source { asset: target["asset"].as_str().unwrap_or_default().to_string(), sha256: String::new(), pages, is_scan: false };
            let pdf_file = PdfFile::open(&store.asset(canvas, &source.asset)?)?;
            sent["whole"] = convert::with_figures(&pdf_file, &source, store, canvas, &text, 0, &mut 0).into();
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

    /// A small real picture. Another shade makes another file.
    fn png(shade: u8) -> Vec<u8> {
        let mut bytes = vec![];
        image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(1, 1, image::Luma([shade]))).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        bytes
    }

    fn prepared_canvas(store: &Store, args: &Value, is_running: bool) -> Result<Canvas> {
        let request = prepare_open(store, args, is_running.then(Vec::new))?;
        store.load(request["canvas"].as_str().unwrap())?.context("Missing canvas")
    }

    #[test]
    fn a_json_canvas_is_opened_in_its_place() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("Documents/lineage.canvas");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/corpus/05-deep-lineage.canvas"), &path).unwrap();
        let args = json!({"file_path":path});
        check_open(&args).unwrap();
        let canvas = prepared_canvas(&store, &args, false).unwrap();
        assert_eq!(canvas.documents.len(), 7);
        assert_eq!(store.load(&canvas.id).unwrap().unwrap().documents, canvas.documents);
        let named = prepared_canvas(&store, &json!({"file_path":path, "title":"My title"}), false).unwrap();
        assert_eq!((named.id, store.load(&canvas.id).unwrap().unwrap().title), (canvas.id.clone(), "My title".to_string()));
        assert!(std::fs::read_to_string(&path).unwrap().contains("My title"));
        // While the app has the file open, a change of the same canvas by another app is for the app to notice.
        std::fs::write(&path, r#"{"commonplace":{"id":"corpus-deep"},"nodes":[],"edges":[]}"#).unwrap();
        let request = prepare_open(&store, &args, Some(vec![canvas.id.clone()])).unwrap();
        assert_eq!(request["canvas"], canvas.id);
        assert!(store.is_changed_elsewhere(&canvas.id));
        let app = store.keeping(vec![canvas.id.clone()]);
        assert_eq!(app.load(&canvas.id).unwrap().unwrap().documents.len(), 7);
        let agent = Store::at(store.folder().to_owned());
        assert!(prepared_canvas(&agent, &args, false).unwrap().documents.is_empty());
        // Another canvas in its place opens as itself, also while the app runs without it.
        std::fs::write(&path, include_str!("../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
        assert_eq!(prepared_canvas(&agent, &args, true).unwrap().id, "corpus-empty");
        assert!(prepared_canvas(&agent, &json!({"canvas_id":canvas.id}), true).is_err());
        // Text of an agent starts a canvas without a file.
        let new = prepared_canvas(&store, &json!({"title":"Rivers", "content":"Wet"}), false).unwrap();
        assert!(store.file_of(&new.id).is_none());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_bad_picture_leaves_the_other_pictures_alone() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        store.put_asset("canvas", "old.png", b"old").unwrap();
        let image = store.folder().join("picture.png");
        std::fs::write(&image, png(0)).unwrap();
        let files = [("old.png".into(), image.clone()), ("new.png".into(), image.clone()), ("last.png".into(), store.folder().join("missing"))];
        assert!(add_files(&store, "canvas", &files).is_err());
        assert_eq!(std::fs::read(store.asset("canvas", "old.png").unwrap()).unwrap(), b"old");
        assert!(!store.asset("canvas", "new.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_failed_write_restores_replaced_pictures_and_removes_new_ones() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        store.put_asset("canvas", "old.png", b"old").unwrap();
        store.put_asset("canvas", "locked.png", b"locked").unwrap();
        let image = store.folder().join("picture.png");
        std::fs::write(&image, png(0)).unwrap();
        let files = ["old.png", "new.png", "locked.png"].map(|name| (name.into(), image.clone()));
        let locked = store.asset("canvas", "locked.png").unwrap();
        let flag = |name| Command::new("/usr/bin/chflags").arg(name).arg(&locked).status().unwrap().success();
        assert!(flag("uchg"));
        let result = add_files(&store, "canvas", &files);
        assert!(flag("nouchg"));
        assert!(result.is_err());
        assert_eq!(std::fs::read(store.asset("canvas", "old.png").unwrap()).unwrap(), b"old");
        assert!(!store.asset("canvas", "new.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn canvas_attachments_survive() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        let image = store.folder().join("river.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        std::fs::write(&image, png(0)).unwrap();
        let args = json!({"file_path":path, "assets":[{"name":"river.png","file_path":image}]});
        let canvas = prepared_canvas(&store, &args, false).unwrap();
        store.tidy();
        assert!(!store.asset(&canvas.id, "river.png").unwrap().exists());
        let again = store.load(&canvas.id).unwrap().unwrap();
        assert_eq!(std::fs::read(store.asset(&again.id, "river.png").unwrap()).unwrap(), png(0));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_renames_the_live_canvas_without_replacing_newer_words() {
        use crate::mcp::{Event, Host, Message, connection};
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        let mut canvas = store.open_file(&path).unwrap();
        Arc::make_mut(canvas.documents.get_mut(&canvas.root_id).unwrap()).markdown = "New words".into();
        let original = std::fs::read(&path).unwrap();
        let args = prepare_open(&store, &json!({"file_path":path,"title":"Water"}), Some(vec![])).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let mut host = Host::new(store.clone());
        let (connection, _heard) = connection(1);
        let message = Message::Call { id: 1, name: "open".into(), args };
        host.receive(Event { connection, message }, std::slice::from_mut(&mut canvas));
        assert_eq!(canvas.title, "Water");
        assert_eq!(canvas.documents[&canvas.root_id].markdown, "New words");
        assert!(host.take_changes().iter().any(|change| matches!(change, crate::mcp::Change::Save(id) if *id == canvas.id)));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_canvas_that_an_agent_opens_by_its_file_is_the_one_in_the_file() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        // Another canvas, and a canvas that no Commonplace has written.
        for text in [include_str!("../../tests/fixtures/corpus/05-deep-lineage.canvas"), r#"{"nodes":[],"edges":[]}"#] {
            let shown = store.open_file(&path).unwrap().id;
            std::fs::write(&path, text).unwrap();
            let request = prepare_open(&store, &json!({"file_path":path}), Some(vec![shown.clone()])).unwrap();
            assert_ne!(request["canvas"], shown);
            // The window keeps its own canvas, which has no file now.
            assert!(store.load(&shown).unwrap().is_some() && store.file_of(&shown).is_none());
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_cannot_add_more_pictures_than_a_file_can_have() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let image = store.folder().join("water.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::write(&image, png(0)).unwrap();
        (0..199).for_each(|at| store.put_asset("canvas", &format!("{at}.png"), b"old").unwrap());
        let add = |names: &[&str]| add_files(&store, "canvas", &names.iter().map(|name| (name.to_string(), image.clone())).collect::<Vec<_>>());
        assert!(add(&["a.png", "b.png"]).unwrap_err().to_string().contains("200"));
        assert_eq!(store.files("canvas").unwrap().len(), 199);
        // One that replaces another takes no room.
        assert!(add(&["a.png", "1.png"]).is_ok() && add(&["2.png"]).is_ok() && add(&["b.png"]).is_err());
        // Base64 takes a third more room, so this PDF leaves none for the picture.
        std::fs::File::create(store.asset("large", "sea.pdf").inspect(|path| std::fs::create_dir_all(path.parent().unwrap()).unwrap()).unwrap()).unwrap().set_len(100 * MB as u64).unwrap();
        std::fs::write(&image, png(0)).unwrap();
        std::fs::File::options().write(true).open(&image).unwrap().set_len(15 * MB as u64).unwrap();
        assert!(add_files(&store, "large", &[("water.png".into(), image.clone())]).unwrap_err().to_string().contains("150 MB"));
        assert!(!store.asset("large", "water.png").unwrap().exists());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_canvas_that_an_agent_could_not_open_is_not_held() {
        use crate::mcp::{Change, Event, Host, Message, connection};
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        let id = store.open_file(&path).unwrap().id;
        let mut host = Host::new(store.clone());
        let (connection, _heard) = connection(1);
        let args = json!({"canvas_id":id, "changes":{"assets":[{"name":"water.png","file_path":store.folder().join("gone.png")}]}});
        host.receive(Event { connection, message: Message::Call { id: 1, name: "open".into(), args } }, &mut []);
        let Some(Change::Load(opening)) = host.take_changes().pop() else { panic!("The closed canvas must load first") };
        host.open(opening, store.load(&id).transpose(), &mut []);
        assert!(host.parked(&id).is_none() && host.is_empty());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn the_text_of_a_new_canvas_counts_as_much_as_its_pictures() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir_all(store.folder()).unwrap();
        let (text, image) = (store.folder().join("sea.md"), store.folder().join("sea.png"));
        std::fs::write(&text, "a".repeat(10 * MB)).unwrap();
        std::fs::write(&image, png(0)).unwrap();
        std::fs::File::options().write(true).open(&image).unwrap().set_len(18 * MB as u64).unwrap();
        let assets: Vec<Value> = (0..6).map(|at| json!({"name":format!("{at}.png"), "file_path":image})).collect();
        assert!(new_canvas(&store, &json!({"title":"Sea", "file_path":text, "assets":assets})).unwrap_err().to_string().contains("150 MB"));
        assert!(store.drafts().is_empty(), "nothing is left of it");
        assert!(new_canvas(&store, &json!({"title":"Sea", "file_path":text, "assets":assets[..2]})).is_ok());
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
    fn an_agent_that_opens_a_canvas_leaves_the_cards_that_others_add_at_the_same_time() {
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
    fn an_agent_replaces_and_adds_pictures_in_a_closed_canvas() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("river.canvas");
        let image = store.folder().join("water.png");
        std::fs::create_dir_all(store.folder()).unwrap();
        std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
        std::fs::write(&image, png(0)).unwrap();
        let canvas = prepared_canvas(&store, &json!({"file_path":path,"assets":[{"name":"old.png","file_path":image}]}), false).unwrap();
        let args = json!({"canvas_id":canvas.id,"assets":[{"name":"old.png","file_path":image},{"name":"new.png","file_path":image}]});
        for running in [true, false] {
            store.tidy();
            let bytes = png(if running { 1 } else { 2 });
            std::fs::write(&image, &bytes).unwrap();
            let request = prepare_open(&store, &args, running.then(Vec::new)).unwrap();
            if running {
                use crate::mcp::{Change, Event, Host, Message, connection};
                let mut host = Host::new(store.clone());
                let (connection, _heard) = connection(1);
                let message = Message::Call { id: 1, name: "open".into(), args: request };
                host.receive(Event { connection, message }, &mut []);
                let Some(Change::Load(opening)) = host.take_changes().pop() else { panic!("The closed canvas must load first") };
                host.open(opening, store.load(&canvas.id).transpose(), &mut []);
                assert!(host.take_changes().iter().any(|change| matches!(change, Change::Save(id) if *id == canvas.id)));
                let saver = crate::store::Saver::new(store.clone(), |_| {});
                saver.save(host.unpark(&canvas.id).unwrap(), false);
                assert!(saver.flush().is_none());
            }
            store.tidy();
            store.load(&canvas.id).unwrap().unwrap();
            for name in ["old.png", "new.png"] {
                assert_eq!(std::fs::read(store.asset(&canvas.id, name).unwrap()).unwrap(), bytes);
            }
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_gets_no_other_file_of_the_mac_by_calling_it_a_picture() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir_all(store.folder()).unwrap();
        let file = store.folder().join("id_ed25519");
        let images = |format| { let mut bytes = std::io::Cursor::new(vec![]); image::DynamicImage::new_rgb8(1, 1).write_to(&mut bytes, format).unwrap(); bytes.into_inner() };
        let [jpeg, gif, webp] = [image::ImageFormat::Jpeg, image::ImageFormat::Gif, image::ImageFormat::WebP].map(images);
        let svg = br#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "x"><svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#.to_vec();
        let real = [("a.png", png(0)), ("b.jpg", jpeg.clone()), ("c.jpeg", jpeg), ("d.gif", gif), ("e.webp", webp), ("f.svg", svg), ("g.pdf", b"%PDF-1.7".to_vec())];
        store.put_asset("canvas", "there.png", b"there").unwrap();
        // A JPEG that is called .png is still a picture.
        let family = |name: &str| if name.ends_with(".svg") || name.ends_with(".pdf") { name.split('.').nth(1).unwrap().to_string() } else { "picture".into() };
        let secrets: [&[u8]; 4] = [b"hunter2", b"<config><key>hunter2</key></config>", b"<hunter2", b"\xffhunter2"];
        for (name, bytes) in &real {
            for wrong in secrets.into_iter().chain(real.iter().filter(|(other, _)| family(other) != family(name)).map(|(_, bytes)| bytes.as_slice())) {
                std::fs::write(&file, wrong).unwrap();
                // Every way of an agent to bring a file: with a new canvas, with a saved one, with a change and with an answer.
                let args = json!({ "canvas": "canvas", "title": "A", "content": "a", "assets": [{ "name": name, "file_path": file }] });
                let errors = [new_canvas(&store, &args).map(drop), add_files(&store, "canvas", &check_files(&args).unwrap()), NewFiles { canvas: "canvas".into(), files: check_files(&args).unwrap() }.add(&store)].map(|result| format!("{:?}", result.expect_err(name)));
                assert!(errors.iter().all(|error| error.contains(name) && !error.contains("hunter2")), "{errors:?}");
                assert_eq!(store.files("canvas").unwrap().keys().collect::<Vec<_>>(), ["there.png"]);
            }
            std::fs::write(&file, bytes).unwrap();
            add_files(&store, "good", &[(name.to_string(), file.clone())]).unwrap();
            assert_eq!(&std::fs::read(store.asset("good", name).unwrap()).unwrap(), bytes);
        }
        assert!(store.drafts().is_empty(), "no canvas is left behind");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn an_agent_opens_only_the_kinds_of_file_that_the_person_can_open() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir_all(store.folder()).unwrap();
        let open = |name: &str| prepared_canvas(&store, &json!({ "title": "A", "file_path": store.folder().join(name) }), true);
        for name in ["a.md", "b.markdown", "c.TXT", "d.json"] {
            std::fs::write(store.folder().join(name), "Words").unwrap();
            let canvas = open(name).unwrap();
            assert_eq!(canvas.document(&canvas.root_id).unwrap().markdown, "Words");
        }
        // A link gives a file another name.
        for (name, link) in [("id_ed25519", "e.md"), ("shell.env", "f.txt"), ("page.html", "g.json"), ("secret", "h.canvas")] {
            std::fs::write(store.folder().join(name), r#"{ "key": "hunter2" }"#).unwrap();
            std::os::unix::fs::symlink(store.folder().join(name), store.folder().join(link)).unwrap();
            for name in [name, link] {
                let error = format!("{:?}", open(name).expect_err(name));
                assert!(error.contains(".md") && !error.contains("hunter2"), "{error}");
            }
        }
        assert!(open("gone.md").unwrap_err().to_string().starts_with("ENOENT"));
        // A PDF says itself what it is.
        std::fs::copy("tests/fixtures/pdfs/mixed.pdf", store.folder().join("paper")).unwrap();
        assert!(open("paper").unwrap().documents.values().all(|document| !document.extension("pdf").is_null()));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
