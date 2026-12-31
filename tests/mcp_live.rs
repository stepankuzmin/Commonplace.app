//! An agent and a person on one canvas: the real MCP server on one side, and the app without a window on the other.

#[path = "support/app.rs"]
mod app;

use app::App;
use commonplace::{book::ids, store::Store};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

struct Agent {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
    results: HashMap<u64, Value>,
    next: u64,
}

impl Agent {
    fn start(store: &Store) -> Agent {
        let mut command = Command::new(env!("CARGO_BIN_EXE_commonplace"));
        command.arg("mcp");
        Agent::start_with(store, command)
    }

    fn start_with(store: &Store, mut command: Command) -> Agent {
        let mut child = command
            .env("COMMONPLACE_APP_DIR", store.folder())
            // The transcripts and sign-ins of the person who runs the tests are none of their business.
            .env("HOME", store.folder().join("home"))
            .env("COMMONPLACE_PROGRESS_INTERVAL_MS", "30")
            .env("COMMONPLACE_CODEX_BIN", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stubs/codex-images.mjs"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || output.lines().map_while(Result::ok).try_for_each(|line| sender.send(serde_json::from_str(&line).unwrap())));
        Agent { input: child.stdin.take(), child, lines, results: HashMap::new(), next: 0 }
    }

    fn send(&mut self, message: Value) {
        writeln!(self.input.as_mut().unwrap(), "{message}").unwrap();
    }

    /// Starts a call and returns its number.
    fn begin(&mut self, tool: &str, args: Value) -> u64 {
        self.next += 1;
        let id = self.next;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": tool, "arguments": args } }));
        id
    }

    fn receive(&mut self) -> Value {
        self.lines.recv_timeout(Duration::from_secs(10)).expect("the server answers")
    }

    /// Waits for the result of a call.
    fn end(&mut self, id: u64) -> Value {
        let result = self.end_whole(id);
        let text = result["content"][0]["text"].as_str().unwrap();
        if result["isError"] == true { text.into() } else { serde_json::from_str(text).unwrap() }
    }

    /// The same with everything that the protocol adds.
    fn end_whole(&mut self, id: u64) -> Value {
        loop {
            if let Some(result) = self.results.remove(&id) {
                return result;
            }
            let mut message = self.receive();
            if let Some(id) = message["id"].as_u64() {
                self.results.insert(id, message["result"].take());
            }
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        let id = self.begin(tool, args);
        self.end(id)
    }

    /// Whether a call is still without a result after everything before it is done.
    fn is_waiting(&mut self, id: u64) -> bool {
        self.call("library", json!({}));
        !self.results.contains_key(&id)
    }
}

impl Agent {
    /// Opens a canvas and waits for its first question.
    fn listen_to(&mut self, args: Value) -> u64 {
        let opened = self.call("open_canvas", args);
        assert_eq!(opened["status"], "open", "{opened}");
        self.begin("next_question", json!({ "canvas": opened["canvas"] }))
    }

    /// Sends a whole answer.
    fn answer(&mut self, event: &Value, title: &str, text: &str) -> Value {
        self.call("answer", json!({ "canvas": event["canvas"], "request": event["request"], "sequence": 0, "text": text, "final": true, "title": title }))
    }

    fn next(&mut self, event: &Value) -> u64 {
        self.begin("next_question", json!({ "canvas": event["canvas"] }))
    }
}

/// Runs a tool as a script does.
fn script(store: &Store, words: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_commonplace")).arg("tool").args(words).env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::null()).output().unwrap();
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)))
}

/// The code of a call that did nothing.
fn code(result: &Value) -> Value {
    serde_json::from_str::<Value>(result.as_str().expect("the call failed")).unwrap()["error"].take()
}

impl Drop for Agent {
    fn drop(&mut self) {
        drop(self.input.take());
        self.child.wait().unwrap();
    }
}

fn store() -> Store {
    // The path of a socket must be short.
    Store::at(std::env::temp_dir().join(format!("commonplace-{}", ids::short())))
}

/// A small real picture. Another shade makes another file.
fn png(shade: u8) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageLuma8(image::GrayImage::from_pixel(1, 1, image::Luma([shade]))).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
    bytes.into_inner()
}

/// Waits until the screen shows something.
fn wait_until(app: &App, is_so: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..500 {
        let state = app.person(json!({ "type": "look" }));
        if is_so(&state) {
            return state;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the screen does not show it");
}

fn ask(id: &str, parent: &Value, question: &str) -> Value {
    json!({ "type": "branch_request", "node_id": id, "parent_id": parent, "question": question, "branch_type": "followup" })
}

/// The ids in the rows of a map.
fn ids_in(rows: &Value) -> Vec<&str> {
    rows.as_array().into_iter().flatten().map(|row| row[0].as_str().unwrap()).collect()
}

#[test]
fn an_agent_opens_a_document_and_answers_question_after_question() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let waiting = agent.listen_to(json!({ "title": "Trees", "content": "Trees grow." }));
    let state = wait_until(&app, |state| !state.is_null());
    let (canvas, root) = (&state["canvas_id"], &state["root_id"]);
    assert!(agent.is_waiting(waiting));
    assert_eq!(app.person(ask("one", root, "Why?"))["nodes"]["one"]["work"], "Thinking");
    let event = agent.end(waiting);
    assert_eq!((&event["status"], &event["question"], &event["way"], &event["card"]), (&json!("question"), &json!("Why?"), &json!(["Trees"]), &json!("one")));
    assert_eq!(ids_in(&event["near"]), [root.as_str().unwrap(), "one"]);
    // The agent wrote the document itself, so it does not get it again.
    assert!(event.get("trail").is_none() && event.get("notes").is_none());
    // A second question waits in a queue.
    assert_eq!(app.person(ask("two", root, "How?"))["nodes"]["two"]["work"], "Queued");
    let part = |number: u64, text: &str, is_final: bool| json!({ "canvas": canvas, "request": event["request"], "sequence": number, "text": text, "final": is_final, "title": "Light" });
    let text = |app: &App| app.person(json!({ "type": "look" }))["nodes"]["one"]["markdown"].clone();
    assert_eq!(agent.call("answer", part(0, "Because ", false)), json!({ "status": "received", "card": "one" }));
    assert_eq!(text(&app), "Because ");
    // A part that comes twice is there once, and a part cannot be left out.
    assert_eq!(agent.call("answer", part(0, "Because ", false))["duplicate"], true);
    assert_eq!(code(&agent.call("answer", part(2, "light.", true))), "conflict");
    assert_eq!(text(&app), "Because ");
    let saved = agent.call("answer", part(1, "of light.", true));
    assert_eq!((&saved["status"], &saved["card"]), (&json!("saved"), &json!("one")));
    let state = app.person(json!({ "type": "look" }));
    assert_eq!(state["nodes"]["one"], json!({ "title": "Light", "markdown": "Because of light.", "is_pending": false, "base_url": null, "work": null }));
    assert_eq!(agent.call("answer", part(1, "of light.", true))["duplicate"], true);
    assert_eq!(code(&agent.call("answer", json!({ "canvas": canvas, "request": "nope", "sequence": 0, "text": "x", "final": true }))), "missing_source");
    // The agent wrote this answer, so it may rewrite it at once.
    let edit = json!({ "canvas": canvas, "revision": saved["revision"], "operation_id": "better", "actions": [{ "op": "edit", "id": "one", "text": "Because of sunlight." }] });
    assert_eq!(agent.call("change", edit)["status"], "saved");
    let waiting = agent.next(&event);
    let next = agent.end(waiting);
    assert_eq!((&next["question"], &next["card"]), (&json!("How?"), &json!("two")));
    // The person ends the session, and the waiting call learns why.
    agent.answer(&next, "Water", "With water.");
    let waiting = agent.next(&event);
    assert!(agent.is_waiting(waiting));
    app.person(json!({ "type": "node_create", "id": "n1", "parent_id": "two", "markdown": "Nice", "origin": { "kind": "note" } }));
    app.person(json!({ "type": "done" }));
    let end = agent.end(waiting);
    assert_eq!((&end["status"], &end["reason"], &end["notes"][0]["content"]), (&json!("session_closed"), &json!("done"), &json!("Nice")));
    let waiting = agent.next(&event);
    assert_eq!(code(&agent.end(waiting)), "session_closed");
    assert_eq!(store.load(canvas.as_str().unwrap()).unwrap().unwrap().document("two").unwrap().markdown, "With water.");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_waits_only_as_long_as_it_wants() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let opened = agent.call("open_canvas", json!({ "title": "Trees", "content": "Trees grow." }));
    let wait = |seconds: u64| json!({ "canvas": opened["canvas"], "seconds": seconds });
    assert_eq!(agent.call("next_question", wait(0))["status"], "timeout");
    let long = agent.begin("next_question", wait(1));
    assert_eq!(agent.call("next_question", wait(5))["status"], "already_listening");
    assert_eq!(agent.end(long)["status"], "timeout");
    // A question that comes while nobody listens waits, and the person sees no banner yet.
    let state = app.person(ask("one", &opened["root"], "Why?"));
    assert!(state["away"].is_null());
    assert_eq!(agent.call("next_question", wait(5))["question"], "Why?");
    // Until it has an answer, the agent gets it again.
    assert_eq!(agent.call("next_question", wait(5))["question"], "Why?");
    for (args, says) in [(json!({}), "Give exactly one"), (json!({ "canvas": "a", "content": "b" }), "Give exactly one"), (json!({ "content": "b" }), "title is required")] {
        assert!(agent.call("open_canvas", args).as_str().unwrap().contains(says));
    }
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn questions_wait_for_an_agent_that_left() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let file = store.folder().join("text.md");
    std::fs::write(&file, "# Rivers\n\nThey flow.").unwrap();
    let waiting = agent.listen_to(json!({ "title": "Rivers", "path": file }));
    let state = wait_until(&app, |state| !state.is_null());
    let (canvas, root) = (&state["canvas_id"], &state["root_id"]);
    // A cancelled call gets no result, but the canvas shows that nobody listens.
    assert!(agent.is_waiting(waiting));
    agent.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": waiting } }));
    wait_until(&app, |state| state["away"] == "Cancelled");
    app.person(ask("one", root, "First"));
    drop(agent);
    assert_eq!(wait_until(&app, |state| !state["ended"].is_null())["ended"], "agent_exited");
    app.person(ask("two", root, "Second"));

    let mut agent = Agent::start(&store);
    let waiting = agent.listen_to(json!({ "canvas": canvas }));
    let event = agent.end(waiting);
    assert_eq!((&event["question"], &event["saved"]), (&json!("First"), &json!(true)));
    // This agent has never seen the document, which came from a file.
    assert_eq!(event["trail"][0]["markdown"], "# Rivers\n\nThey flow.");
    agent.answer(&event, "One", "1");
    let waiting = agent.next(&event);
    let next = agent.end(waiting);
    assert_eq!((&next["question"], next.get("trail")), (&json!("Second"), None));
    // Another agent works on a part of it, and the first one listens again.
    let delegated = agent.call("answer", json!({ "canvas": canvas, "request": next["request"], "delegate": true }));
    assert_eq!(delegated["status"], "delegated");
    assert_eq!(app.person(json!({ "type": "look" }))["nodes"]["two"]["work"], "Delegated");
    let waiting = agent.next(&event);
    assert!(agent.is_waiting(waiting));
    let done = agent.answer(&next, "Two", "2");
    assert_eq!((&done["status"], &done["card"]), (&json!("saved"), &json!("two")));
    app.person(ask("three", &json!("two"), "Third"));
    assert!(agent.end(waiting).get("trail").is_none(), "it sent this text itself");
    app.person(json!({ "type": "wait_long" }));
    assert_eq!(app.person(json!({ "type": "look" }))["away"], "Quiet");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn two_agents_work_at_once_and_one_canvas_has_one_agent() {
    let store = store();
    let app = App::start(&store);
    let (mut first, mut second) = (Agent::start(&store), Agent::start(&store));
    let on_first = first.listen_to(json!({ "title": "A", "content": "a" }));
    let a = wait_until(&app, |state| !state.is_null());
    let on_second = second.listen_to(json!({ "title": "B", "content": "b" }));
    let b = wait_until(&app, |state| state["canvas_id"] != a["canvas_id"]);
    // The starting document is off the screen, but its agent can still add to it. Nobody else reaches it.
    let add = |operation: &str, read: &Value| json!({ "canvas": a["canvas_id"], "revision": read["revision"], "operation_id": operation, "actions": [{ "op": "add", "title": "Leaf", "text": "Green." }] });
    let start = first.call("read", json!({ "canvas": a["canvas_id"] }));
    let own = first.call("change", add("one", &start));
    assert_eq!((&own["status"], own.get("duplicate")), (&json!("saved"), None));
    for (tool, args) in [("read", json!({ "canvas": a["canvas_id"] })), ("search", json!({ "canvas": a["canvas_id"], "query": "leaf" })), ("change", add("two", &start))] {
        assert_eq!(code(&second.call(tool, args)), "session_closed", "{tool}");
    }
    // The second agent takes the starting document over, and the first one learns it.
    let taken = second.listen_to(json!({ "canvas": a["canvas_id"] }));
    assert_eq!(first.end(on_first)["reason"], "superseded");
    assert_eq!(code(&first.call("read", json!({ "canvas": a["canvas_id"] }))), "session_closed");
    // It knows the canvas as it was before, and its new card is in nobody's way.
    let foreign = second.call("change", add("two", &start));
    assert_eq!((&foreign["status"], foreign.get("duplicate")), (&json!("saved"), None));
    assert_eq!(second.call("change", add("two", &start))["duplicate"], true);
    let nothing = second.call("read", json!({ "canvas": a["canvas_id"], "ids": ["nothing"] }));
    assert_eq!(code(&nothing), "missing_source");
    let read = second.call("read", json!({ "canvas": a["canvas_id"], "ids": foreign["added"] }));
    assert_eq!(read["rows"][0]["text"], "Green.");
    assert_eq!(second.call("read", json!({ "canvas": a["canvas_id"] }))["total"], 3);
    wait_until(&app, |state| state["canvas_id"] == a["canvas_id"] && state["ended"].is_null());
    assert!(second.is_waiting(taken) && second.is_waiting(on_second));
    // Listening again does not change the screen, unless the person asked to see the canvas.
    assert_eq!(second.call("open_canvas", json!({ "canvas": b["canvas_id"] }))["status"], "open");
    assert_eq!(second.call("next_question", json!({ "canvas": b["canvas_id"] }))["status"], "already_listening");
    assert_eq!(app.person(json!({ "type": "look" }))["canvas_id"], a["canvas_id"]);
    second.call("open_canvas", json!({ "canvas": b["canvas_id"], "show": true }));
    assert_eq!(wait_until(&app, |state| state["canvas_id"] == b["canvas_id"])["nodes"].as_object().unwrap().len(), 1);
    // The app quits.
    drop(app);
    assert_eq!(second.end(taken)["reason"], "session_closed");
    assert_eq!(second.end(on_second)["reason"], "session_closed");
    assert_ne!(a["canvas_id"], b["canvas_id"]);
    drop((first, second));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_waiting_call_reports_progress_and_files_are_copied() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let picture = store.folder().join("p.png");
    std::fs::write(&picture, png(0)).unwrap();
    let args = json!({ "title": "A", "content": "![x](asset:one.png)", "assets": [{ "name": "one.png", "file_path": picture }] });
    let opened = agent.call("open_canvas", args);
    agent.send(json!({ "jsonrpc": "2.0", "id": "o", "method": "tools/call", "params": { "name": "next_question", "arguments": { "canvas": opened["canvas"] }, "_meta": { "progressToken": "p" } } }));
    for step in 1..3 {
        let params = json!({ "progressToken": "p", "progress": step, "message": "Waiting for canvas activity." });
        assert_eq!(agent.receive(), json!({ "method": "notifications/progress", "params": params, "jsonrpc": "2.0" }));
    }
    let state = wait_until(&app, |state| !state.is_null());
    let canvas = state["canvas_id"].as_str().unwrap();
    app.person(ask("one", &state["root_id"], "?"));
    let event = loop {
        let message = agent.receive();
        if message["id"] == "o" {
            break serde_json::from_str::<Value>(message["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        }
    };
    let part = json!({ "canvas": canvas, "request": event["request"], "sequence": 0, "text": "x", "final": false, "base_url": "https://example.com/a", "assets": [{ "name": "two.png", "file_path": picture }] });
    agent.call("answer", part);
    assert_eq!(store.files(canvas).unwrap().keys().collect::<Vec<_>>(), ["one.png", "two.png"]);
    // A part that comes twice brings the same file again. Another file does not take the place of a picture that an answer shows.
    let part = |file: &std::path::Path| json!({ "canvas": canvas, "request": event["request"], "sequence": 0, "text": "x", "final": false, "assets": [{ "name": "two.png", "file_path": file }] });
    assert_eq!(agent.call("answer", part(&picture))["duplicate"], true);
    let other = store.folder().join("other.png");
    std::fs::write(&other, png(1)).unwrap();
    assert_eq!(agent.call("answer", part(&other)), "Error: The canvas already has another file two.png. Give yours another name");
    assert_eq!(store.files(canvas).unwrap()["two.png"], png(0));
    // Another file of the Mac does not get in under the name of a picture.
    std::fs::write(&picture, "hunter2").unwrap();
    let part = json!({ "canvas": canvas, "request": event["request"], "sequence": 1, "text": "y", "final": false, "assets": [{ "name": "three.svg", "file_path": picture }] });
    assert_eq!(agent.call("answer", part), "Error: The file for three.svg is no SVG, so it was not added");
    assert_eq!(store.files(canvas).unwrap().len(), 2);
    // The person removes the card. The rest of the answer is dropped, and the call waits for the next question.
    app.person(json!({ "type": "delete_node", "node_id": "one" }));
    assert_eq!(agent.answer(&event, "T", "y")["status"], "removed");
    let waiting = agent.next(&event);
    assert!(agent.is_waiting(waiting));
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_draws_when_the_person_allows_it() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let picture = |event: &Value| json!({ "canvas": event["canvas"], "request": event["request"], "prompt": "A tree. Large." });
    assert_eq!(code(&agent.call("generate_image", json!({ "canvas": "a", "request": "b", "prompt": "c" }))), "forbidden");
    store.set_preference("ai-images", Some("on")).unwrap();
    assert_eq!(agent.receive()["method"], "notifications/tools/list_changed");
    let waiting = agent.listen_to(json!({ "title": "A", "content": "a" }));
    let state = wait_until(&app, |state| !state.is_null());
    app.person(ask("one", &state["root_id"], "Draw"));
    let event = agent.end(waiting);
    let drawn = agent.call("generate_image", picture(&event));
    assert_eq!((&drawn["status"], &drawn["width"], &drawn["height"]), (&json!("ok"), &json!(2), &json!(3)));
    let (canvas, name) = (state["canvas_id"].as_str().unwrap(), drawn["asset"].as_str().unwrap());
    assert_eq!(drawn["markdown"], format!("![A tree.](asset:{name})"));
    assert!(store.asset(canvas, name).unwrap().is_file());
    // The app answers first and saves then.
    app.person(json!({ "type": "look" }));
    assert_eq!(store.load(canvas).unwrap().unwrap().document("one").unwrap().extension("generated_images")[name]["prompt"], "A tree. Large.");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

/// An agent with a question that waits for a picture. `mode` says how the stand-in for Codex behaves. An API key is in the environment.
fn drawing_agent(store: &Store, app: &App, mode: &str) -> (Agent, Value) {
    store.set_preference("ai-images", Some("on")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_commonplace"));
    command.arg("mcp").env("FAKE_CODEX_IMAGE_MODE", mode).env("OPENAI_API_KEY", "sk-other").env("CODEX_API_KEY", "sk-other");
    let mut agent = Agent::start_with(store, command);
    let waiting = agent.listen_to(json!({ "title": "A", "content": "a" }));
    let state = wait_until(app, |state| !state.is_null());
    app.person(ask("one", &state["root_id"], "Draw"));
    let event = agent.end(waiting);
    (agent, event)
}

/// The files that Codex keeps in one of its folders.
fn kept_by_codex(store: &Store, folder: &str) -> Vec<std::path::PathBuf> {
    let files = |folder: &std::path::Path| std::fs::read_dir(folder).into_iter().flatten().map(|entry| entry.unwrap().path()).collect::<Vec<_>>();
    files(&store.folder().join("codex-image-home").join(folder)).into_iter().flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] }).collect()
}

#[test]
fn a_picture_is_drawn_with_the_plan_of_the_person_and_stays_only_in_the_canvas() {
    let store = store();
    let app = App::start(&store);
    let (mut agent, event) = drawing_agent(&store, &app, "ok");
    let mut draw = |more: Value| {
        let mut args = json!({ "canvas": event["canvas"], "request": event["request"], "prompt": "A tree." });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let drawn = agent.call("generate_image", args);
        assert_eq!(drawn["status"], "ok", "{drawn}");
        assert!(kept_by_codex(&store, "generated_images").is_empty());
        drawn["asset"].as_str().unwrap().to_string()
    };
    let first = draw(json!({}));
    let picture = store.asset(event["canvas"].as_str().unwrap(), &first).unwrap();
    assert!(picture.is_file());
    // An edit goes on in the same conversation, with the picture from the canvas.
    let second = draw(json!({ "edit_of": first }));
    let log: Value = serde_json::from_slice(&std::fs::read(store.folder().join("codex-image-home/fake-codex-image-log.json")).unwrap()).unwrap();
    let argv: Vec<&str> = log["argv"].as_array().unwrap().iter().map(|word| word.as_str().unwrap()).collect();
    assert_eq!((argv[1], argv.iter().position(|word| *word == "-i").map(|at| argv[at + 1])), ("resume", picture.to_str()));
    assert!(log["stdin"].as_str().unwrap().contains("attached"));
    // The edit can be edited too.
    draw(json!({ "edit_of": second }));
    assert_eq!(kept_by_codex(&store, "sessions").len(), 1);
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_picture_that_did_not_get_into_the_canvas_does_not_stay_with_codex() {
    for end in ["fails", "is cancelled", "loses its agent"] {
        let store = store();
        let app = App::start(&store);
        let (mut agent, event) = drawing_agent(&store, &app, if end == "fails" { "quota_after_picture" } else { "hang_after_picture" });
        let call = agent.begin("generate_image", json!({ "canvas": event["canvas"], "request": event["request"], "prompt": "A tree." }));
        let is_clean = || kept_by_codex(&store, "generated_images").is_empty();
        let wait = |is_so: &dyn Fn() -> bool| assert!((0..500).any(|_| is_so() || { std::thread::sleep(Duration::from_millis(10)); false }), "{end}");
        if end == "fails" {
            assert_eq!(code(&agent.end(call)), "image_quota");
        } else {
            wait(&|| !is_clean());
        }
        if end == "is cancelled" {
            agent.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": call } }));
            wait(&is_clean);
        }
        drop(agent);
        assert!(is_clean(), "{end}");
        assert!(store.files(event["canvas"].as_str().unwrap()).unwrap().is_empty());
        drop(app);
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}

#[test]
fn the_canvas_knows_how_full_the_memory_of_claude_code_is() {
    let store = store();
    let app = App::start(&store);
    let home = store.folder().join("home/.claude");
    std::fs::create_dir_all(home.join("sessions")).unwrap();
    std::fs::create_dir_all(home.join("projects/one")).unwrap();
    let usage = json!({ "input_tokens": 100_000, "cache_read_input_tokens": 150_000, "cache_creation_input_tokens": 0, "output_tokens": 0 });
    let line = json!({ "type": "assistant", "message": { "model": "claude-fable-5", "usage": usage } });
    std::fs::write(home.join("projects/one/talk.jsonl"), format!("{line}\n")).unwrap();
    // A shell with the name of Claude Code starts the server, and says which conversation it has.
    let claude = store.folder().join("claude");
    std::os::unix::fs::symlink("/bin/bash", &claude).unwrap();
    let mut command = Command::new(claude);
    command.args(["-c", r#"echo '{"sessionId":"talk"}' > "$HOME/.claude/sessions/$$.json"; "$0" mcp; true"#, env!("CARGO_BIN_EXE_commonplace")]);
    let mut agent = Agent::start_with(&store, command);
    let waiting = agent.listen_to(json!({ "title": "A", "content": "a" }));
    let state = wait_until(&app, |state| state["usage"].is_array());
    assert_eq!(state["usage"], json!([25., false]));
    // While the agent works, the count is from before.
    assert_eq!(app.person(ask("one", &state["root_id"], "?"))["usage"], json!([25., true]));
    agent.end(waiting);
    drop(agent);
    drop(app);
    // Looking changes nothing.
    assert_eq!(std::fs::read_to_string(home.join("projects/one/talk.jsonl")).unwrap(), format!("{line}\n"));
    let names = |folder: &std::path::Path| std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect::<Vec<_>>();
    assert_eq!((names(&home.join("projects")), names(&home).len(), names(home.parent().unwrap()).len()), (vec!["one".to_string()], 2, 1));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn only_the_owner_reaches_the_app_and_nonsense_ends_the_connection() {
    use std::os::unix::{fs::PermissionsExt, net::UnixStream};
    let store = store();
    let app = App::start(&store);
    let folder = store.folder().join("mcp");
    assert_eq!(folder.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    let mut stream = UnixStream::connect(folder.join("app.sock")).unwrap();
    let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
    let mut call = |name: &str, args: Value| {
        writeln!(stream, "{}", json!({ "id": 1, "call": name, "args": args })).unwrap();
        lines.next().unwrap()
    };
    assert_eq!(call("open", json!({ "canvas": "../../secret" }))["error"], "Invalid canvas id: \"../../secret\"");
    assert_eq!(call("open", json!({}))["error"], "Invalid canvas id: \"\"");
    assert_eq!(call("answer", json!({ "sent": { "canvas": "x", "request": 5 } }))["value"]["error"], "session_closed");
    assert_eq!(call("format disk", json!(null))["error"], "Unknown call format disk");
    writeln!(stream, "nonsense").unwrap();
    assert!(lines.next().is_none());
    assert!(app.person(json!({ "type": "look" })).is_null());
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_writes_the_text_of_a_pdf() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/pdfs/mixed.pdf");
    let waiting = agent.listen_to(json!({ "path": file }));
    let state = wait_until(&app, |state| !state.is_null());
    let root = state["root_id"].as_str().unwrap();
    app.person(json!({ "type": "convert_pdf", "node_id": root }));
    let event = agent.end(waiting);
    let pictures = |event: &Value| event["pages"].as_array().unwrap().iter().filter(|page| std::path::Path::new(page["image_path"].as_str().unwrap()).is_file()).count();
    assert_eq!((&event["status"], &event["page_count"], pictures(&event)), (&json!("transcribe"), &json!(4), 4));
    let part = |number: u64, text: &str, is_final: bool| json!({ "canvas": event["canvas"], "request": event["request"], "sequence": number, "text": text, "final": is_final });
    agent.call("answer", part(0, "# Guide\n\n", false));
    agent.call("answer", part(1, "![Tree](figure:page-001:0.1,0.1,0.5,0.5) ![Lost](figure:page-099:0,0,1,1)", true));
    let last = agent.next(&event);
    let state = wait_until(&app, |state| state["nodes"][root]["work"].is_null());
    assert_eq!(state["nodes"][root]["markdown"], "# Guide\n\n![Tree](asset:fig-p001-1.png) *Lost*");
    assert_eq!(pictures(&event), 0);
    app.person(json!({ "type": "look" }));
    let canvas = store.load(state["canvas_id"].as_str().unwrap()).unwrap().unwrap();
    let pdf = canvas.document(root).unwrap().extension("pdf");
    assert_eq!((&pdf["converting"], &pdf["converted"], &pdf["convert_request"]), (&json!(false), &json!(true), &json!(false)));
    assert!(agent.is_waiting(last) && store.asset(&canvas.id, "fig-p001-1.png").unwrap().is_file());
    // It can look at the figure and at any page.
    let mut look = |name: &str, page: u64| {
        let id = agent.begin("asset", json!({ "canvas": canvas.id, "id": root, "name": name, "page": page }));
        agent.end_whole(id)
    };
    let source = pdf["source"]["asset"].as_str().unwrap();
    for result in [look("fig-p001-1.png", 1), look(source, 2)] {
        assert_eq!((&result["content"][1]["type"], &result["content"][1]["mimeType"]), (&json!("image"), &json!("image/png")), "{}", result["content"][0]["text"]);
    }
    assert_eq!(look(source, 99)["isError"], true);
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn the_canvas_knows_how_full_the_memory_of_codex_is() {
    let store = store();
    let app = App::start(&store);
    let folder = store.folder().join("home/.codex/sessions/2026");
    std::fs::create_dir_all(&folder).unwrap();
    let lines = [
        json!({ "type": "turn_context", "payload": { "model": "gpt" } }),
        json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "last_token_usage": { "total_tokens": 30 }, "model_context_window": 100 } } }),
    ];
    let transcript = lines.map(|line| format!("{line}\n")).concat();
    std::fs::write(folder.join("rollout-1.jsonl"), &transcript).unwrap();
    // A shell with the name of Codex keeps its transcript open, as Codex does.
    let codex = store.folder().join("codex");
    std::os::unix::fs::symlink("/bin/bash", &codex).unwrap();
    let mut command = Command::new(codex);
    command.args(["-c", r#"exec 9>> "$HOME/.codex/sessions/2026/rollout-1.jsonl"; "$0" mcp 9>&-; true"#, env!("CARGO_BIN_EXE_commonplace")]);
    let mut agent = Agent::start_with(&store, command);
    agent.listen_to(json!({ "title": "A", "content": "a" }));
    assert_eq!(wait_until(&app, |state| state["usage"].is_array())["usage"], json!([30., false]));
    assert_eq!(std::fs::read_to_string(folder.join("rollout-1.jsonl")).unwrap(), transcript);
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_script_reads_and_adds_to_the_canvas_that_an_agent_saw_in_the_list_after_a_file_changed() {
    use commonplace::mcp::{Host, serve};
    use futures::StreamExt;

    for (running, open) in [(false, false), (true, false), (true, true)] {
        let store = store();
        std::fs::create_dir_all(store.folder()).unwrap();
        let path = store.folder().join("river.canvas");
        std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
        let canvas = store.open_file(&path).unwrap();
        if running && !open {
            store.tidy();
        }
        // Another app changes the same canvas.
        std::fs::write(&path, include_str!("fixtures/corpus/05-deep-lineage.canvas").replace("corpus-deep", "corpus-empty")).unwrap();
        let id = canvas.id.clone();
        let app = running.then(|| {
            let mut events = serve(&store).unwrap();
            let mut host = Host::new(store.clone());
            std::thread::spawn(move || {
                let mut shown = open.then_some(canvas);
                // The agent leaves, and so does each of the two scripts.
                let mut left = 0;
                while let Some(event) = futures::executor::block_on(events.next()) {
                    let gone = matches!(event.message, commonplace::mcp::Message::Gone);
                    host.receive(event, shown.as_mut_slice());
                    left += usize::from(gone);
                    if left == 3 {
                        break;
                    }
                }
                shown
            })
        });
        let mut agent = Agent::start(&store);
        let listed = agent.call("library", json!({}))["rows"][0].clone();
        assert_eq!((&listed["canvas"], &listed["open"]), (&json!(id), &json!(open)));
        let read = script(&store, &["read", "--canvas", &id]);
        assert_eq!(read["title"], if open { "Empty root" } else { "Deep lineage" });
        assert_eq!(listed["title"], read["title"]);
        let sent = script(&store, &["change", "--canvas", &id, &json!({"revision":read["revision"], "operation_id":"add", "actions":[{"op":"add", "text":"River"}]}).to_string()]);
        drop(agent);
        let canvas = app.and_then(|app| app.join().unwrap()).unwrap_or_else(|| store.load(&id).unwrap().unwrap());
        assert_eq!(canvas.title, read["title"]);
        assert_eq!(canvas.document(sent["added"][0].as_str().unwrap()).unwrap().markdown, "River");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}

#[test]
fn an_agent_finds_a_parked_canvas_by_its_own_title_after_the_file_changes() {
    let store = store();
    let app = App::start(&store);
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
    let id = store.open_file(&path).unwrap().id;
    let mut agent = Agent::start(&store);
    agent.listen_to(json!({"canvas":id}));
    wait_until(&app, |state| state["canvas_id"] == id);
    agent.listen_to(json!({"title":"Other","content":"Another canvas."}));
    wait_until(&app, |state| state["canvas_id"] != id);
    std::fs::write(&path, include_bytes!("fixtures/corpus/05-deep-lineage.canvas")).unwrap();
    let listed = agent.call("library", json!({"query":"Empty root"}));
    assert_eq!(listed["rows"][0]["canvas"], id);
    assert_eq!(agent.call("read", json!({"canvas":id}))["title"], "Empty root");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_script_looks_who_has_a_canvas_only_when_it_is_its_turn() {
    use commonplace::mcp::{Host, serve};
    use futures::StreamExt;

    let store = store();
    std::fs::create_dir_all(store.folder()).unwrap();
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
    let canvas = store.open_file(&path).unwrap();
    let id = canvas.id.clone();
    let mut events = serve(&store).unwrap();
    let mut host = Host::new(store.clone());
    let (open, opened) = std::sync::mpsc::channel();
    let (ask, asked) = std::sync::mpsc::channel();
    let app = std::thread::spawn(move || {
        let (mut shown, mut left) = (None, 0);
        while let Some(event) = futures::executor::block_on(events.next()) {
            shown = shown.or_else(|| opened.try_recv().ok());
            if let commonplace::mcp::Message::Call { name, .. } = &event.message {
                ask.send(name.clone()).unwrap();
            }
            let gone = matches!(event.message, commonplace::mcp::Message::Gone);
            host.receive(event, shown.as_mut_slice());
            left += usize::from(gone);
            if left == 2 {
                break;
            }
        }
        shown.unwrap()
    });
    let read = script(&store, &["read", "--canvas", &id]);
    assert!(asked.try_iter().any(|name| name == "read"));
    // Another script is still saving when this one wants to add a card. The person opens the canvas in the meantime.
    let turn = store.wait_for_turn().unwrap();
    let change = json!({"revision":read["revision"], "operation_id":"add", "actions":[{"op":"add", "text":"Wet"}]}).to_string();
    std::thread::scope(|scope| {
        let adding = scope.spawn(|| script(&store, &["change", "--canvas", &id, &change]));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(asked.try_iter().next().is_none());
        open.send(canvas).unwrap();
        drop(turn);
        assert_eq!(adding.join().unwrap()["status"], "saved");
    });
    assert!(app.join().unwrap().documents.values().any(|document| document.markdown == "Wet"));
    assert!(!std::fs::read_to_string(&path).unwrap().contains("Wet"), "the window saves it");
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_brings_an_image_with_a_change_and_suggests_what_the_app_does() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let picture = store.folder().join("p.png");
    std::fs::write(&picture, png(0)).unwrap();
    let opened = agent.call("open_canvas", json!({ "title": "A", "content": "a" }));
    let canvas = opened["canvas"].as_str().unwrap();
    let change = |operation: &str, parent: &str| json!({ "canvas": canvas, "revision": opened["revision"], "operation_id": operation, "assets": [{ "name": "map.png", "file_path": picture }],
        "actions": [{ "op": "add", "text": "![Map](asset:map.png)", "parent": parent }] });
    // A change that does not happen leaves no file behind.
    assert_eq!(code(&agent.call("change", change("o1", "nothing"))), "missing_source");
    assert!(store.files(canvas).unwrap().is_empty());
    let root = opened["root"].as_str().unwrap();
    assert_eq!(agent.call("change", change("o2", root))["status"], "saved");
    assert_eq!(store.files(canvas).unwrap()["map.png"], png(0));
    assert_eq!(agent.call("change", change("o2", root))["duplicate"], true);
    std::fs::write(&picture, png(1)).unwrap();
    assert_eq!(code(&agent.call("change", change("o3", root))), "invalid_action");
    assert_eq!(store.files(canvas).unwrap()["map.png"], png(0), "nothing replaces a file of the canvas");
    let ask = json!({ "canvas": canvas, "operation_id": "o4", "action": { "op": "ask", "parent": root, "question": "Why?" } });
    assert_eq!(agent.call("app", ask.clone())["status"], "needs_confirmation");
    assert_eq!(app.person(json!({ "type": "look" }))["nodes"].as_object().unwrap().len(), 2, "nobody asked yet");
    agent.call("open_canvas", json!({ "title": "B", "content": "b" }));
    wait_until(&app, |state| state["canvas_id"] != canvas);
    assert_eq!(code(&agent.call("app", ask)), "session_closed");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}
