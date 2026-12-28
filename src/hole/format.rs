//! The saved form of a Rabbithole: `schema_version` 2 of the original.

use super::{
    Hole, Node,
    anchor::{self, number},
    assets, point,
};
use anyhow::{Result, bail};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::Arc};

pub const VERSION: i64 = 2;
pub const NEWER: &str = "This Rabbithole was saved by a newer version of Commonplace — update to open it.";

/// Reads a saved Rabbithole. It refuses anything that does not follow the format, rather than losing a part of it.
pub fn read(mut hole: Value) -> Result<Hole> {
    if !hole.is_object() {
        bail!("Persisted Rabbithole must be an object");
    }
    if hole["schema_version"].as_f64().is_some_and(|version| version > VERSION as f64) {
        bail!(NEWER);
    }
    if hole["schema_version"].as_f64() != Some(VERSION as f64) {
        bail!("Persisted Rabbithole must have schema_version {VERSION}");
    }
    let text = |name: &str| hole[name].as_str().map(str::to_string);
    let Some(id) = text("hole_id").filter(|id| !id.is_empty()) else { bail!("Persisted Rabbithole hole_id must be a non-empty string") };
    let Some(title) = text("title") else { bail!("Persisted Rabbithole title must be a string") };
    let Some(root_id) = text("root_id").filter(|id| !id.is_empty()) else { bail!("Persisted Rabbithole root_id must be a non-empty string") };
    let Value::Array(raw) = hole["nodes"].take() else { bail!("Persisted Rabbithole nodes must be an array") };
    let mut nodes = IndexMap::with_capacity(raw.len());
    for node in raw {
        let node = read_node(node)?;
        nodes.insert(node.id.clone(), Arc::new(node));
    }
    Ok(Hole { id, title, root_id, created_at: hole["created_at"].take(), updated_at: hole["updated_at"].take(), view_state: view_state(&hole["view_state"]), nodes, runs: HashMap::new() })
}

fn read_node(mut raw: Value) -> Result<Node> {
    if !raw.is_object() {
        bail!("Persisted node must be an object");
    }
    let Some(id) = raw["id"].as_str().filter(|id| !id.is_empty()).map(str::to_string) else { bail!("Persisted node id must be a non-empty string") };
    let text = |name: &str| match raw.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => bail!("Persisted node {id} {name} must be a string"),
    };
    let optional = |name: &str| match raw.get(name) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(Value::Null) => Ok(None),
        _ => bail!("Persisted node {id} {name} must be string or null"),
    };
    let flag = |name: &str| raw[name].as_bool().ok_or_else(|| anyhow::anyhow!("Persisted node {id} {name} must be a boolean"));
    let pair = |value: &Value, names: (&str, &str)| Some((value[names.0].as_f64()?, value[names.1].as_f64()?));
    let base_url_source = raw["base_url_source"].as_str().map(str::to_string);
    if !raw["base_url_source"].is_null() && !base_url_source.as_deref().is_some_and(|source| ["explicit", "frontmatter", "inherited"].contains(&source)) {
        bail!("Persisted node {id} base_url_source is invalid");
    }
    check_origin(&raw["origin"], &id)?;
    let Some(position) = pair(&raw["position"], ("x", "y")) else { bail!("Persisted node {id} position must contain finite x and y numbers") };
    let size = pair(&raw["size"], ("w", "h")).filter(|(w, h)| *w > 0. && *h > 0.);
    if size.is_none() && !raw["size"].is_null() {
        bail!("Persisted node {id} size must contain positive finite w and h numbers or be null");
    }
    let Some(font_scale) = raw["font_scale"].as_f64().filter(|scale| *scale > 0.) else { bail!("Persisted node {id} font_scale must be a positive number") };
    let is_pending = match raw["status"].as_str() {
        Some("pending") => true,
        Some("answered") => false,
        _ => bail!("Persisted node {id} status is invalid"),
    };
    let mut node = Node {
        parent_id: optional("parent_id")?,
        title: text("title")?,
        markdown: text("markdown")?,
        base_url: optional("base_url")?,
        base_url_source,
        origin: Value::Null,
        position,
        size,
        font_scale,
        collapsed: flag("collapsed")?,
        is_pending,
        read: flag("read")?,
        created_at: optional("created_at")?,
        extensions: Map::new(),
        loads: Default::default(),
        id,
    };
    let Value::Object(extensions) = raw["extensions"].take() else { bail!("Persisted node {} extensions must be a JSON object", node.id) };
    node.extensions = extensions;
    node.origin = raw["origin"].take();
    // A place in a PDF comes from another app, so it is cleaned before anything uses it.
    if let Some(anchor) = node.origin.get_mut("anchor").and_then(Value::as_object_mut)
        && let Some(pdf) = anchor.get("pdf").filter(|pdf| pdf.is_object() || pdf.is_array())
    {
        match anchor::normalize_pdf(pdf) {
            Some(clean) => drop(anchor.insert("pdf".into(), clean)),
            None => drop(anchor.shift_remove("pdf")),
        }
    }
    Ok(node)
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

/// The form that is saved, with the same fields in the same order as the original.
pub fn write(hole: &Hole, updated_at: &Value) -> Value {
    json!({
        "schema_version": VERSION,
        "hole_id": hole.id,
        "title": hole.title,
        "root_id": hole.root_id,
        "created_at": hole.created_at,
        "updated_at": updated_at,
        "view_state": hole.view_state,
        "nodes": hole.nodes.values().map(|node| write_node(node)).collect::<Vec<_>>(),
    })
}

pub fn write_node(node: &Node) -> Value {
    let (base_url, base_url_source) = base(node);
    json!({
        "id": node.id,
        "parent_id": node.parent_id,
        "title": node.title,
        "markdown": node.markdown,
        "base_url": base_url,
        "base_url_source": base_url_source,
        "origin": node.origin,
        "position": point(node.position, ("x", "y")),
        "size": node.size.map(|size| point(size, ("w", "h"))),
        "font_scale": number(node.font_scale),
        "collapsed": node.collapsed,
        "status": if node.is_pending { "pending" } else { "answered" },
        "read": node.read,
        "created_at": node.created_at,
        "extensions": extensions(&node.extensions),
    })
}

/// An address counts only together with where it came from.
fn base(node: &Node) -> (Option<String>, Option<&str>) {
    let source = node.base_url_source.as_deref().filter(|source| ["explicit", "frontmatter", "inherited"].contains(source));
    let address = node.base_url.as_deref().filter(|_| source.is_some()).and_then(anchor::web_address);
    (address.clone(), source.filter(|_| address.is_some()))
}

pub fn normalize_base(node: &mut Node) {
    let (address, source) = base(node);
    (node.base_url_source, node.base_url) = (source.map(str::to_string), address);
}

/// The original knows four names and drops the empty ones. It keeps every other name as it is.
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
    let note: Map<String, Value> = ["docked", "reaction"].iter().filter(|name| object("note").is_some_and(|note| note.get(**name) == Some(&true.into()))).map(|name| (name.to_string(), true.into())).collect();
    if !note.is_empty() {
        out.insert("note".into(), note.into());
    }
    if let Some(learn) = object("learn").filter(|learn| !learn.is_empty()) {
        out.insert("learn".into(), learn.clone().into());
    }
    out
}

/// The original also takes numbers written as text.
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
