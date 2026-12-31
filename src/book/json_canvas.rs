//! JSON Canvas 1.0. Only the reading trail needs a tree. Keep the complete graph for saving.

use super::{
    Canvas, Document,
    anchor::{self, number},
    assets, ids,
    log::Log,
    proposals,
    versions::{self, ARCHIVE, Archive, VERSIONS},
};
use anyhow::{Context, Result, bail, ensure};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub(crate) struct JsonCanvas {
    fields: Map<String, Value>,
    nodes: HashMap<String, Value>,
    edges: Vec<Value>,
}

impl Canvas {
    /// Every connection in the file, also the ones between cards that are not on the canvas now.
    pub(super) fn edges(&self) -> impl Iterator<Item = &Value> {
        self.json_canvas.edges.iter()
    }

    pub(super) fn edges_mut(&mut self) -> &mut Vec<Value> {
        &mut Arc::make_mut(&mut self.json_canvas).edges
    }

    /// What the file says about a card in the words of JSON Canvas, such as its color.
    pub(super) fn json_fields(&self) -> &HashMap<String, Value> {
        &self.json_canvas.nodes
    }

    pub(super) fn set_json_fields(&mut self, id: &str, fields: Option<Value>) {
        let nodes = &mut Arc::make_mut(&mut self.json_canvas).nodes;
        match fields {
            Some(fields) => drop(nodes.insert(id.to_string(), fields)),
            None => drop(nodes.remove(id)),
        }
    }

    /// Changes one of these fields, and the text that stands for the card.
    pub(super) fn set_json_field(&mut self, id: &str, field: &str, value: &str) {
        let mut fields = self.json_canvas.nodes.get(id).cloned().unwrap_or_else(|| json!({ "type": "text" }));
        fields[field] = value.into();
        let part = |name: &str| fields[name].as_str().unwrap_or_default();
        let shown = match part("type") {
            "link" => Some(part("url").to_string()),
            "file" => Some(format!("{}{}", part("file"), part("subpath"))),
            "group" => Some(part("label").to_string()),
            _ => None,
        };
        if let (Some(shown), Some(document)) = (shown, self.document_mut(id)) {
            document.markdown = shown;
        }
        self.set_json_fields(id, Some(fields));
    }

    /// Whether a card is text, a link, a file or a group in the file.
    pub(super) fn json_type(&self, id: &str) -> &str {
        self.json_canvas.nodes.get(id).and_then(|raw| raw["type"].as_str()).unwrap_or("text")
    }
}

/// Whether a connection was made to say something other than which card is the parent.
pub(super) fn is_reference(edge: &Value) -> bool {
    edge["commonplace"]["role"] == "reference"
}

fn default_size(root: bool) -> (f64, f64) {
    let (width, height) = if root { super::ROOT_SIZE } else { super::CHILD_SIZE };
    (width.into(), height.into())
}

fn array(fields: &mut Map<String, Value>, key: &str) -> Result<Vec<Value>> {
    match fields.shift_remove(key) {
        None => Ok(vec![]),
        Some(Value::Array(items)) => Ok(items),
        _ => bail!("Canvas {key} must be an array"),
    }
}

fn string<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key].as_str().with_context(|| format!("Canvas {key} must be a string"))
}

pub fn read(file: Value) -> Result<Canvas> {
    let Value::Object(mut fields) = file else { bail!("Expected a JSON Canvas object") };
    ensure!(!fields.contains_key("schema_version") && !fields.contains_key("format_version"), "Expected JSON Canvas");
    let mut meta = fields.shift_remove("commonplace").unwrap_or_default();
    ensure!(meta.is_null() || meta.is_object(), "Invalid Commonplace metadata");
    let mut documents = IndexMap::new();
    let mut extras = HashMap::new();
    for mut raw in array(&mut fields, "nodes")? {
        let id = string(&raw, "id")?.to_owned();
        ensure!(!documents.contains_key(&id), "Duplicate node {id}");
        let document = read_node(&mut raw, id.clone(), meta["root"] == id)?;
        documents.insert(id.clone(), Arc::new(document));
        extras.insert(id, raw);
    }
    let mut edges = array(&mut fields, "edges")?;
    let (mut archive, log) = read_versions(&mut documents, &mut extras, &meta["root"])?;
    let mut seen = HashSet::new();
    for edge in &edges {
        ensure!(seen.insert(string(edge, "id")?), "Duplicate edge");
        let (from, to) = (string(edge, "fromNode")?, string(edge, "toNode")?);
        ensure!(documents.contains_key(from) && documents.contains_key(to), "Missing edge endpoint");
        for key in ["fromSide", "toSide"] {
            ensure!(edge.get(key).is_none() || matches!(string(edge, key)?, "left" | "right" | "top" | "bottom"), "Invalid edge side");
        }
        for key in ["fromEnd", "toEnd"] {
            ensure!(edge.get(key).is_none() || matches!(string(edge, key)?, "arrow" | "none"), "Invalid edge end");
        }
        for key in ["label", "color"] {
            ensure!(edge.get(key).is_none_or(Value::is_string), "Invalid edge {key}");
        }
        if documents[to].parent_id.is_some() || is_reference(edge) {
            continue;
        }
        let mut ancestor = Some(from);
        while let Some(id) = ancestor.filter(|id| *id != to) {
            ancestor = documents[id].parent_id.as_deref();
        }
        if ancestor.is_none() {
            Arc::make_mut(&mut documents[to]).parent_id = Some(from.to_owned());
        }
    }
    // A group lies behind its cards, so it often comes first in the file. It starts the canvas only when no card can.
    let starts = || documents.values().filter(|document| document.parent_id.is_none()).map(|document| document.id.as_str());
    let first = || starts().find(|id| extras[*id]["type"] != "group").or_else(|| starts().next());
    let root_id = meta["root"].as_str().filter(|id| documents.contains_key(*id)).or_else(first).unwrap_or_default().to_owned();
    let title = meta["title"].as_str().map(str::to_owned).unwrap_or_else(|| documents.get(&root_id).map(|document| document.title.as_str()).filter(|title| !title.is_empty()).unwrap_or("Untitled").to_owned());
    let file_id = meta["id"].as_str().map(str::to_owned);
    let id = file_id.clone().unwrap_or_else(ids::whimsical);
    edges.append(&mut array(&mut archive, "edges")?);
    let entries = |name: &str| archive.get(name).and_then(Value::as_object).into_iter().flatten();
    // An answer that was running gives way to the version before it, so without one there is nothing to go back to.
    let can_go_back = |id: &str| documents.get(id).is_some_and(|document: &Arc<Document>| !document.history.others.is_empty());
    let asking = entries("asking").filter_map(|(id, asking)| Some((id.clone(), versions::read_asking(asking)?))).filter(|(id, asking)| asking.state != versions::State::Running || can_go_back(id)).collect();
    let words = |name: &str| archive.get(name).map(versions::read_words).unwrap_or_default();
    let (drafts, unsent) = (words("drafts"), words("unsent"));
    let unsettled = entries("unsettled").map(|(id, unsettled)| (id.clone(), versions::read_unsettled(unsettled))).collect();
    let proposals = archive.get("proposals").map(proposals::read).unwrap_or_default();
    let json_canvas = Arc::new(JsonCanvas { fields, nodes: extras, edges });
    Ok(Canvas { id, title, root_id, file_id, copy_stamp: None, created_at: meta["created_at"].take(), updated_at: meta["updated_at"].take(), view_state: view_state(&meta["view_state"]), documents, json_canvas, asking, drafts, unsent, unsettled, runs: HashMap::new(), live: Default::default(), log, proposals })
}

/// Takes the versions out of the documents that keep them. Returns the rest of what the starting document keeps about versions, and what agents changed.
fn read_versions(documents: &mut IndexMap<String, Arc<Document>>, extras: &mut HashMap<String, Value>, root: &Value) -> Result<(Map<String, Value>, Log)> {
    let archive = documents.values_mut().find_map(|document| Arc::make_mut(document).extensions.shift_remove(ARCHIVE));
    let mut archive = if let Some(Value::Object(archive)) = archive { archive } else { Map::new() };
    let mut read: Vec<Arc<Document>> = vec![];
    // A document comes after the ones in its own versions.
    for mut raw in array(&mut archive, "nodes")? {
        let id = string(&raw, "id")?.to_owned();
        let mut document = read_node(&mut raw, id.clone(), *root == id)?;
        document.parent_id = raw["parent"].as_str().map(str::to_owned);
        take_history(&mut document, &read)?;
        read.push(Arc::new(document));
        raw.as_object_mut().expect("a node was read from it").shift_remove("parent");
        extras.entry(id).or_insert(raw);
    }
    for document in documents.values_mut() {
        take_history(Arc::make_mut(document), &read)?;
    }
    let log = Log::read(&archive.shift_remove("changes").unwrap_or_default(), &read);
    Ok((archive, log))
}

fn take_history(document: &mut Document, archive: &[Arc<Document>]) -> Result<()> {
    if let Some(versions) = document.extensions.shift_remove(VERSIONS) {
        document.history = versions::read_history(&versions, archive)?;
    }
    Ok(())
}

/// The connections of cards that are in a version and not on the canvas.
pub(super) fn hidden_edges(canvas: &Canvas) -> Vec<&Value> {
    let hidden: HashSet<&str> = versions::hidden_in(canvas.documents.values()).into_iter().map(|document| document.id.as_str()).collect();
    let ends = |edge: &'_ Value| [&edge["fromNode"], &edge["toNode"]].map(|end| end.as_str().unwrap_or_default().to_owned());
    let is_hidden = |edge: &&Value| {
        let ends = ends(edge);
        ends.iter().all(|end| canvas.documents.contains_key(end) || hidden.contains(end.as_str())) && !ends.iter().all(|end| canvas.documents.contains_key(end))
    };
    canvas.json_canvas.edges.iter().filter(is_hidden).collect()
}

/// Names a card from another app, which has no title of its own.
fn first_line(markdown: &str) -> String {
    let line = markdown.lines().map(|line| line.trim_start_matches('#').trim()).find(|line| !line.is_empty());
    super::shorten(line.unwrap_or_default(), 80)
}

fn read_node(raw: &mut Value, id: String, root: bool) -> Result<Document> {
    let pixel = |key: &str| raw[key].as_i64().map(|n| n as f64).with_context(|| format!("Canvas {key} must be an integer"));
    let position = (pixel("x")?, pixel("y")?);
    let size = (pixel("width")?, pixel("height")?);
    ensure!(size.0 > 0. && size.1 > 0., "Invalid node dimensions");
    ensure!(raw.get("color").is_none_or(Value::is_string), "Invalid node color");
    let markdown = match string(raw, "type")? {
        "text" => string(raw, "text")?.to_owned(),
        "link" => string(raw, "url")?.to_owned(),
        "file" => {
            ensure!(raw.get("subpath").is_none() || string(raw, "subpath")?.starts_with('#'), "Invalid file subpath");
            format!("{}{}", string(raw, "file")?, raw["subpath"].as_str().unwrap_or_default())
        }
        "group" => {
            ensure!(raw.get("background").is_none_or(Value::is_string), "Invalid background");
            ensure!(raw.get("backgroundStyle").is_none() || matches!(string(raw, "backgroundStyle")?, "cover" | "ratio" | "repeat"), "Invalid background style");
            raw.get("label").map(|_| string(raw, "label")).transpose()?.unwrap_or_default().to_owned()
        }
        _ => bail!("Unknown canvas node type"),
    };
    let fields = raw.as_object_mut().unwrap();
    for name in ["id", "x", "y", "width", "height", "text"] {
        fields.shift_remove(name);
    }
    let mut meta = fields.shift_remove("commonplace").unwrap_or_default();
    ensure!(meta.is_null() || meta.is_object(), "Invalid Commonplace metadata");
    let optional = |name: &str| meta[name].as_str().map(str::to_owned);
    let base_url_source = optional("base_url_source");
    check_origin(&meta["origin"], &id)?;
    let font_scale = meta["font_scale"].as_f64().unwrap_or(1.);
    ensure!(font_scale > 0., "Invalid font scale");
    let is_pending = match meta.get("status").and_then(Value::as_str) {
        Some("pending") => true,
        Some("answered") | None => false,
        _ => bail!("Persisted node {id} status is invalid"),
    };
    let mut document = Document {
        parent_id: None,
        title: optional("title").unwrap_or_else(|| first_line(&markdown)),
        markdown,
        base_url: optional("base_url"),
        base_url_source,
        origin: Value::Null,
        position,
        size: (meta["autoSize"] != true || size != default_size(root)).then_some(size),
        font_scale,
        collapsed: meta["collapsed"] == true,
        is_pending,
        read: meta["read"] != false,
        created_at: optional("created_at"),
        extensions: Map::new(),
        loads: Default::default(),
        history: Default::default(),
        id,
    };
    normalize_base(&mut document);
    if let Value::Object(extensions) = meta["extensions"].take() {
        document.extensions = extensions;
    }
    document.origin = meta["origin"].take();
    // A place in a PDF comes from another app, so it is cleaned before anything uses it.
    if let Some(anchor) = document.origin.get_mut("anchor").and_then(Value::as_object_mut)
        && let Some(pdf) = anchor.get("pdf").filter(|pdf| pdf.is_object() || pdf.is_array())
    {
        match anchor::normalize_pdf(pdf) {
            Some(clean) => drop(anchor.insert("pdf".into(), clean)),
            None => drop(anchor.shift_remove("pdf")),
        }
    }
    Ok(document)
}

fn check_origin(origin: &Value, id: &str) -> Result<()> {
    if origin.is_null() {
        return Ok(());
    }
    let Some(raw) = origin.as_object() else { bail!("Persisted node {id} origin must be object or null") };
    let is_one_of = |name: &str, known: &[&str]| raw.get(name).is_none_or(|value| value.as_str().is_some_and(|value| known.contains(&value)));
    if !is_one_of("kind", &["note"]) {
        bail!("Persisted node {id} origin.kind is invalid");
    }
    if !is_one_of("author", &["human", "agent"]) {
        bail!("Persisted node {id} origin.author is invalid");
    }
    for name in ["question", "selected_text", "web_root_question"] {
        if raw.get(name).is_some_and(|value| !value.is_string()) {
            bail!("Persisted node {id} origin.{name} must be a string");
        }
    }
    for name in ["lens", "instruction"] {
        if raw.get(name).is_some_and(|value| !value.is_string() && !value.is_null()) {
            bail!("Persisted node {id} origin.{name} must be string or null");
        }
    }
    if !is_one_of("branch_type", &["selection", "followup"]) {
        bail!("Persisted node {id} origin.branch_type is invalid");
    }
    if raw.get("anchor").is_some_and(|value| !value.is_null() && anchor::normalize(value).is_none()) {
        bail!("Persisted node {id} origin.anchor is invalid");
    }
    if let Some(names) = raw.get("attachment_assets") {
        let Some(names) = names.as_array().filter(|names| names.len() <= assets::MOST_ATTACHMENTS) else { bail!("Persisted node {id} origin.attachments are invalid") };
        for name in names {
            assets::check_name(name.as_str().unwrap_or_default(), &format!("Persisted node {id} origin attachment"))?;
        }
    }
    if raw.get("crop_asset").is_some_and(|value| !value.is_string() && !value.is_null()) {
        bail!("Persisted node {id} origin.crop_asset is invalid");
    }
    Ok(())
}

pub fn write(canvas: &Canvas, updated_at: &Value) -> Value {
    let mut file = Value::Object(canvas.json_canvas.fields.clone());
    file["commonplace"] = json!({"id":canvas.id,"title":canvas.title,"root":canvas.root_id,
        "created_at":canvas.created_at,"updated_at":updated_at,"view_state":canvas.view_state});
    let mut edges = Vec::new();
    let mut ids = HashSet::new();
    let mut links = HashSet::new();
    for edge in &canvas.json_canvas.edges {
        let (from, to) = (edge["fromNode"].as_str().unwrap(), edge["toNode"].as_str().unwrap());
        if canvas.documents.contains_key(from) && canvas.documents.contains_key(to) {
            ids.insert(edge["id"].as_str().unwrap().to_owned());
            if !is_reference(edge) {
                links.insert((from, to));
            }
            edges.push(edge.clone());
        }
    }
    let mut documents = Vec::new();
    let mut archive = Archive::default();
    let size_of = |document: &Document| size_of(canvas, document);
    // Other apps show a docked note as a card, so it gets a place to the right of all cards, level with its parent or below the note before it.
    let right = canvas.documents.values().filter(|document| !document.is_docked()).map(|document| document.position.0 + size_of(document).0).reduce(f64::max).unwrap_or_default();
    let mut free = f64::MIN;
    for document in canvas.documents.values() {
        if let Some(from) = document.parent_id.as_deref().filter(|from| canvas.documents.contains_key(*from) && !links.contains(&(*from, document.id.as_str()))) {
            let mut id = format!("edge-{}", document.id);
            while !ids.insert(id.clone()) {
                id.push('_');
            }
            edges.push(json!({"id":id,"fromNode":from,"toNode":document.id}));
        }
        let place = if document.is_docked() {
            let parent = document.parent_id.as_deref().and_then(|parent| canvas.document(parent));
            let y = parent.map_or(0., |parent| parent.position.1).max(free);
            free = y + size_of(document).1 + 30.;
            (right + 70., y)
        } else {
            document.position
        };
        let versions = archive.write(canvas, &document.history);
        documents.push(write_node(canvas, document, place, versions));
    }
    if let Some((archive, root)) = archive.finish(canvas).zip(canvas.documents.get_index_of(&canvas.root_id)) {
        documents[root]["commonplace"]["extensions"][ARCHIVE] = archive;
    }
    file["nodes"] = documents.into();
    file["edges"] = edges.into();
    file
}

fn size_of(canvas: &Canvas, document: &Document) -> (f64, f64) {
    document.size.unwrap_or_else(|| default_size(document.id == canvas.root_id))
}

/// A document as the file has it. `versions` are the other ones of the same question.
pub(super) fn write_node(canvas: &Canvas, document: &Document, (x, y): (f64, f64), versions: Option<Value>) -> Value {
    let mut raw = canvas.json_canvas.nodes.get(&document.id).cloned().unwrap_or_else(|| json!({"type":"text"}));
    if raw["type"] == "text" {
        raw["text"] = document.markdown.clone().into();
    }
    raw["id"] = document.id.clone().into();
    let size = size_of(canvas, document);
    raw["x"] = (x.round() as i64).into();
    raw["y"] = (y.round() as i64).into();
    raw["width"] = (size.0.round().max(1.) as i64).into();
    raw["height"] = (size.1.round().max(1.) as i64).into();
    raw["commonplace"] = metadata(document);
    if let Some(versions) = versions {
        raw["commonplace"]["extensions"][VERSIONS] = versions;
    }
    raw
}

fn metadata(document: &Document) -> Value {
    let (base_url, base_url_source) = base(document);
    json!({
        "title": document.title, "autoSize": document.size.is_none(),
        "base_url": base_url, "base_url_source": base_url_source,
        "origin": document.origin,
        "font_scale": number(document.font_scale),
        "collapsed": document.collapsed,
        "status": if document.is_pending { "pending" } else { "answered" },
        "read": document.read,
        "created_at": document.created_at,
        "extensions": extensions(&document.extensions),
    })
}

/// An address counts only together with where it came from.
fn base(document: &Document) -> (Option<String>, Option<&str>) {
    let source = document.base_url_source.as_deref().filter(|source| ["explicit", "frontmatter", "inherited"].contains(source));
    let address = document.base_url.as_deref().filter(|_| source.is_some()).and_then(anchor::web_address);
    (address.clone(), source.filter(|_| address.is_some()))
}

pub fn normalize_base(document: &mut Document) {
    let (address, source) = base(document);
    (document.base_url_source, document.base_url) = (source.map(str::to_string), address);
}

/// Four names are known, and the empty ones of them are dropped. Every other name stays as it is.
fn extensions(raw: &Map<String, Value>) -> Map<String, Value> {
    const KNOWN: [&str; 4] = ["pdf", "canvas", "note", "learn"];
    let mut out: Map<String, Value> = raw.iter().filter(|(name, _)| !KNOWN.contains(&name.as_str())).map(|(name, value)| (name.clone(), value.clone())).collect();
    let object = |name: &str| raw.get(name).and_then(Value::as_object);
    if let Some(pdf) = object("pdf") {
        out.insert("pdf".into(), pdf.clone().into());
    }
    if let Some(canvas) = object("canvas") {
        let canvas: Map<String, Value> = canvas.iter().filter(|(name, _)| !["docked", "reaction"].contains(&name.as_str())).map(|(name, value)| (name.clone(), value.clone())).collect();
        if !canvas.is_empty() {
            out.insert("canvas".into(), canvas.into());
        }
    }
    let note: Map<String, Value> =
        ["docked", "reaction"].iter().filter(|name| object("note").is_some_and(|note| note.get(**name) == Some(&true.into()))).map(|name| (name.to_string(), true.into())).collect();
    if !note.is_empty() {
        out.insert("note".into(), note.into());
    }
    if let Some(learn) = object("learn").filter(|learn| !learn.is_empty()) {
        out.insert("learn".into(), learn.clone().into());
    }
    out
}

/// Also takes numbers written as text.
fn loose_number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.trim().parse().ok()).filter(|number: &f64| number.is_finite())
}

/// Where the person was. It has limits, because a file from elsewhere can hold anything.
pub fn view_state(raw: &Value) -> Value {
    const MOST_PLACES: usize = 256;
    const MOST_IN_TRAIL: usize = 64;
    let Some(state) = raw.as_object() else { return Value::Null };
    let positive = |value: &Value| loose_number(value).filter(|value| *value > 0.);
    let is_id = |id: &str| (1..=128).contains(&id.encode_utf16().count());
    let scrolls = |name: &str| {
        let places = state.get(name)?.as_object()?.iter().filter_map(|(id, top)| Some((id.clone(), number(positive(top).filter(|_| is_id(id))?))));
        let places: Map<String, Value> = places.take(MOST_PLACES).collect();
        (!places.is_empty()).then_some(Value::from(places))
    };
    let mut out = Map::new();
    out.insert("mode".into(), if state.get("mode") == Some(&"canvas".into()) { "canvas" } else { "reader" }.into());
    out.insert("node_id".into(), state.get("node_id").and_then(Value::as_str).map(|id| id.chars().take(128).collect::<String>()).into());
    if let Some(view) = state.get("view").filter(|view| view.is_object()) {
        let part = |name: &str| loose_number(&view[name]).unwrap_or(0.);
        let scale = if part("scale") == 0. { 1. } else { part("scale") };
        out.insert("view".into(), json!({ "x": number(part("x")), "y": number(part("y")), "scale": number(scale.clamp(0.15, 2.5)) }));
    }
    if let Some(reader) = state.get("reader").filter(|reader| reader.is_object()) {
        let trail: Vec<&str> = reader["trail"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| is_id(id)).take(MOST_IN_TRAIL).collect();
        if !trail.is_empty() {
            out.insert("reader".into(), json!({ "trail": trail, "position": number(positive(&reader["position"]).unwrap_or(0.)), "focused": reader["focused"] == true }));
        }
    }
    for name in ["scrolls", "cards"] {
        if let Some(places) = scrolls(name) {
            out.insert(name.into(), places);
        }
    }
    if let Some(places) = state.get("pdf").and_then(Value::as_object) {
        let places = places.iter().filter_map(|(id, place)| {
            let page = loose_number(place.get("page")?)?.floor();
            let part = |name: &str| loose_number(&place[name]).unwrap_or(0.);
            let zoom = if part("zoom") == 0. { 1. } else { part("zoom") };
            let place = json!({ "page": number(page), "offset": number(part("offset").clamp(0., 1.)), "left": number(part("left").clamp(0., 1.)), "zoom": number(zoom.clamp(0.5, 8.)) });
            (page >= 1. && id.encode_utf16().count() <= 144).then(|| (id.clone(), place))
        });
        let places: Map<String, Value> = places.take(MOST_PLACES).collect();
        if !places.is_empty() {
            out.insert("pdf".into(), places.into());
        }
    }
    out.into()
}
