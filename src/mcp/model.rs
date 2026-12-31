//! The tools of the model that answers in the app itself. It reaches only the canvas that it answers in.

use super::stored;
use crate::{
    book::tools::{self, Refusal},
    store::Store,
};
use serde_json::{Value, json};

/// The tools that work on a canvas. The model gets each question from the app, so it needs no session and no list of other canvases.
pub fn tools() -> Vec<Value> {
    tools::tools().iter().filter(|tool| tool["name"] != "library").cloned().collect()
}

/// Runs a tool on another thread than the main one. `own` is the canvas of the answer, and `ask` hands a call to the window that has it.
pub fn run(store: &Store, name: &str, args: &Value, by: &str, own: &str, ask: impl Fn(&str, &Value) -> Value) -> Value {
    match tools::check(name, args) {
        Some(Ok(())) if tools().iter().any(|tool| tool["name"] == name) => {}
        Some(Err(refusal)) => return refusal.write(),
        _ => return Refusal::new("invalid_action", format!("There is no tool {name}.")).write(),
    }
    if stored::id(args, "canvas").is_none_or(|id| id != own) {
        return Refusal::new("forbidden", "You can use only the canvas of the question.").write();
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
    fn a_model_reaches_only_the_canvas_of_its_answer() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let canvases: Vec<Canvas> = ["Open", "Closed", "Secret"].map(|title| Canvas::new(title, &format!("The {title} text."), None)).into_iter().collect();
        canvases.iter().for_each(|canvas| store.save(canvas, &canvas.updated_at).unwrap());
        let window = Mutex::new((Host::new(store.clone()), [canvases[0].clone()]));
        let ask = |name: &str, args: &Value| {
            let (host, shown) = &mut *window.lock().unwrap();
            host.for_model(name, args, shown)
        };
        let run_in = |own: &Canvas, name: &str, args: Value| run(&store, name, &args, "The model", &own.id, ask);
        let run = |name: &str, args: Value| run_in(&canvases[0], name, args);
        assert!(!tools().iter().any(|tool| tool["name"] == "library"));
        assert!(run("library", json!({}))["rows"].is_null(), "it does not learn that there are other canvases");
        for tool in ["read", "search", "change"] {
            let args = match tool {
                "search" => json!({ "canvas": canvases[2].id, "query": "text" }),
                "change" => json!({ "canvas": canvases[2].id, "revision": "x", "operation_id": "o", "actions": [{ "op": "tidy", "id": "x" }] }),
                _ => json!({ "canvas": canvases[2].id }),
            };
            assert_eq!(run(tool, args)["error"], "forbidden");
        }
        // It can read and change its canvas in the window, and also after the person has closed it.
        for canvas in &canvases[..2] {
            let read = run_in(canvas, "read", json!({ "canvas": canvas.id }));
            let add = json!({ "canvas": canvas.id, "revision": read["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "New" }] });
            assert_eq!(run_in(canvas, "change", add)["status"], "saved", "{}", canvas.title);
        }
        assert!(window.lock().unwrap().1[0].documents.len() == 2 && store.load(&canvases[1].id).unwrap().unwrap().documents.len() == 2);
        assert!(window.lock().unwrap().0.take_changes().iter().any(|change| matches!(change, Change::Cards { .. })));
        assert_eq!(store.load(&canvases[1].id).unwrap().unwrap().state.log.find("o1").unwrap().by, "The model");
        let with_file = json!({ "canvas": canvases[0].id, "revision": "x", "operation_id": "o2", "assets": [{ "name": "a.png", "file_path": "/etc/passwd" }], "actions": [{ "op": "add", "text": "New" }] });
        assert_eq!(run("change", with_file)["error"], "forbidden");
        assert_eq!(run("app", json!({ "canvas": canvases[0].id, "operation_id": "o3", "action": { "op": "reload" } }))["status"], "needs_confirmation");
        assert_eq!(run("library", json!({}))["error"], "invalid_action");
        assert_eq!(run("open_canvas", json!({ "path": "/etc/passwd" }))["error"], "invalid_action");
        assert_eq!(run("read", json!({}))["error"], "invalid_action");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
