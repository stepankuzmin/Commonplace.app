//! The tools of the model that answers in the app itself. It reaches only the canvases that the person gave it.

use super::stored;
use crate::{
    book::tools::{self, Refusal},
    store::Store,
};
use serde_json::{Value, json};

/// The tools that work on canvases. The model gets each question from the app, so it needs no session.
pub fn tools() -> Vec<Value> {
    tools::tools().to_vec()
}

/// Runs a tool on another thread than the main one. `canvases` are the ones that the model may use, and `ask` hands a call to the window
/// that has the canvas.
pub fn run(store: &Store, name: &str, args: &Value, by: &str, canvases: &[String], ask: impl Fn(&str, &Value) -> Value) -> Value {
    match tools::check(name, args) {
        Some(Ok(())) if tools().iter().any(|tool| tool["name"] == name) => {}
        Some(Err(refusal)) => return refusal.write(),
        _ => return Refusal::new("invalid_action", format!("There is no tool {name}.")).write(),
    }
    let open = || serde_json::from_value::<Vec<String>>(ask("open_ids", &Value::Null)).unwrap_or_default();
    if name == "library" {
        let open = open();
        return stored::list(&store.keeping(open.clone()), args, &open, Some(canvases));
    }
    let id = stored::id(args, "canvas").unwrap_or_default();
    if !canvases.contains(&id) {
        return Refusal::new("forbidden", "The person has not given you this canvas. They can do that at the top of the window.").write();
    }
    let writes = matches!(name, "change" | "compact");
    // The files of this Mac are not the model's.
    if args.get("assets").is_some() {
        return Refusal::new("forbidden", "You cannot bring files along.").write();
    }
    let (call, args) = match name {
        "change" | "compact" => ("change", json!({ "sent": tools::as_change(name, args), "by": by })),
        "app" => ("app", json!({ "sent": args, "by": by })),
        name => (name, args.clone()),
    };
    // First the turn, then the question who has the canvas. Otherwise a window could open it in between.
    let turn = store.wait_for_turn();
    let mut result = ask(call, &args);
    if result["is_open"] == false {
        result = if turn.is_err() {
            Refusal::new("busy", "The canvas cannot be written now.").write()
        } else if writes {
            stored::change(store, &args).unwrap_or_else(|error| Refusal::new("busy", format!("{error:#}")).write())
        } else {
            stored::look(store, call, &args)
        };
    }
    if let Some(found) = result.as_object_mut().filter(|_| name == "asset") {
        found.shift_remove("draw");
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{book::{Canvas, ids}, mcp::{Change, Host}};
    use std::sync::Mutex;

    #[test]
    fn a_model_reaches_only_the_canvases_it_was_given() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let canvases: Vec<Canvas> = ["Open", "Closed", "Secret"].map(|title| Canvas::new(title, &format!("The {title} text."), None)).into_iter().collect();
        canvases.iter().for_each(|canvas| store.save(canvas, &canvas.updated_at).unwrap());
        let given: Vec<String> = canvases[..2].iter().map(|canvas| canvas.id.clone()).collect();
        let window = Mutex::new((Host::new(store.clone()), [canvases[0].clone()]));
        let ask = |name: &str, args: &Value| {
            let (host, shown) = &mut *window.lock().unwrap();
            host.for_model(name, args, shown)
        };
        let run = |name: &str, args: Value| run(&store, name, &args, "The model", &given, ask);
        let mut titles: Vec<String> = run("library", json!({}))["rows"].as_array().unwrap().iter().map(|row| row["title"].as_str().unwrap().to_string()).collect();
        titles.sort();
        assert_eq!(titles, ["Closed", "Open"]);
        assert_eq!(run("library", json!({ "query": "Secret" }))["total"], 0);
        for tool in ["read", "search", "change"] {
            let args = match tool {
                "search" => json!({ "canvas": canvases[2].id, "query": "text" }),
                "change" => json!({ "canvas": canvases[2].id, "revision": "x", "operation_id": "o", "actions": [{ "op": "tidy", "id": "x" }] }),
                _ => json!({ "canvas": canvases[2].id }),
            };
            assert_eq!(run(tool, args)["error"], "forbidden");
        }
        // Both the canvas in the window and the closed one can be read and changed.
        for canvas in &canvases[..2] {
            let read = run("read", json!({ "canvas": canvas.id }));
            let add = json!({ "canvas": canvas.id, "revision": read["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "New" }] });
            assert_eq!(run("change", add)["status"], "saved", "{}", canvas.title);
        }
        assert!(window.lock().unwrap().1[0].documents.len() == 2 && store.load(&canvases[1].id).unwrap().unwrap().documents.len() == 2);
        assert!(window.lock().unwrap().0.take_changes().iter().any(|change| matches!(change, Change::Cards { .. })));
        assert_eq!(store.load(&canvases[1].id).unwrap().unwrap().log.find("o1").unwrap().by, "The model");
        let with_file = json!({ "canvas": canvases[0].id, "revision": "x", "operation_id": "o2", "assets": [{ "name": "a.png", "file_path": "/etc/passwd" }], "actions": [{ "op": "add", "text": "New" }] });
        assert_eq!(run("change", with_file)["error"], "forbidden");
        assert_eq!(run("app", json!({ "canvas": canvases[0].id, "operation_id": "o3", "action": { "op": "reload" } }))["status"], "needs_confirmation");
        assert_eq!(run("open_canvas", json!({ "path": "/etc/passwd" }))["error"], "invalid_action");
        assert_eq!(run("read", json!({}))["error"], "invalid_action");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
