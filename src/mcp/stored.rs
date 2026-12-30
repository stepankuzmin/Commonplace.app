//! The tools on books that the app does not have open: listing, reading and changing them.

use crate::{
    book::{change, ids, read, tools::{self, Refusal, clean_id}},
    store::Store,
};
use anyhow::Result;
use serde_json::{Value, json};

/// An id among the arguments of a tool. An empty one counts as none.
pub fn id(args: &Value, name: &str) -> Option<String> {
    args[name].as_str().map(clean_id).filter(|id| !id.is_empty())
}

/// The books that match, the latest first. `open` are the ones that the app has open. With `only`, no other book is named.
pub fn list(store: &Store, args: &Value, open: &[String], only: Option<&[String]>) -> Value {
    let query = args["query"].as_str().unwrap_or_default().trim().to_lowercase();
    let books: Vec<_> = store.list().into_iter().filter(|book| only.is_none_or(|only| only.contains(&book.id))).collect();
    let named: Vec<_> = books.iter().filter(|book| book.id == clean_id(&query)).collect();
    let found = if named.is_empty() { books.iter().filter(|book| book.title.to_lowercase().contains(&query)).collect() } else { named };
    let rows = found.into_iter().map(|book| json!({ "book": book.id, "title": book.title, "open": open.contains(&book.id), "cards": book.count, "updated_at": book.updated_at }));
    read::list(rows.collect(), args).unwrap_or_else(|refusal| refusal.write())
}

/// Looks at a book that the app does not have open.
pub fn look(store: &Store, name: &str, args: &Value) -> Value {
    match id(args, "book").and_then(|id| store.load(&id).transpose()) {
        Some(Ok(book)) => tools::look(&book, name, args),
        Some(Err(error)) => Refusal::new("missing_source", format!("{error:#}")).write(),
        None => Refusal::new("missing_source", format!("There is no book {}.", args["book"])).write(),
    }
}

/// Changes a book that the app does not have open, and saves it. `args` has what the agent sent and who the agent is.
pub fn change(store: &Store, args: &Value) -> Result<Value> {
    let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
    let Some(mut book) = id(sent, "book").and_then(|id| store.load(&id).transpose()).transpose()? else {
        return Ok(Refusal::new("missing_source", format!("There is no book {}.", sent["book"])).write());
    };
    let result = match change::change(&mut book, sent, by, &ids::now()) {
        Ok(result) => result,
        Err(refusal) => return Ok(refusal.write()),
    };
    // The save before may have failed after the change was in the working copy.
    if result["duplicate"] == true { store.finish_save(&book)? } else { store.save(&book, &ids::now().into())? }
    Ok(result)
}
