//! Files to share: `.rabbithole` files and snapshots, which are pages that open in any browser.

use super::{Hole, assets, blocks, format, ids};
use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const MB: usize = 1024 * 1024;
const PAYLOAD_OPEN: &str = r#"<script type="application/vnd.rabbithole+json" id="rabbithole-portable">"#;
const PAYLOAD_CLOSE: &str = "</script>";

pub type Files = BTreeMap<String, Vec<u8>>;

/// The text of a `.rabbithole` file.
pub fn export(hole: &Hole, files: &Files) -> String {
    serde_json::to_string_pretty(&envelope(format::write(hole, &hole.updated_at), files)).expect("JSON values can always be written") + "\n"
}

fn envelope(hole: Value, files: &Files) -> Value {
    let files: Map<String, Value> = files.iter().filter(|(_, bytes)| !bytes.is_empty()).map(|(name, bytes)| (name.clone(), BASE64.encode(bytes).into())).collect();
    json!({ "format": "rabbithole", "format_version": 1, "hole": hole, "assets": files })
}

/// Reads a `.rabbithole` file or a snapshot page.
pub fn import(text: &str) -> Result<(Hole, Files)> {
    if text.len() > 160 * MB {
        bail!("Import failed: file exceeds 160 MB.");
    }
    if text.trim_start().starts_with('<') { read(payload(text)?, "snapshot payload") } else { read(text, ".rabbithole") }
}

fn payload(page: &str) -> Result<&str> {
    let Some((_, rest)) = page.split_once(PAYLOAD_OPEN) else {
        if page.contains("rabbithole-portable") || page.contains("application/vnd.rabbithole+json") {
            bail!("Snapshot import failed: the portable payload element is malformed.");
        }
        bail!("Snapshot import failed: portable payload is missing.");
    };
    if rest.contains(PAYLOAD_OPEN) {
        bail!("Snapshot import failed: duplicate portable payload elements.");
    }
    rest.split_once(PAYLOAD_CLOSE).map(|(payload, _)| payload).context("Snapshot import failed: the portable payload element is malformed.")
}

fn read(text: &str, what: &str) -> Result<(Hole, Files)> {
    if text.len() > 150 * MB {
        bail!("Import failed: portable payload exceeds 150 MB.");
    }
    let Ok(mut file) = serde_json::from_str::<Value>(text) else { bail!("Import failed: {what} must be valid JSON.") };
    if !file.is_object() {
        bail!("Import failed: .rabbithole must be a JSON object.");
    }
    if file["hole"]["nodes"].as_array().is_some_and(|nodes| nodes.len() > 5000) {
        bail!("Import failed: portable payload exceeds 5,000 nodes.");
    }
    if file["format"] != "rabbithole" || file["format_version"].as_f64() != Some(1.) {
        bail!("Import failed: unsupported Rabbithole file format.");
    }
    if !file["hole"].is_object() {
        bail!("Import failed: file is missing a hole object.");
    }
    let Value::Object(encoded) = file["assets"].take() else { bail!("Import failed: file assets must be an object.") };
    if encoded.len() > 200 {
        bail!("Import failed: portable payload exceeds 200 assets.");
    }
    let mut files = Files::new();
    let mut total = 0;
    for (name, data) in encoded {
        assets::check_name(&name, "asset name")?;
        let Some(data) = data.as_str() else { bail!("Import failed: asset {name} must be base64.") };
        let bytes = BASE64.decode(data.split_ascii_whitespace().collect::<String>()).ok().context("Import failed: asset data is not valid base64.")?;
        if bytes.len() > assets::size_limit(&name) {
            bail!("Import failed: asset {name} exceeds {} MB.", assets::size_limit(&name) / MB);
        }
        total += bytes.len();
        if total > 140 * MB {
            bail!("Import failed: decoded assets exceed 140 MB aggregate.");
        }
        files.insert(name, bytes);
    }
    let mut hole = file["hole"].take();
    for node in hole["nodes"].as_array_mut().into_iter().flatten() {
        clean_attachments(node);
        if let Some(markdown) = node["markdown"].as_str() {
            node["markdown"] = blocks::with_ids(markdown).into();
        }
    }
    remove_keys(&mut hole);
    Ok((format::read(hole)?, files))
}

/// Removes attachments that are not images, instead of refusing the whole file.
fn clean_attachments(node: &mut Value) {
    let Some(origin) = node.get_mut("origin").and_then(Value::as_object_mut) else { return };
    let names = origin.get("attachment_assets").map(assets::attachments).unwrap_or_default();
    if !names.is_empty() {
        origin.insert("attachment_assets".into(), names.into());
    } else {
        origin.shift_remove("attachment_assets");
    }
}

/// The web version of the original keeps keys of AI providers under this name. They must never travel in a file.
fn remove_keys(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(remove_keys),
        Value::Object(fields) => {
            fields.shift_remove("rh-web-api-keys");
            fields.values_mut().for_each(remove_keys);
        }
        _ => {}
    }
}

/// A page that shows the Rabbithole in any browser, with the viewer of the original inside.
pub fn snapshot(hole: &Hole, files: &Files) -> String {
    let needed: std::collections::BTreeSet<String> = hole.nodes.values().flat_map(|node| assets::references(node)).collect();
    let files: Files = files.iter().filter(|(name, _)| needed.contains(*name)).map(|(name, bytes)| (name.clone(), bytes.clone())).collect();
    let mut saved = format::write(hole, &hole.updated_at);
    for node in saved["nodes"].as_array_mut().into_iter().flatten() {
        // Only what shapes the page is shared. What the person read or answered is not.
        if let Some(extensions) = node["extensions"].as_object_mut() {
            *extensions = ["pdf", "note", "canvas"].iter().filter_map(|name| Some((name.to_string(), extensions.get(*name)?.clone()))).collect();
        }
    }
    let uses_mermaid = hole.nodes.values().any(|node| blocks::contains(&node.markdown, "mermaid"));
    let uses_pdf = hole.nodes.values().any(|node| node.extension("pdf")["version"] == 2 && !is_true(&node.extension("pdf")["converted"]));
    let part = |is_used: bool, text: &str| if is_used { text.to_string() } else { String::new() };
    let json = serde_json::to_string(&envelope(saved, &files)).expect("JSON values can always be written");
    // The page is JavaScript and HTML at once, so these letters are written as codes.
    let json = json.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    let values = [
        ("title", escape_html(&hole.title)),
        ("mermaid", part(uses_mermaid, include_str!("../../assets/snapshot/mermaid.html"))),
        ("pdf", part(uses_pdf, include_str!("../../assets/snapshot/pdf.html"))),
        ("payload", format!("{PAYLOAD_OPEN}{json}{PAYLOAD_CLOSE}")),
    ];
    let mut rest = include_str!("../../assets/snapshot/page.html");
    let mut page = String::with_capacity(rest.len() + json.len());
    for (name, value) in values {
        let (before, after) = rest.split_once(&format!("<!--rabbithole:{name}-->")).expect("the page has a place for each part");
        page += before;
        page += &value;
        rest = after;
    }
    page + rest
}

fn is_true(value: &Value) -> bool {
    !matches!(value, Value::Null | Value::Bool(false))
}

pub fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// A name for a file made from a title.
pub fn file_name(title: &str, extension: &str) -> String {
    let words: Vec<String> = title.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_string).collect();
    let name: String = words.join("-").chars().take(60).collect();
    format!("{}.{extension}", if name.is_empty() { "untitled" } else { &name })
}

/// Gives an imported copy its own id when that id is already taken.
pub fn avoid_id(hole: &mut Hole, is_taken: impl Fn(&str) -> bool) {
    while is_taken(&hole.id) {
        hole.id = ids::whimsical();
    }
}
