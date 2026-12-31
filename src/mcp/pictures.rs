//! Pictures of PDF pages, which an agent reads as files. The app only says what to draw, and this process draws it, so that
//! nobody at the canvas waits for it. The files are gone when the question is answered or the agent leaves.

use crate::{
    book::ids,
    pdf::{Area, convert, draw::PdfFile, page::Page},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{collections::{HashMap, HashSet}, os::unix::fs::DirBuilderExt, path::PathBuf, sync::Mutex};

pub struct Pictures {
    /// Only this user can open it.
    folder: PathBuf,
    /// The files of each question.
    files: Mutex<HashMap<String, Vec<PathBuf>>>,
    /// The requests for the text of a PDF.
    texts: Mutex<HashSet<String>>,
}

impl Pictures {
    pub fn new() -> Pictures {
        Pictures { folder: std::env::temp_dir().join(format!("commonplace-pictures-{}", ids::uuid())), files: Mutex::default(), texts: Mutex::default() }
    }

    fn keep(&self, request: &str, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&self.folder)?;
        let path = self.folder.join(format!("{name}.png"));
        std::fs::write(&path, bytes)?;
        self.files.lock().unwrap().entry(request.to_string()).or_default().push(path.clone());
        Ok(path)
    }

    /// Whether something has to be drawn before the agent gets this event.
    pub fn are_missing(event: &Value) -> bool {
        event["area"].is_object() || event["asset"].is_string()
    }

    /// Whether this request wants the text of a PDF.
    pub fn is_text(&self, request: &str) -> bool {
        self.texts.lock().unwrap().contains(request)
    }

    /// Draws every page of the PDF that an event wants the text of, and puts the places of the files into the event.
    pub fn draw_pages(&self, store: &Store, event: &mut Value) -> Result<()> {
        let request = event["request"].as_str().unwrap_or_default().to_string();
        // It may be sent again.
        self.forget(&request);
        let asset = event.as_object_mut().and_then(|event| event.shift_remove("asset")).unwrap_or_default();
        let pdf_file = PdfFile::open(&store.asset(event["canvas"].as_str().unwrap_or_default(), asset.as_str().unwrap_or_default())?)?;
        for page in event["pages"].as_array_mut().into_iter().flatten() {
            let drawn = Page::read(page).context("The PDF has a page that cannot be drawn.")?;
            let path = self.keep(&request, &format!("page-{:03}-{}", drawn.number, ids::short()), &convert::picture(&pdf_file, &drawn)?)?;
            *page = json!({ "n": drawn.number, "image_path": path });
        }
        self.texts.lock().unwrap().insert(request);
        Ok(())
    }

    /// Draws the part of a page that a question is about, and puts the place of the file into the event.
    pub fn draw_area(&self, store: &Store, mut event: Value) -> Value {
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_string();
        let (canvas, request) = (text("canvas"), text("request"));
        let draw = || -> Option<Value> {
            let area = Area::read(&event["area"])?;
            let file = area.picture(store, &canvas).and_then(|bytes| self.keep(&request, &format!("area-{}", ids::short()), &bytes));
            // The question is worth more than its picture.
            let path = file.inspect_err(|error| eprintln!("[commonplace] a part of a page could not be drawn: {error}")).ok()?;
            Some(json!({ "page": area.page(), "image_path": path }))
        };
        match draw() {
            Some(area) => event["area"] = area,
            None => drop(event.as_object_mut().and_then(|event| event.shift_remove("area"))),
        }
        event
    }

    /// A file that the agent got from here.
    pub fn find(&self, path: &str) -> Option<PathBuf> {
        self.files.lock().unwrap().values().flatten().find(|file| file.as_os_str() == path).cloned()
    }

    pub fn forget(&self, request: &str) {
        for file in self.files.lock().unwrap().remove(request).into_iter().flatten() {
            let _ = std::fs::remove_file(file);
        }
    }

    pub fn forget_all(&self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The most bytes of an image that an agent gets.
const LARGEST: usize = 5 * 1024 * 1024;

/// Adds the file itself to what the canvas says about it: an image, the picture of a page or the source of a drawing. `found` names a
/// file that a card shows.
pub fn with_file(store: &Store, mut found: Value) -> Result<Value> {
    let page = found.as_object_mut().and_then(|found| found.shift_remove("draw"));
    let text = |name: &str| found[name].as_str().unwrap_or_default().to_string();
    let (path, kind) = (store.asset(&text("canvas"), &text("name"))?, text("media_type"));
    let image = match page {
        Some(page) => {
            let page = Page::read(&page).context("The PDF has a page that cannot be drawn.")?;
            Some(("image/png", convert::picture(&PdfFile::open(&path)?, &page)?))
        }
        None if kind == "image/svg+xml" => {
            let source = std::fs::read(&path)?;
            ensure!(source.len() <= LARGEST, "The image is too large to look at.");
            found["text"] = String::from_utf8_lossy(&source).into_owned().into();
            None
        }
        None if kind.starts_with("image/") => {
            let bytes = std::fs::read(&path)?;
            ensure!(bytes.len() <= LARGEST, "The image is too large to look at.");
            Some((kind.as_str(), bytes))
        }
        None => None,
    };
    let mut result = json!({ "content": [{ "type": "text", "text": found.to_string() }] });
    if let Some((kind, bytes)) = image {
        result["content"].as_array_mut().expect("it is a list").push(json!({ "type": "image", "data": BASE64_STANDARD.encode(bytes), "mimeType": kind }));
    }
    Ok(result)
}

#[test]
fn an_agent_gets_images_as_images_and_drawings_as_text() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    store.put_asset("canvas", "a.png", b"png").unwrap();
    store.put_asset("canvas", "a.svg", b"<svg/>").unwrap();
    let file = |name: &str, kind: &str| with_file(&store, json!({ "canvas": "canvas", "name": name, "media_type": kind }));
    assert_eq!(file("a.png", "image/png").unwrap()["content"][1], json!({ "type": "image", "data": "cG5n", "mimeType": "image/png" }));
    let drawing = file("a.svg", "image/svg+xml").unwrap();
    assert!(drawing["content"].as_array().unwrap().len() == 1 && drawing["content"][0]["text"].as_str().unwrap().contains("<svg/>"));
    assert!(file("gone.png", "image/png").is_err());
    std::fs::remove_dir_all(store.folder()).unwrap();
}
