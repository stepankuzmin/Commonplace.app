//! The tools that need no open book: listing, reading and publishing.

use crate::{
    book::{Book, CHILD_SIZE, New, ids, layout, read, tools::{self, Refusal, clean_id}},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// An id among the arguments of a tool. An empty one counts as none.
pub fn id(args: &Value, name: &str) -> Option<String> {
    args[name].as_str().map(clean_id).filter(|id| !id.is_empty())
}

pub fn required_id(args: &Value, name: &str) -> Result<String> {
    id(args, name).with_context(|| format!("{name} is required"))
}

/// The books that match, the latest first. `open` are the ones that the app has open.
pub fn list(store: &Store, args: &Value, open: &[String]) -> Value {
    let query = args["query"].as_str().unwrap_or_default().trim().to_lowercase();
    let books = store.list();
    let named: Vec<_> = books.iter().filter(|book| book.id == clean_id(&query)).collect();
    let found = if named.is_empty() { books.iter().filter(|book| book.title.to_lowercase().contains(&query)).collect() } else { named };
    let rows = found.into_iter().map(|book| json!({ "book": book.id, "title": book.title, "open": open.contains(&book.id), "cards": book.count, "updated_at": book.updated_at }));
    read::list(rows.collect(), args).unwrap_or_else(|refusal| refusal.write())
}

pub fn load(store: &Store, id: &str) -> Result<Book> {
    store.load(id)?.with_context(|| format!("Book {id} not found."))
}

/// Looks at a book that the app does not have open.
pub fn look(store: &Store, name: &str, args: &Value) -> Value {
    match id(args, "book").and_then(|id| store.load(&id).transpose()) {
        Some(Ok(book)) => tools::look(&book, name, args),
        Some(Err(error)) => Refusal::new("missing_source", format!("{error:#}")).write(),
        None => Refusal::new("missing_source", format!("There is no book {}.", args["book"])).write(),
    }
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
        Some(parent) => book.place_below(parent).with_context(|| format!("Parent node {parent} not found."))?,
        None => book.place_beside_all(),
    };
    let new = New {
        id: id_of_card.clone(),
        title: args["title"].as_str().map(str::to_string),
        markdown: args["content"].as_str().unwrap_or_default().trim().to_string(),
        is_note,
        is_by_agent: true,
        position,
        size: Some(if is_note && parent.is_none() { layout::NOTE_SIZE } else { (CHILD_SIZE.0.into(), CHILD_SIZE.1.into()) }),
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
