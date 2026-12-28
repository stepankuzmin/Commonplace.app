//! A JSON Canvas file: reading, checking and writing it without losing anything other apps put there.

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::{fs, io::Write, path::Path, sync::Arc};

pub type Record = Map<String, Value>;

#[derive(Clone, Default)]
pub struct Document {
    /// The whole file except for the contents of `nodes` and `edges`, which stay here as empty placeholders to keep their place.
    pub root: Record,
    pub nodes: Vec<Arc<Record>>,
    pub edges: Vec<Arc<Record>>,
}

/// The field that holds the content of each type of card.
pub fn content_field(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "text" => "text",
        "file" => "file",
        "link" => "url",
        "group" => "label",
        _ => return None,
    })
}

pub fn integer(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value.as_i64().or_else(|| value.as_f64().filter(|n| n.fract() == 0. && n.abs() < 9e15).map(|n| n as i64))
}

pub fn string<'a>(record: &'a Record, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

impl Document {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        const INVALID: &str = "The canvas can’t be opened because it isn’t in the correct format.";
        let Ok(Value::Object(mut root)) = serde_json::from_slice(bytes) else { bail!(INVALID) };
        let mut list = |key: &str| -> Result<Vec<Arc<Record>>> {
            let Some(value) = root.get_mut(key) else { return Ok(vec![]) };
            let Value::Array(items) = std::mem::replace(value, json!([])) else { bail!(INVALID) };
            items
                .into_iter()
                .map(|item| match item {
                    Value::Object(record) => Ok(Arc::new(record)),
                    _ => bail!(INVALID),
                })
                .collect()
        };
        let nodes = list("nodes")?;
        let edges = list("edges")?;
        let mut ids = std::collections::HashSet::new();
        for node in &nodes {
            let id = string(node, "id").context(INVALID)?;
            let field = content_field(string(node, "type").unwrap_or("")).context(INVALID)?;
            let content = node.get(field);
            let valid = ids.insert(id)
                && (content.is_some_and(Value::is_string) || (field == "label" && content.is_none()))
                && integer(node.get("x")).is_some()
                && integer(node.get("y")).is_some()
                && integer(node.get("width")).is_some_and(|n| n > 0)
                && integer(node.get("height")).is_some_and(|n| n > 0);
            if !valid {
                bail!(INVALID)
            }
        }
        for edge in &edges {
            let known = |key| string(edge, key).is_some_and(|id| ids.contains(id));
            if string(edge, "id").is_none() || !known("fromNode") || !known("toNode") {
                bail!(INVALID)
            }
        }
        Ok(Self { root, nodes, edges })
    }

    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut root = self.root.clone();
        let list = |records: &[Arc<Record>]| records.iter().map(|r| Value::Object((**r).clone())).collect::<Vec<_>>();
        root.insert("nodes".into(), Value::Array(list(&self.nodes)));
        root.insert("edges".into(), Value::Array(list(&self.edges)));
        Ok(serde_json::to_vec_pretty(&root)?)
    }

    /// Writes the canvas. `original` is what the file held when it was last read or written;
    /// if the file holds something else now, another app changed it and it is left alone.
    pub fn write(&self, file: &Path, original: Option<&[u8]>) -> Result<Vec<u8>> {
        let bytes = self.to_bytes()?;
        if let Some(original) = original
            && fs::read(file)? != original
        {
            bail!("The canvas changed on disk. Use Save As to keep your edits in a separate file.");
        }
        write_atomically(file, &bytes)?;
        Ok(bytes)
    }
}

/// Replaces a file in one step, so a crash leaves either the old or the new contents.
pub fn write_atomically(file: &Path, bytes: &[u8]) -> Result<()> {
    // Renaming over a link would replace the link instead of the file it points to.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let folder = file.parent().context("The file has no folder.")?;
    let temporary = folder.join(format!(".{}.tmp", new_id()));
    let result = (|| {
        let mut output = fs::File::create_new(&temporary)?;
        output.write_all(bytes)?;
        output.sync_all()?;
        if let Ok(old) = fs::metadata(&file) {
            fs::set_permissions(&temporary, old.permissions())?;
        }
        fs::rename(&temporary, &file)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"{
  "vendor": {"theme": "x", "list": [1, 2.5, null]},
  "nodes": [
    {"id": "a", "type": "text", "x": -10, "y": 20, "width": 300, "height": 200, "text": "# Hi\n\nЮникод 🙂", "color": "4", "custom": {"deep": [true]}},
    {"id": "g", "type": "group", "x": 0, "y": 0, "width": 10, "height": 10, "background": "a.png"},
    {"id": "f", "type": "file", "x": 0, "y": 0, "width": 10, "height": 10, "file": "Note.md", "subpath": "#Part"}
  ],
  "edges": [{"id": "e", "fromNode": "a", "toNode": "f", "toEnd": "none", "extra": 1}],
  "after": 7
}"##;

    fn folder() -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(new_id());
        fs::create_dir(&folder).unwrap();
        folder
    }

    #[test]
    fn a_round_trip_keeps_unknown_fields_and_their_order() {
        let document = Document::parse(SAMPLE.as_bytes()).unwrap();
        let saved = document.to_bytes().unwrap();
        let (before, after): (Value, Value) = (serde_json::from_str(SAMPLE).unwrap(), serde_json::from_slice(&saved).unwrap());
        assert_eq!(before, after);
        let keys = |v: &Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(keys(&before), keys(&after));
        assert_eq!(keys(&before["nodes"][0]), keys(&after["nodes"][0]));
    }

    #[test]
    fn saving_does_not_overwrite_a_change_by_another_app() {
        let folder = folder();
        let file = folder.join("a.canvas");
        fs::write(&file, SAMPLE).unwrap();
        let mut document = Document::parse(SAMPLE.as_bytes()).unwrap();
        Arc::make_mut(&mut document.nodes[0]).insert("x".into(), json!(99));
        let written = document.write(&file, Some(SAMPLE.as_bytes())).unwrap();
        assert_eq!(fs::read(&file).unwrap(), written);

        fs::write(&file, "changed elsewhere").unwrap();
        let error = document.write(&file, Some(&written)).unwrap_err();
        assert!(error.to_string().contains("changed on disk"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "changed elsewhere");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1, "no temporary files stay behind");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn saving_through_a_link_keeps_the_link() {
        let folder = folder();
        let (file, link) = (folder.join("a.canvas"), folder.join("link.canvas"));
        fs::write(&file, SAMPLE).unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let written = Document::parse(SAMPLE.as_bytes()).unwrap().write(&link, Some(SAMPLE.as_bytes())).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(fs::read(&file).unwrap(), written);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn broken_canvases_are_refused() {
        for bad in [
            "[]",
            r#"{"nodes": 1}"#,
            r#"{"nodes": [{"id": "a", "type": "text", "x": 0.5, "y": 0, "width": 1, "height": 1, "text": ""}]}"#,
            r#"{"nodes": [{"id": "a", "type": "text", "x": 0, "y": 0, "width": 0, "height": 1, "text": ""}]}"#,
            r#"{"nodes": [], "edges": [{"id": "e", "fromNode": "a", "toNode": "b"}]}"#,
        ] {
            assert!(Document::parse(bad.as_bytes()).is_err(), "{bad}");
        }
        assert!(Document::parse(b"{}").is_ok());
    }
}
