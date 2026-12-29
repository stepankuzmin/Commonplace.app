//! The tools that need no open book: listing, reading and publishing.

use super::context::{self, SentNotes};
use crate::{
    canvas::{
        camera::Rect,
        card::{CHILD_SIZE, ROOT_SIZE},
        place::place_child,
    },
    book::{Book, New, Node, ids},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Agents copy ids from prose, so quotes and spaces around and in them do not count.
pub fn clean_id(raw: &str) -> String {
    raw.trim_matches(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '`')).chars().filter(|c| !c.is_whitespace()).collect()
}

/// An id among the arguments of a tool. An empty one counts as none.
pub fn id(args: &Value, name: &str) -> Option<String> {
    args[name].as_str().map(clean_id).filter(|id| !id.is_empty())
}

pub fn required_id(args: &Value, name: &str) -> Result<String> {
    id(args, name).with_context(|| format!("{name} is required"))
}

/// How many books to list. Whatever is no number counts as JavaScript would count it.
fn limit(value: Option<&Value>) -> usize {
    let number = match value {
        Some(Value::Null | Value::Bool(false)) => 0.,
        Some(Value::Bool(true)) => 1.,
        Some(Value::String(text)) if text.trim().is_empty() => 0.,
        Some(Value::String(text)) => text.trim().parse().unwrap_or(10.),
        Some(value) => value.as_f64().unwrap_or(10.),
        None => 10.,
    };
    if number.is_finite() { number.floor().clamp(1., 50.) as usize } else { 10 }
}

pub fn list(store: &Store, args: &Value) -> Value {
    let query = args["query"].as_str().unwrap_or_default().trim().to_lowercase();
    let matching: Vec<_> = store.list().into_iter().filter(|book| book.title.to_lowercase().contains(&query)).collect();
    let shown = matching.iter().take(limit(args.get("limit")));
    let books: Vec<Value> = shown.map(|book| json!({ "book_id": book.id, "title": book.title, "updated_at": book.updated_at, "node_count": book.count })).collect();
    json!({ "books": books, "total": matching.len() })
}

pub fn load(store: &Store, id: &str) -> Result<Book> {
    store.load(id)?.with_context(|| format!("Book {id} not found."))
}

fn require<'a>(book: &'a Book, id: &str) -> Result<&'a Node> {
    book.node(id).with_context(|| format!("Node {id} not found."))
}

/// Reads a book. `sent` has the notes the agent already got.
pub fn read(book: &Book, args: &Value, sent: &SentNotes) -> Result<Value> {
    let mut result = json!({ "book_id": book.id, "title": book.title, "map": context::map(book, sent) });
    if let Some(id) = args["thread_of"].as_str().map(clean_id) {
        require(book, &id)?;
        result["thread"] = context::thread(book, &id).into();
    }
    if let Some(wanted) = args["node_ids"].as_array() {
        let nodes: Result<Vec<Value>> = wanted.iter().map(|id| Ok(context::node(book, require(book, &clean_id(id.as_str().unwrap_or_default()))?))).collect();
        result["nodes"] = nodes?.into();
    }
    if args["notes"] == true {
        result["notes"] = context::notes(book, None).into_iter().map(context::note).collect();
    }
    Ok(result)
}

/// The id of a published card. The same operation always gives the same id, so that a retry adds nothing.
fn published_id(book_id: &str, operation: &str) -> String {
    let digest = Sha256::digest(format!("{book_id}\0{operation}"));
    format!("agent-note-{}", digest[..4].iter().map(|byte| format!("{byte:02x}")).collect::<String>())
}

/// Checks what the schema of the tool cannot say.
pub fn check_publish(args: &Value) -> Result<()> {
    required_id(args, "book_id")?;
    required_id(args, "operation_id")?;
    ensure!(args["content"].as_str().is_some_and(|text| !text.trim().is_empty()), "content is required");
    Ok(())
}

/// Adds a document to a book. Returns its id and whether it was there before.
pub fn publish(book: &mut Book, args: &Value) -> Result<(String, bool)> {
    let id_of_card = published_id(&book.id, &required_id(args, "operation_id")?);
    // The card may be in a version that is not on the canvas now.
    if book.knows(&id_of_card) {
        return Ok((id_of_card, true));
    }
    let parent = args["parent_node_id"].as_str().map(clean_id);
    let is_note = args["kind"] == "note";
    let position = match &parent {
        Some(parent) => below(book, parent)?,
        None => beside_everything(book),
    };
    let new = New {
        id: id_of_card.clone(),
        title: args["title"].as_str().map(str::to_string),
        markdown: args["content"].as_str().unwrap_or_default().trim().to_string(),
        is_note,
        is_by_agent: true,
        position,
        size: Some(if is_note && parent.is_none() { NOTE_SIZE } else { (CHILD_SIZE.0.into(), CHILD_SIZE.1.into()) }),
        parent_id: parent,
        ..Default::default()
    };
    book.create(new, &ids::now())?;
    Ok((id_of_card, false))
}

/// What the tool answers after it changed the file.
pub fn published(book: &str, node: &str, is_duplicate: bool) -> Value {
    json!({ "status": "stored", "book_id": book, "node_id": node, "duplicate": is_duplicate })
}

/// A note that is on no card is smaller than an answer.
const NOTE_SIZE: (f64, f64) = (300., 180.);

fn frame(book: &Book, node: &Node) -> Rect {
    let (w, h) = match node.size {
        Some((w, h)) => (w as f32, h as f32),
        None if node.id == book.root_id => ROOT_SIZE,
        None if node.is_note() && node.parent_id.is_none() => (NOTE_SIZE.0 as f32, NOTE_SIZE.1 as f32),
        None => CHILD_SIZE,
    };
    Rect { x: node.position.0 as f32, y: node.position.1 as f32, w, h }
}

/// A card with everything below it, as far as it takes up space.
fn branch(book: &Book, node: &Node) -> Rect {
    let below = book.children(&node.id).filter(|child| !child.is_docked() && !node.collapsed);
    below.fold(frame(book, node), |all, child| all.union(&branch(book, child)))
}

fn below(book: &Book, parent: &str) -> Result<(f64, f64)> {
    let Some(node) = book.node(parent) else { bail!("Parent node {parent} not found.") };
    let (same, others): (Vec<&Node>, Vec<&Node>) = book.children(parent).filter(|child| !child.is_docked()).partition(|child| child.is_followup());
    let frames = |cards: Vec<&Node>| cards.into_iter().map(|card| branch(book, card)).collect::<Vec<_>>();
    let everything = book.nodes.values().filter(|other| other.id != node.id && !other.is_docked()).map(|other| frame(book, other));
    let others: Vec<Rect> = frames(others).into_iter().chain(everything).collect();
    let (x, y) = place_child(frame(book, node), true, &frames(same), &others, CHILD_SIZE);
    Ok((x.into(), y.into()))
}

fn beside_everything(book: &Book) -> (f64, f64) {
    let frames: Vec<Rect> = book.nodes.values().filter(|node| !node.is_docked()).map(|node| frame(book, node)).collect();
    let right = frames.iter().map(Rect::right).fold(0., f32::max);
    let top = frames.iter().map(|frame| frame.y).reduce(f32::min).unwrap_or_default();
    ((right + 70.).into(), top.into())
}
