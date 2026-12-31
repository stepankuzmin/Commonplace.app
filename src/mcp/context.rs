//! What an agent is told about a canvas: the map of all cards, the texts on the way to a question, and the notes.

use crate::book::{Canvas, Document};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The texts of notes the agent already has, by the ids of the notes.
pub type SentNotes = HashMap<String, String>;

/// The most text that is sent along with a question without being asked for. The rest is named, so that the agent can read it.
const TRAIL: usize = 24_000;

pub fn title(document: &Document) -> &str {
    if document.title.is_empty() { "Untitled" } else { &document.title }
}

pub fn trail_titles(canvas: &Canvas, id: &str) -> Vec<String> {
    canvas.trail(id).into_iter().map(|document| title(document).to_string()).collect()
}

/// Notes on the canvas first, then notes on cards, older ones first.
pub fn notes<'a>(canvas: &'a Canvas, on: Option<&str>) -> Vec<&'a Document> {
    let mut notes: Vec<&Document> = canvas.documents.values().map(|document| &**document).filter(|document| document.is_note() && on.is_none_or(|on| document.parent_id.as_deref() == Some(on))).collect();
    notes.sort_by_key(|document| (document.parent_id.is_some(), &document.created_at));
    notes
}

fn note_text(document: &Document) -> String {
    if document.is_reaction() { document.origin["instruction"].as_str().unwrap_or(&document.markdown).trim().chars().take(4000).collect() } else { document.markdown.clone() }
}

fn is_new(document: &Document, sent: &SentNotes) -> bool {
    sent.get(&document.id) != Some(&note_text(document))
}

pub fn note(document: &Document) -> Value {
    let on_text = document.origin["selected_text"].as_str().filter(|text| !text.is_empty());
    let mut entry = json!({ "note_id": document.id, "on_node_id": document.parent_id, "on_selected_text": on_text, "content": note_text(document) });
    if document.origin["author"] == "agent" {
        entry["author"] = "agent".into();
    }
    entry["created_at"] = document.created_at.clone().into();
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

/// The notes in entries that `with_notes` made.
pub fn notes_of(entries: &[Value]) -> impl Iterator<Item = &Value> {
    entries.iter().flat_map(|entry| entry["notes"].as_array().into_iter().flatten())
}

/// One document with its notes.
pub fn with_notes(canvas: &Canvas, document: &Document) -> Value {
    let notes: Vec<Value> = notes(canvas, Some(&document.id)).into_iter().map(note).collect();
    json!({ "id": document.id, "title": title(document), "markdown": document.markdown, "notes": notes })
}

/// The documents on the way to a question that the agent does not have. What does not fit is only named.
pub fn unsent_trail(canvas: &Canvas, id: &str, sent: &HashSet<String>) -> Vec<Value> {
    let unsent: Vec<&Document> = canvas.trail(id).into_iter().filter(|document| !document.is_note() && !document.is_pending && !sent.contains(&document.id)).collect();
    let mut left = TRAIL;
    let mut entries: Vec<Value> = unsent
        .into_iter()
        .rev()
        .map(|document| {
            let entry = with_notes(canvas, document);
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
pub fn notes_for(canvas: &Canvas, parent: &str, sent: &SentNotes) -> Vec<Value> {
    let trail: Vec<&Document> = canvas.trail(parent).into_iter().filter(|document| document.is_note()).collect();
    let others = notes(canvas, None).into_iter().filter(|document| is_new(document, sent) && !trail.iter().any(|known| known.id == document.id));
    let replied = trail.iter().map(|document| {
        let mut entry = note(document);
        entry["on_trail"] = true.into();
        entry
    });
    replied.chain(others.map(note)).collect()
}

/// Every note the agent does not have as it is now.
pub fn new_notes(canvas: &Canvas, sent: &SentNotes) -> Vec<Value> {
    notes(canvas, None).into_iter().filter(|document| is_new(document, sent)).map(note).collect()
}
