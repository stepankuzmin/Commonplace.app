use crate::{
    hole::{Hole, New, Node, ids},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub(super) fn list(store: &Store, args: &Value) -> Result<Value> {
    let limit = match args.get("limit") {
        Some(Value::Null | Value::Bool(false)) => 1.,
        Some(Value::Bool(true)) => 1.,
        Some(Value::String(s)) if s.trim().is_empty() => 1.,
        Some(Value::String(s)) => s.trim().parse().unwrap_or(10.),
        Some(value) => value.as_f64().unwrap_or(10.),
        None => 10.,
    };
    let limit = if limit.is_finite() { limit.floor().clamp(1., 50.) as usize } else { 10 };
    let query = string(args, "query", 2000)?.unwrap_or("").trim().to_lowercase();
    let matching: Vec<_> = store.list().into_iter().filter(|hole| hole.title.to_lowercase().contains(&query)).collect();
    let holes: Vec<_> = matching
        .iter()
        .take(limit)
        .map(|h| json!({"hole_id":h.id,"title":h.title,"updated_at":h.updated_at,"node_count":h.count}))
        .collect();
    Ok(json!({"holes":holes,"total":matching.len()}))
}

pub(super) fn normalize_id(raw: &str) -> String {
    raw.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '`'))
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect()
}

fn string<'a>(args: &'a Value, name: &str, limit: usize) -> Result<Option<&'a str>> {
    let Some(raw) = args.get(name) else { return Ok(None) };
    let text = raw.as_str().with_context(|| format!("{name} must be a string"))?;
    ensure!(text.encode_utf16().count() <= limit, "{name} must contain at most {limit} characters");
    Ok(Some(text))
}

pub(super) fn id(args: &Value, name: &str, required: bool) -> Result<Option<String>> {
    let id = string(args, name, 200)?.map(normalize_id);
    ensure!(!required || id.as_ref().is_some_and(|id| !id.is_empty()), "{name} is required");
    Ok(id)
}

fn load(store: &Store, args: &Value) -> Result<Hole> {
    let id = id(args, "hole_id", true)?.unwrap();
    store.load(&id)?.with_context(|| format!("Hole {id} not found."))
}

pub(super) fn read(store: &Store, args: &Value) -> Result<Value> {
    let hole = load(store, args)?;
    let mut result = json!({"hole_id":hole.id,"title":hole.title,"map":map(&hole)});
    if let Some(id) = id(args, "thread_of", false)? {
        require(&hole, &id)?;
        result["thread"] = hole
            .lineage(&id)
            .into_iter()
            .filter(|node| !node.is_pending)
            .map(|node| context(&hole, node))
            .collect();
    }
    if let Some(raw) = args.get("node_ids") {
        let ids = raw.as_array().context("node_ids must be an array")?;
        ensure!(ids.len() <= 20, "node_ids may contain at most 20 items");
        let nodes: Result<Vec<_>> = ids
            .iter()
            .map(|id| {
                let id = normalize_id(id.as_str().context("node_ids must contain strings")?);
                Ok(context(&hole, require(&hole, &id)?))
            })
            .collect();
        result["nodes"] = nodes?.into();
    }
    if args["notes"] == true {
        result["notes"] = notes(&hole, None).into_iter().map(note).collect();
    }
    Ok(result)
}

fn require<'a>(hole: &'a Hole, id: &str) -> Result<&'a Node> {
    hole.node(id).with_context(|| format!("Node {id} not found."))
}

pub(super) fn map(hole: &Hole) -> Value {
    let mut seen = HashSet::new();
    let mut nodes = vec![];
    let mut sorted: Vec<_> = hole.nodes.values().collect();
    sorted.sort_by_key(|node| (&node.created_at, &node.id));
    let starts = std::iter::once(hole.root_id.as_str())
        .chain(sorted.iter().filter(|node| node.parent_id.is_none()).map(|node| node.id.as_str()))
        .chain(sorted.iter().map(|node| node.id.as_str()));
    for start in starts {
        let mut pending = vec![start];
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            let Some(node) = hole.node(id) else { continue };
            if !node.is_note() {
                nodes.push(json!({"id": node.id, "parent":node.parent_id,"title":node.title,"status":if node.is_pending {"pending"} else {"answered"}}));
            }
            let mut children: Vec<_> = hole.children(id).collect();
            children.sort_by_key(|child| (&child.created_at, &child.id));
            pending.extend(children.into_iter().rev().map(|child| child.id.as_str()));
        }
    }
    let notes: Vec<_> = notes(hole, None)
        .into_iter()
        .map(|n| {
            let entry = note(n);
            let text = entry["content"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
            let preview: String = char::decode_utf16(text.encode_utf16().take(60))
                .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect();
            json!({"id":n.id,"on":n.parent_id,"preview":preview,"new":true})
        })
        .collect();
    json!({"nodes":nodes,"notes":notes})
}

pub(super) fn context(hole: &Hole, node: &Node) -> Value {
    let notes: Vec<_> = notes(hole, Some(&node.id)).into_iter().map(note).collect();
    json!({"id":node.id,"title":node.title,"markdown":node.markdown,"notes":notes})
}

fn notes<'a>(hole: &'a Hole, parent: Option<&str>) -> Vec<&'a Node> {
    let mut notes: Vec<_> = hole
        .nodes
        .values()
        .map(|node| &**node)
        .filter(|node| node.is_note() && parent.is_none_or(|parent| node.parent_id.as_deref() == Some(parent)))
        .collect();
    notes.sort_by_key(|node| (node.parent_id.is_some(), &node.created_at));
    notes
}

fn note(node: &Node) -> Value {
    let content = if node.is_reaction() {
        node.origin["instruction"].as_str().unwrap_or(&node.markdown)
    } else {
        &node.markdown
    };
    let mut entry = json!({"note_id":node.id,"on_node_id":node.parent_id,
        "on_selected_text":node.origin["selected_text"].as_str().filter(|s| !s.is_empty()), "content":content});
    if node.origin["author"] == "agent" {
        entry["author"] = "agent".into();
    }
    entry["created_at"] = json!(node.created_at);
    entry
}

pub(super) fn publish(store: &Store, args: &Value) -> Result<Value> {
    let mut hole = load(store, args)?;
    let operation = id(args, "operation_id", true)?.unwrap();
    let text = string(args, "content", 10_485_760)?.unwrap_or("").trim();
    ensure!(!text.is_empty(), "content is required");
    let digest = Sha256::digest(format!("{}\0{operation}", hole.id));
    let suffix: String = digest[..4].iter().map(|byte| format!("{byte:02x}")).collect();
    let node_id = format!("agent-note-{suffix}");
    let duplicate = hole.node(&node_id).is_some();
    if !duplicate {
        let parent = id(args, "parent_node_id", false)?;
        let is_note = args["kind"] == "note";
        ensure!(
            args["kind"].is_null() || ["note", "answer"].contains(&args["kind"].as_str().unwrap_or("")),
            "kind must be answer or note"
        );
        let size = if parent.is_none() && is_note { (300., 180.) } else { (420., 460.) };
        let frame = |node: &Node| {
            let (w, h) = node.size.unwrap_or(if node.id == hole.root_id { (480., 580.) } else { (420., 460.) });
            let (x, y) = node.position;
            (x, y, w, h)
        };
        let position = if let Some(parent) = &parent {
            let node = hole.node(parent).with_context(|| format!("Parent node {parent} not found."))?;
            let (x, y, _, h) = frame(node);
            let bottom = hole
                .children(parent)
                .filter(|n| !n.is_docked())
                .map(|n| {
                    let (_, y, _, h) = frame(n);
                    y + h + 30.
                })
                .fold(y + h + 70., f64::max);
            (x, bottom)
        } else {
            let mut nodes = hole.nodes.values().filter(|node| !node.is_docked());
            let (first_x, first_y, first_w, _) = frame(nodes.next().context("The document has no root.")?);
            let (x, y) = nodes.fold(((first_x + first_w).max(0.), first_y), |(right, top), n| {
                let (x, y, w, _) = frame(n);
                (right.max(x + w), top.min(y))
            });
            (x + 70., y)
        };
        let new = New {
            id: node_id.clone(),
            parent_id: parent,
            title: string(args, "title", 2000)?.map(str::to_owned),
            markdown: text.to_owned(),
            is_note,
            is_by_agent: true,
            position,
            size: Some(size),
            ..Default::default()
        };
        let now = ids::now();
        hole.create(new, &now)?;
        store.save(&hole, &now.into())?;
    }
    Ok(json!({"status":"stored","hole_id":hole.id,"node_id":node_id,"duplicate":duplicate}))
}
