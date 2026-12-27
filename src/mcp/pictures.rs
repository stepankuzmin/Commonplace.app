//! Pictures of PDF pages, which an agent reads as files. The app only says what to draw, and this process draws it, so that
//! nobody at the canvas waits for it. The files are gone when the question is answered or the agent leaves.

use crate::{hole::ids, pdf::Region, store::Store};
use anyhow::Result;
use serde_json::{Value, json};
use std::{collections::HashMap, os::unix::fs::DirBuilderExt, path::PathBuf, sync::Mutex};

pub struct Pictures {
    /// Only this user can open it.
    folder: PathBuf,
    /// The files of each question.
    files: Mutex<HashMap<String, Vec<PathBuf>>>,
}

impl Pictures {
    pub fn new() -> Pictures {
        Pictures { folder: std::env::temp_dir().join(format!("rabbithole-pictures-{}", ids::uuid())), files: Mutex::default() }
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
        event["region"].is_object()
    }

    /// Draws what an event is about, and puts the place of the file into it.
    pub fn draw(&self, store: &Store, mut event: Value) -> Value {
        let text = |name: &str| event[name].as_str().unwrap_or_default().to_string();
        let (hole, request) = (text("hole_id"), text("request_id"));
        let draw = || -> Option<Value> {
            let region = Region::read(&event["region"])?;
            let file = region.picture(store, &hole).and_then(|bytes| self.keep(&request, &format!("region-{}", ids::short()), &bytes));
            // The question is worth more than its picture.
            let path = file.inspect_err(|error| eprintln!("[rabbithole] a part of a page could not be drawn: {error}")).ok()?;
            Some(json!({ "page": region.page(), "image_path": path }))
        };
        match draw() {
            Some(region) => event["region"] = region,
            None => drop(event.as_object_mut().and_then(|event| event.shift_remove("region"))),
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
