//! What an agent is told about a book: the map of all cards, the texts on the way to a question, and the notes.
//! The names and the order of the fields are the original's, from its src/core/book/context.js.

use crate::book::{Book, Node};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The texts of notes the agent already has, by the ids of the notes.
pub type SentNotes = HashMap<String, String>;

/// The most text that is sent along with a question without being asked for. The rest is named, so that the agent can read it.
const THREAD: usize = 24_000;

pub fn title(node: &Node) -> &str {
    if node.title.is_empty() { "Untitled" } else { &node.title }
}

pub fn lineage_titles(book: &Book, id: &str) -> Vec<String> {
    book.lineage(id).into_iter().map(|node| title(node).to_string()).collect()
}

/// Every card, a branch at a time and older ones first, and the start of every note.
pub fn map(book: &Book, sent: &SentNotes) -> Value {
    let mut nodes = vec![];
    let mut seen = HashSet::new();
    let mut by_age: Vec<&Node> = book.nodes.values().map(|node| &**node).collect();
    by_age.sort_by_key(|node| (&node.created_at, &node.id));
    let mut children: HashMap<&str, Vec<&Node>> = HashMap::new();
    for node in &by_age {
        if let Some(parent) = &node.parent_id {
            children.entry(parent).or_default().push(node);
        }
    }
    let starts = book.node(&book.root_id).into_iter().chain(by_age.iter().copied().filter(|node| node.parent_id.is_none())).chain(by_age.iter().copied());
    for start in starts {
        let mut next = vec![start];
        while let Some(node) = next.pop() {
            if !seen.insert(&node.id) {
                continue;
            }
            if !node.is_note() {
                nodes.push(json!({ "id": node.id, "parent": node.parent_id, "title": title(node), "status": if node.is_pending { "pending" } else { "answered" } }));
            }
            next.extend(children.get(node.id.as_str()).into_iter().flatten().rev());
        }
    }
    let notes: Vec<Value> = notes(book, None)
        .into_iter()
        .map(|node| {
            let text = note_text(node);
            let preview = text.split_whitespace().collect::<Vec<_>>().join(" ").encode_utf16().take(60).collect::<Vec<_>>();
            json!({ "id": node.id, "on": node.parent_id, "preview": String::from_utf16_lossy(&preview), "new": is_new(node, sent) })
        })
        .collect();
    json!({ "nodes": nodes, "notes": notes })
}

/// Notes on the canvas first, then notes on cards, older ones first.
pub fn notes<'a>(book: &'a Book, on: Option<&str>) -> Vec<&'a Node> {
    let mut notes: Vec<&Node> = book.nodes.values().map(|node| &**node).filter(|node| node.is_note() && on.is_none_or(|on| node.parent_id.as_deref() == Some(on))).collect();
    notes.sort_by_key(|node| (node.parent_id.is_some(), &node.created_at));
    notes
}

fn note_text(node: &Node) -> String {
    if node.is_reaction() { node.origin["instruction"].as_str().unwrap_or_default().trim().chars().take(4000).collect() } else { node.markdown.clone() }
}

fn is_new(node: &Node, sent: &SentNotes) -> bool {
    sent.get(&node.id) != Some(&note_text(node))
}

pub fn note(node: &Node) -> Value {
    let on_text = node.origin["selected_text"].as_str().filter(|text| !text.is_empty());
    let mut entry = json!({ "note_id": node.id, "on_node_id": node.parent_id, "on_selected_text": on_text, "content": note_text(node) });
    if node.origin["author"] == "agent" {
        entry["author"] = "agent".into();
    }
    entry["created_at"] = node.created_at.clone().into();
    entry
}

/// Remembers that the agent has these notes.
pub fn note_sent<'a>(sent: &mut SentNotes, notes: impl IntoIterator<Item = &'a Value>) {
    for note in notes {
        if let (Some(id), Some(content)) = (note["note_id"].as_str(), note["content"].as_str()) {
            sent.insert(id.to_string(), content.to_string());
        }
    }
}

/// The notes in entries that `node` made.
pub fn notes_of(entries: &[Value]) -> impl Iterator<Item = &Value> {
    entries.iter().flat_map(|entry| entry["notes"].as_array().into_iter().flatten())
}

/// One document with its notes.
pub fn node(book: &Book, node: &Node) -> Value {
    let notes: Vec<Value> = notes(book, Some(&node.id)).into_iter().map(note).collect();
    json!({ "id": node.id, "title": title(node), "markdown": node.markdown, "notes": notes })
}

/// The documents from the start of the tree to this one.
pub fn thread(book: &Book, id: &str) -> Vec<Value> {
    book.lineage(id).into_iter().filter(|node| !node.is_pending).map(|document| node(book, document)).collect()
}

/// The documents on the way to a question that the agent does not have. What does not fit is only named.
pub fn unsent_thread(book: &Book, id: &str, sent: &HashSet<String>) -> Vec<Value> {
    let unsent: Vec<&Node> = book.lineage(id).into_iter().filter(|node| !node.is_note() && !node.is_pending && !sent.contains(&node.id)).collect();
    let mut left = THREAD;
    let mut entries: Vec<Value> = unsent
        .into_iter()
        .rev()
        .map(|document| {
            let entry = node(book, document);
            let size = entry.to_string().encode_utf16().count();
            if size > left {
                return json!({ "id": document.id, "title": title(document), "chars": document.markdown.encode_utf16().count(), "omitted": true });
            }
            left -= size;
            entry
        })
        .collect();
    entries.reverse();
    entries
}

/// The notes to send with a question: those it replies to, and every other note the agent does not have as it is now.
pub fn notes_for(book: &Book, parent: &str, sent: &SentNotes) -> Vec<Value> {
    let lineage: Vec<&Node> = book.lineage(parent).into_iter().filter(|node| node.is_note()).collect();
    let others = notes(book, None).into_iter().filter(|node| is_new(node, sent) && !lineage.iter().any(|known| known.id == node.id));
    let replied = lineage.iter().map(|node| {
        let mut entry = note(node);
        entry["on_lineage"] = true.into();
        entry
    });
    replied.chain(others.map(note)).collect()
}

/// Every note the agent does not have as it is now.
pub fn new_notes(book: &Book, sent: &SentNotes) -> Vec<Value> {
    notes(book, None).into_iter().filter(|node| is_new(node, sent)).map(note).collect()
}
