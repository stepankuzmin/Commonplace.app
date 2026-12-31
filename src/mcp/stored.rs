//! The tools on canvases that the app does not have open: listing, reading and changing them.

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

/// The canvases that match, the latest first. `open` are the ones that the app has open. With `only`, no other canvas is named.
pub fn list(store: &Store, args: &Value, open: &[String], only: Option<&[String]>) -> Value {
    let query = args["query"].as_str().unwrap_or_default().trim().to_lowercase();
    let canvases: Vec<_> = store.list().into_iter().filter(|canvas| only.is_none_or(|only| only.contains(&canvas.id))).collect();
    let named: Vec<_> = canvases.iter().filter(|canvas| canvas.id == clean_id(&query)).collect();
    let found = if named.is_empty() { canvases.iter().filter(|canvas| canvas.title.to_lowercase().contains(&query)).collect() } else { named };
    let rows = found.into_iter().map(|canvas| json!({ "canvas": canvas.id, "title": canvas.title, "open": open.contains(&canvas.id), "cards": canvas.count, "updated_at": canvas.updated_at }));
    read::list(rows.collect(), args).unwrap_or_else(|refusal| refusal.write())
}

/// Looks at a canvas that the app does not have open.
pub fn look(store: &Store, name: &str, args: &Value) -> Value {
    match id(args, "canvas").and_then(|id| store.load(&id).transpose()) {
        Some(Ok(canvas)) => tools::look(&canvas, name, args),
        Some(Err(error)) => Refusal::new("missing_source", format!("{error:#}")).write(),
        None => Refusal::new("missing_source", format!("There is no canvas {}.", args["canvas"])).write(),
    }
}

/// Changes a canvas that the app does not have open, and saves it. `args` has what the agent sent and who the agent is.
pub fn change(store: &Store, args: &Value) -> Result<Value> {
    let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
    let Some(mut canvas) = id(sent, "canvas").and_then(|id| store.load(&id).transpose()).transpose()? else {
        return Ok(Refusal::new("missing_source", format!("There is no canvas {}.", sent["canvas"])).write());
    };
    let result = match change::change(&mut canvas, sent, by, &ids::now()) {
        Ok(result) => result,
        Err(refusal) => return Ok(refusal.write()),
    };
    // The save before may have failed after the change was in the working copy.
    if result["duplicate"] == true { store.finish_save(&canvas)? } else { store.save(&canvas, &ids::now().into())? }
    Ok(result)
}
