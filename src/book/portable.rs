//! Files to share: `.canvas` files and snapshots, which are pages that open in any browser.

use super::{Canvas, assets, blocks, ids, state::Saved};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

const MB: usize = 1024 * 1024;
const PAYLOAD_OPEN: &str = r#"<script type="application/json" id="commonplace-canvas">"#;
const PAYLOAD_CLOSE: &str = "</script>";

/// How many pictures and PDFs a file can have.
pub const MOST_ASSETS: usize = 200;
/// How long the text of a file can be, with its pictures and PDFs in it.
const MOST_BYTES: usize = 150 * MB;

/// Whether a file has room for pictures and PDFs of these sizes beside its document. Base64 takes a third more.
pub fn check_room(document: usize, assets: &[usize]) -> Result<()> {
    ensure!(assets.len() <= MOST_ASSETS, "A canvas can have at most {MOST_ASSETS} pictures and PDFs.");
    let size = document + assets.iter().map(|size| size.div_ceil(3) * 4).sum::<usize>();
    ensure!(size <= MOST_BYTES, "A canvas can have at most {} MB with its pictures and PDFs.", MOST_BYTES / MB);
    Ok(())
}

pub type Files = BTreeMap<String, Vec<u8>>;

fn check_payload(size: usize, action: &str) -> Result<()> {
    ensure!(size <= MOST_BYTES, "{action} failed: portable payload exceeds {} MB.", MOST_BYTES / MB);
    Ok(())
}

fn check_counts(file: &Value, count: usize, action: &str) -> Result<()> {
    ensure!(file["nodes"].as_array().is_none_or(|documents| documents.len() <= 5000), "{action} failed: portable payload exceeds 5,000 documents.");
    ensure!(count <= MOST_ASSETS, "{action} failed: portable payload exceeds {MOST_ASSETS} assets.");
    Ok(())
}

fn check_asset(name: &str, size: usize, total: &mut usize, action: &str) -> Result<()> {
    ensure!(size <= assets::size_limit(name), "{action} failed: asset {name} exceeds {} MB.", assets::size_limit(name) / MB);
    *total += size;
    ensure!(*total <= 140 * MB, "{action} failed: decoded assets exceed 140 MB aggregate.");
    Ok(())
}

/// Writes only canvases that fit the limits for opening a file again.
pub fn export(canvas: &Canvas, files: &Files) -> Result<String> {
    let file = Saved::of(canvas, &canvas.updated_at).file;
    let files = shown_in(&file, files, canvas.state.attachments.iter());
    check_counts(&file, files.len(), "Save")?;
    let mut total = 0;
    for (name, bytes) in &files {
        assets::check_name(name, "asset name")?;
        check_asset(name, bytes.len(), &mut total, "Save")?;
    }
    let text = serde_json::to_string_pretty(&with_assets(file, files))? + "\n";
    check_payload(text.len(), "Save")?;
    Ok(text)
}

/// Collect exact references once, including pictures in earlier versions.
pub(crate) fn references(value: &Value) -> BTreeSet<String> {
    fn collect(value: &Value, names: &mut BTreeSet<String>) {
        match value {
            Value::Array(values) => values.iter().for_each(|value| collect(value, names)),
            Value::Object(fields) => {
                for (key, value) in fields {
                    match key.as_str() {
                        "attachment_assets" => names.extend(assets::attachments(value)),
                        "asset" | "crop_asset" | "file" | "background" => names.extend(value.as_str().map(str::to_string)),
                        _ => collect(value, names),
                    }
                }
            }
            Value::String(text) => names.extend(assets::images_in(text)),
            _ => {}
        }
    }
    let mut names = BTreeSet::new();
    collect(value, &mut names);
    names
}

fn shown_in<'a, 'b>(file: &Value, files: &'a Files, attached: impl Iterator<Item = &'b String>) -> BTreeMap<&'a String, &'a Vec<u8>> {
    let mut names = references(file);
    names.extend(attached.cloned());
    files.iter().filter(|(name, bytes)| !bytes.is_empty() && names.contains(*name)).collect()
}

fn with_assets(mut file: Value, files: BTreeMap<&String, &Vec<u8>>) -> Value {
    let files: Map<String, Value> = files.into_iter().map(|(name, bytes)| (name.clone(), BASE64.encode(bytes).into())).collect();
    file["commonplace"]["assets"] = files.into();
    file
}

/// Opens a `.canvas` file or a snapshot page without anything that this app may know about it.
pub fn import(text: &str) -> Result<(Canvas, Files)> {
    let (saved, files) = read(text)?;
    Ok((saved.open()?, files))
}

/// Reads a `.canvas` file or a snapshot page.
pub fn read(text: &str) -> Result<(Saved, Files)> {
    if text.len() > 160 * MB {
        bail!("Import failed: file exceeds 160 MB.");
    }
    if text.trim_start().starts_with('<') { parse(payload(text)?, "snapshot payload") } else { parse(text, ".canvas") }
}

fn payload(page: &str) -> Result<&str> {
    let Some((_, rest)) = page.split_once(PAYLOAD_OPEN) else {
        if page.contains("commonplace-canvas") || page.contains("application/json") {
            bail!("Snapshot import failed: the portable payload element is malformed.");
        }
        bail!("Snapshot import failed: portable payload is missing.");
    };
    if rest.contains(PAYLOAD_OPEN) {
        bail!("Snapshot import failed: duplicate portable payload elements.");
    }
    rest.split_once(PAYLOAD_CLOSE).map(|(payload, _)| payload).context("Snapshot import failed: the portable payload element is malformed.")
}

fn parse(text: &str, what: &str) -> Result<(Saved, Files)> {
    check_payload(text.len(), "Import")?;
    let Ok(mut file) = serde_json::from_str::<Value>(text) else { bail!("Import failed: {what} must be valid JSON.") };
    if !file.is_object() {
        bail!("Import failed: .canvas must be a JSON object.");
    }
    let encoded = match file.get_mut("commonplace").and_then(Value::as_object_mut).and_then(|meta| meta.shift_remove("assets")) {
        None => Map::new(),
        Some(Value::Object(files)) => files,
        _ => bail!("Import failed: file assets must be an object."),
    };
    check_counts(&file, encoded.len(), "Import")?;
    let mut files = Files::new();
    let mut total = 0;
    for (name, data) in encoded {
        assets::check_name(&name, "asset name")?;
        let Some(data) = data.as_str() else { bail!("Import failed: asset {name} must be base64.") };
        let bytes = BASE64.decode(data.split_ascii_whitespace().collect::<String>()).ok().context("Import failed: asset data is not valid base64.")?;
        check_asset(&name, bytes.len(), &mut total, "Import")?;
        files.insert(name, bytes);
    }
    for document in file.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(meta) = document.get_mut("commonplace") { clean_attachments(meta); }
        if let Some(markdown) = document["text"].as_str() {
            document["text"] = blocks::with_ids(markdown).into();
        }
    }
    let mut saved = Saved::from_file(file);
    if !saved.is_old() && !files.is_empty() {
        let used = references(&saved.file);
        saved.state["attachments"] = Value::Array(files.keys().filter(|name| !used.contains(*name)).cloned().map(Value::String).collect());
    }
    Ok((saved, files))
}

/// Removes attachments that are not images, instead of refusing the whole file.
fn clean_attachments(document: &mut Value) {
    let Some(origin) = document.get_mut("origin").and_then(Value::as_object_mut) else { return };
    let names = origin.get("attachment_assets").map(assets::attachments).unwrap_or_default();
    if !names.is_empty() {
        origin.insert("attachment_assets".into(), names.into());
    } else {
        origin.shift_remove("attachment_assets");
    }
}

/// A page that shows the canvas in any browser, with a viewer inside.
pub fn snapshot(canvas: &Canvas, files: &Files) -> String {
    let mut saved = Saved::of(canvas, &canvas.updated_at).file;
    for document in saved["nodes"].as_array_mut().into_iter().flatten() {
        // Only what shapes the page is shared, and only the version that is shown.
        if let Some(extensions) = document["commonplace"]["extensions"].as_object_mut() {
            *extensions = ["pdf", "note", "canvas"].iter().filter_map(|name| Some((name.to_string(), extensions.get(*name)?.clone()))).collect();
        }
        // Nobody sees the instruction of a quick question or a reaction on the page, and it can be private.
        if let Some(origin) = document["commonplace"]["origin"].as_object_mut() {
            origin.shift_remove("instruction");
        }
    }
    let title = escape_html(saved["commonplace"]["title"].as_str().unwrap_or_default());
    let nodes = saved["nodes"].as_array().expect("a saved canvas has nodes");
    let uses_mermaid = nodes.iter().any(|node| blocks::contains(node["text"].as_str().unwrap_or_default(), "mermaid"));
    let uses_pdf = nodes.iter().map(|node| &node["commonplace"]["extensions"]["pdf"]).any(|pdf| pdf["version"] == 2 && !is_true(&pdf["converted"]));
    let part = |is_used: bool, text: &str| if is_used { text.to_string() } else { String::new() };
    let files = shown_in(&saved, files, std::iter::empty());
    let json = serde_json::to_string(&with_assets(saved, files)).expect("JSON values can always be written");
    // The page is JavaScript and HTML at once, so these letters are written as codes.
    let json = json.replace('<', "\\u003c").replace('>', "\\u003e").replace('&', "\\u0026").replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
    let values = [
        ("title", title),
        ("mermaid", part(uses_mermaid, include_str!("../../assets/snapshot/mermaid.html"))),
        ("pdf", part(uses_pdf, include_str!("../../assets/snapshot/pdf.html"))),
        ("payload", format!("{PAYLOAD_OPEN}{json}{PAYLOAD_CLOSE}")),
    ];
    let mut rest = include_str!("../../assets/snapshot/page.html");
    let mut page = String::with_capacity(rest.len() + json.len());
    for (name, value) in values {
        let (before, after) = rest.split_once(&format!("<!--commonplace:{name}-->")).expect("the page has a place for each part");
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

/// macOS takes names of up to 255 bytes, with the ending.
const LONGEST_NAME: usize = 200;

/// A name for a file made from a title, without the letters that Finder does not take.
pub fn file_name(title: &str, extension: &str) -> String {
    let name: String = title.chars().map(|letter| if matches!(letter, '/' | ':' | '\\') || letter.is_control() { '-' } else { letter }).collect();
    let name = name[..name.floor_char_boundary(LONGEST_NAME)].trim_matches(|letter: char| letter == '.' || letter.is_whitespace());
    format!("{}.{extension}", if name.is_empty() { "Untitled" } else { name })
}

#[test]
fn a_title_becomes_a_name_that_the_disk_takes() {
    assert_eq!(["Реки / 2026", "...", "", "a:b"].map(|title| file_name(title, "canvas")), ["Реки - 2026.canvas", "Untitled.canvas", "Untitled.canvas", "a-b.canvas"]);
    assert_eq!(file_name(&"🐇".repeat(90), "canvas"), format!("{}.canvas", "🐇".repeat(50)));
}

/// The id for a canvas that arrives, or another one when that id is already taken.
pub fn free_id(mut id: String, is_taken: impl Fn(&str) -> bool) -> String {
    while is_taken(&id) {
        id = ids::whimsical();
    }
    id
}

#[test]
fn a_browser_loads_nothing_from_the_web_for_a_snapshot() {
    let page = snapshot(&Canvas::new("Title", "![x](https://e.org/x.png)", None), &Files::new());
    let rules = page.split_once("Content-Security-Policy\" content=\"").unwrap().1.split_once('"').unwrap().0;
    assert!(rules.starts_with("default-src 'none'; ") && !rules.contains("http") && !rules.contains('*'), "{rules}");
    assert!(page.find("Content-Security-Policy").unwrap() < page.find("<script").unwrap().min(page.find("<style").unwrap()), "the rules hold from the start");
}

/// A diagram has the data of its pictures in its text, and Mermaid shows an error instead of a text with more than 50,000 letters.
#[test]
fn a_diagram_may_be_as_long_as_the_pictures_in_it() {
    for page in [include_str!("../../assets/snapshot/page.html"), include_str!("../../assets/drawing/page.js")] {
        let options = page.split_once("mermaid.initialize({").or_else(|| page.split_once("n.initialize({")).unwrap().1.split_once("suppressErrorRendering").unwrap().0;
        let most = options.split_once("maxTextSize:").expect("the limit of Mermaid holds").1.split(',').next().unwrap().trim();
        assert!(most.parse::<f64>().unwrap() >= MOST_BYTES as f64, "{most}");
    }
}

/// Both are changes by hand to finished JavaScript, and another build of it would lose them. Without them, a diagram with a picture that
/// is not in the file shows no words, and a PDF is read on the thread that also scrolls, because WebKit keeps a file on the disk from its worker.
#[test]
fn the_page_draws_diagrams_without_their_pictures_and_starts_the_worker_of_a_pdf_itself() {
    let page = include_str!("../../assets/snapshot/page.html");
    assert!(page.contains(r#"}catch(e){r=await n.render("cp-mermaid-"+ ++xd,"#));
    assert!(include_str!("../../assets/snapshot/pdf.html").contains(r#"t.startsWith("blob:")||T.isSameOrigin("#));
}

/// The page is made of finished JavaScript, so only this connects its rule with the name in the file.
#[test]
fn the_page_knows_a_height_that_was_chosen() {
    assert!(include_str!("../../assets/snapshot/page.html").contains(&format!("e.view.{}||", super::FIXED_HEIGHT)));
}
