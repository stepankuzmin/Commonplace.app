//! An agent and a person on one book: the real MCP server on one side, and the app without a window on the other.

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
        loop {
            if let Some(result) = self.results.remove(&id) {
                let text = result["content"][0]["text"].as_str().unwrap();
                return if result["isError"] == true { text.into() } else { serde_json::from_str(text).unwrap() };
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

fn ids_of(entries: &Value) -> Vec<&str> {
    entries.as_array().into_iter().flatten().map(|entry| entry["id"].as_str().unwrap()).collect()
}

#[test]
fn an_agent_opens_a_document_and_answers_question_after_question() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let waiting = agent.begin("open_book", json!({ "title": "Trees", "content": "Trees grow." }));
    let state = wait_until(&app, |state| !state.is_null());
    let root = &state["root_id"];
    assert!(agent.is_waiting(waiting));
    assert_eq!(app.person(ask("one", root, "Why?"))["nodes"]["one"]["work"], "Thinking");
    let event = agent.end(waiting);
    let (session, first) = (&event["session_id"], &event["request_id"]);
    assert_eq!((&event["status"], &event["question"], &event["lineage"]), (&json!("branch_request"), &json!("Why?"), &json!(["Trees"])));
    assert_eq!(event["map"]["nodes"][1], json!({ "id": "one", "parent": root, "title": "Why?", "status": "pending" }));
    // The agent wrote the document itself, so it does not get it again.
    assert!(event.get("thread").is_none() && event.get("notes").is_none());
    // A second question waits in a queue.
    assert_eq!(app.person(ask("two", root, "How?"))["nodes"]["two"]["work"], "Queued");
    let part = agent.call("answer_branch", json!({ "session_id": session, "request_id": first, "content": "Because ", "partial": true }));
    assert_eq!(part, json!({ "ok": true, "node_id": "one", "request_id": first, "partial": true }));
    assert_eq!(app.person(json!({ "type": "look" }))["nodes"]["one"]["markdown"], "Because ");
    let next = agent.call("answer_branch", json!({ "session_id": session, "request_id": first, "title": "Light", "content": "Because of light." }));
    assert_eq!((&next["question"], &next["node_id"]), (&json!("How?"), &json!("two")));
    let state = app.person(json!({ "type": "look" }));
    assert_eq!(state["nodes"]["one"], json!({ "title": "Light", "markdown": "Because of light.", "is_pending": false, "base_url": null, "work": null }));
    let again = agent.call("answer_branch", json!({ "session_id": session, "request_id": first, "content": "x" }));
    assert_eq!((&again["duplicate"], &again["node_id"]), (&json!(true), &json!("one")));
    assert_eq!(agent.call("answer_branch", json!({ "session_id": session, "request_id": "nope", "content": "x" })), "Error: No pending branch request nope");
    // The person ends the session, and the waiting call learns why.
    let waiting = agent.begin("answer_branch", json!({ "session_id": session, "request_id": next["request_id"], "title": "Water", "content": "With water." }));
    wait_until(&app, |state| state["nodes"]["two"]["is_pending"] == false);
    app.person(json!({ "type": "node_create", "id": "n1", "parent_id": "two", "markdown": "Nice", "origin": { "kind": "note" } }));
    app.person(json!({ "type": "done" }));
    let end = agent.end(waiting);
    assert_eq!((&end["status"], &end["reason"], &end["notes"][0]["content"]), (&json!("session_closed"), &json!("done"), &json!("Nice")));
    assert_eq!(store.load(state["book_id"].as_str().unwrap()).unwrap().unwrap().node("two").unwrap().markdown, "With water.");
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
    let waiting = agent.begin("open_book", json!({ "title": "Rivers", "file_path": file }));
    let state = wait_until(&app, |state| !state.is_null());
    let (book, root) = (&state["book_id"], &state["root_id"]);
    // A cancelled call gets no result, but the canvas shows that nobody listens.
    agent.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": waiting } }));
    wait_until(&app, |state| state["away"] == "Cancelled");
    app.person(ask("one", root, "First"));
    drop(agent);
    assert_eq!(wait_until(&app, |state| !state["ended"].is_null())["ended"], "agent_exited");
    app.person(ask("two", root, "Second"));

    let mut agent = Agent::start(&store);
    let event = agent.call("open_book", json!({ "book_id": book }));
    assert_eq!((&event["question"], &event["saved"]), (&json!("First"), &json!(true)));
    // This agent has never seen the document, which came from a file.
    assert_eq!(event["thread"][0]["markdown"], "# Rivers\n\nThey flow.");
    let next = agent.call("answer_branch", json!({ "session_id": event["session_id"], "request_id": event["request_id"], "title": "One", "content": "1" }));
    assert_eq!((&next["question"], next.get("thread")), (&json!("Second"), None));
    // Another agent works on a part of it, and the first one listens again.
    let delegated = agent.call("answer_branch", json!({ "session_id": next["session_id"], "request_id": next["request_id"], "delegated": true }));
    assert_eq!(delegated["delegated"], true);
    assert_eq!(app.person(json!({ "type": "look" }))["nodes"]["two"]["work"], "Delegated");
    let waiting = agent.begin("open_book", json!({ "book_id": book }));
    assert!(agent.is_waiting(waiting));
    assert_eq!(agent.call("open_book", json!({ "book_id": book }))["status"], "already_listening");
    let done = agent.call("answer_branch", json!({ "session_id": next["session_id"], "request_id": next["request_id"], "title": "Two", "content": "2" }));
    assert_eq!((&done["completed"], &done["delegated"]), (&json!(true), &json!(true)));
    app.person(ask("three", &json!("two"), "Third"));
    assert_eq!(ids_of(&agent.end(waiting)["thread"]), ["two"]);
    app.person(json!({ "type": "wait_long" }));
    assert_eq!(app.person(json!({ "type": "look" }))["away"], "Quiet");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn two_agents_work_at_once_and_one_book_has_one_agent() {
    let store = store();
    let app = App::start(&store);
    let (mut first, mut second) = (Agent::start(&store), Agent::start(&store));
    let on_first = first.begin("open_book", json!({ "title": "A", "content": "a" }));
    let a = wait_until(&app, |state| !state.is_null());
    let on_second = second.begin("open_book", json!({ "title": "B", "content": "b" }));
    let b = wait_until(&app, |state| state["book_id"] != a["book_id"]);
    // The first document is off the screen, but its agent can still add to it, and so can others.
    let add = |operation: &str, read: &Value| json!({ "book": a["book_id"], "revision": read["revision"], "operation_id": operation, "actions": [{ "op": "add", "title": "Leaf", "text": "Green." }] });
    let start = first.call("read", json!({ "book": a["book_id"] }));
    let own = first.call("change", add("one", &start));
    assert_eq!((&own["status"], own.get("duplicate")), (&json!("saved"), None));
    // The other agent read the book before, and its new card is in nobody's way.
    let foreign = second.call("change", add("two", &start));
    assert_eq!((&foreign["status"], foreign.get("duplicate")), (&json!("saved"), None));
    assert_eq!(second.call("change", add("two", &start))["duplicate"], true);
    let nothing = second.call("read", json!({ "book": a["book_id"], "ids": ["nothing"] }));
    assert_eq!(code(&nothing), "missing_source");
    let read = second.call("read", json!({ "book": a["book_id"], "ids": foreign["added"] }));
    assert_eq!(read["rows"][0]["text"], "Green.");
    assert_eq!(second.call("read", json!({ "book": a["book_id"] }))["total"], 3);
    // The second agent takes the first document over, and the first one learns it.
    let taken = second.begin("open_book", json!({ "book_id": a["book_id"] }));
    assert_eq!(first.end(on_first)["reason"], "superseded");
    wait_until(&app, |state| state["book_id"] == a["book_id"] && state["ended"].is_null());
    assert!(second.is_waiting(taken) && second.is_waiting(on_second));
    // Listening again does not change the screen, unless the person asked to see the book.
    assert_eq!(second.call("open_book", json!({ "book_id": b["book_id"] }))["status"], "already_listening");
    assert_eq!(app.person(json!({ "type": "look" }))["book_id"], a["book_id"]);
    second.call("open_book", json!({ "book_id": b["book_id"], "focus": true }));
    assert_eq!(wait_until(&app, |state| state["book_id"] == b["book_id"])["nodes"].as_object().unwrap().len(), 1);
    // The app quits.
    drop(app);
    assert_eq!(second.end(taken)["reason"], "session_closed");
    assert_eq!(second.end(on_second)["reason"], "session_closed");
    assert_ne!(a["book_id"], b["book_id"]);
    drop((first, second));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_waiting_call_reports_progress_and_files_are_copied() {
    let store = store();
    let app = App::start(&store);
    let mut agent = Agent::start(&store);
    let picture = store.folder().join("p.png");
    std::fs::write(&picture, "png").unwrap();
    let args = json!({ "title": "A", "content": "![x](asset:one.png)", "assets": [{ "name": "one.png", "file_path": picture }] });
    agent.send(json!({ "jsonrpc": "2.0", "id": "o", "method": "tools/call", "params": { "name": "open_book", "arguments": args, "_meta": { "progressToken": "p" } } }));
    for step in 1..3 {
        let params = json!({ "progressToken": "p", "progress": step, "message": "Waiting for canvas activity." });
        assert_eq!(agent.receive(), json!({ "method": "notifications/progress", "params": params, "jsonrpc": "2.0" }));
    }
    let state = wait_until(&app, |state| !state.is_null());
    let book = state["book_id"].as_str().unwrap();
    app.person(ask("one", &state["root_id"], "?"));
    let event = loop {
        let message = agent.receive();
        if message["id"] == "o" {
            break serde_json::from_str::<Value>(message["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        }
    };
    let part = json!({ "session_id": event["session_id"], "request_id": event["request_id"], "content": "x", "partial": true, "base_url": "https://example.com/a", "assets": [{ "name": "two.png", "file_path": picture }] });
    agent.call("answer_branch", part);
    assert_eq!(store.files(book).unwrap().keys().collect::<Vec<_>>(), ["one.png", "two.png"]);
    // The person removes the card. The rest of the answer is dropped, and the call waits for the next question.
    app.person(json!({ "type": "delete_node", "node_id": "one" }));
    let waiting = agent.begin("answer_branch", json!({ "session_id": event["session_id"], "request_id": event["request_id"], "title": "T", "content": "y" }));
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
    let picture = |event: &Value| json!({ "session_id": event["session_id"], "request_id": event["request_id"], "prompt": "A tree. Large." });
    assert_eq!(agent.call("generate_image", picture(&Value::Null)), "MCP error -32602: Tool generate_image disabled");
    store.set_preference("ai-images", Some("on")).unwrap();
    assert_eq!(agent.receive()["method"], "notifications/tools/list_changed");
    let waiting = agent.begin("open_book", json!({ "title": "A", "content": "a" }));
    let state = wait_until(&app, |state| !state.is_null());
    app.person(ask("one", &state["root_id"], "Draw"));
    let event = agent.end(waiting);
    let drawn = agent.call("generate_image", picture(&event));
    assert_eq!((&drawn["status"], &drawn["width"], &drawn["height"]), (&json!("ok"), &json!(2), &json!(3)));
    let (book, name) = (state["book_id"].as_str().unwrap(), drawn["asset"].as_str().unwrap());
    assert_eq!(drawn["markdown"], format!("![A tree.](asset:{name})"));
    assert!(store.asset(book, name).unwrap().is_file());
    // The app answers first and saves then.
    app.person(json!({ "type": "look" }));
    assert_eq!(store.load(book).unwrap().unwrap().node("one").unwrap().extension("generated_images")[name]["prompt"], "A tree. Large.");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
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
    let waiting = agent.begin("open_book", json!({ "title": "A", "content": "a" }));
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
    assert_eq!(call("open", json!({ "book_id": "../../secret" }))["error"], "Invalid book id: \"../../secret\"");
    assert_eq!(call("open", json!({}))["error"], "Invalid book id: \"\"");
    assert_eq!(call("answer", json!({ "session_id": "x", "request_id": 5 }))["value"]["status"], "session_closed");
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
    let waiting = agent.begin("open_book", json!({ "file_path": file }));
    let state = wait_until(&app, |state| !state.is_null());
    let root = state["root_id"].as_str().unwrap();
    app.person(json!({ "type": "convert_pdf", "node_id": root }));
    let event = agent.end(waiting);
    let pictures = |event: &Value| event["pages"].as_array().unwrap().iter().filter(|page| std::path::Path::new(page["image_path"].as_str().unwrap()).is_file()).count();
    assert_eq!((&event["status"], &event["page_count"], pictures(&event)), (&json!("convert_request"), &json!(4), 4));
    let part = |content: &str, is_partial: bool| json!({ "session_id": event["session_id"], "request_id": event["request_id"], "content": content, "partial": is_partial });
    agent.call("answer_branch", part("# Guide\n\n", true));
    let last = agent.begin("answer_branch", part("![Tree](figure:page-001:0.1,0.1,0.5,0.5) ![Lost](figure:page-099:0,0,1,1)", false));
    let state = wait_until(&app, |state| state["nodes"][root]["work"].is_null());
    assert_eq!(state["nodes"][root]["markdown"], "# Guide\n\n![Tree](asset:fig-p001-1.png) *Lost*");
    assert_eq!(pictures(&event), 0);
    app.person(json!({ "type": "look" }));
    let book = store.load(state["book_id"].as_str().unwrap()).unwrap().unwrap();
    let pdf = book.node(root).unwrap().extension("pdf");
    assert_eq!((&pdf["converting"], &pdf["converted"], &pdf["convert_request"]), (&json!(false), &json!(true), &json!(false)));
    assert!(agent.is_waiting(last) && store.asset(&book.id, "fig-p001-1.png").unwrap().is_file());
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
    agent.begin("open_book", json!({ "title": "A", "content": "a" }));
    assert_eq!(wait_until(&app, |state| state["usage"].is_array())["usage"], json!([30., false]));
    assert_eq!(std::fs::read_to_string(folder.join("rollout-1.jsonl")).unwrap(), transcript);
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_reads_and_adds_to_the_book_it_saw_in_the_list_after_a_file_changed() {
    use commonplace::mcp::{Host, serve};
    use futures::StreamExt;

    for (running, open) in [(false, false), (true, false), (true, true)] {
        let store = store();
        std::fs::create_dir_all(store.folder()).unwrap();
        let path = store.folder().join("river.canvas");
        std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
        let book = store.open_file(&path).unwrap();
        if running && !open {
            store.tidy();
        }
        // Another app changes the same book.
        std::fs::write(&path, include_str!("fixtures/corpus/05-deep-lineage.canvas").replace("corpus-deep", "corpus-empty")).unwrap();
        let id = book.id.clone();
        let app = running.then(|| {
            let mut events = serve(&store).unwrap();
            let mut host = Host::new(store.clone());
            std::thread::spawn(move || {
                let mut shown = open.then_some(book);
                while let Some(event) = futures::executor::block_on(events.next()) {
                    let gone = matches!(event.message, commonplace::mcp::Message::Gone);
                    host.receive(event, shown.as_mut_slice());
                    if gone {
                        break;
                    }
                }
                shown
            })
        });
        let mut agent = Agent::start(&store);
        let listed = agent.call("library", json!({}))["rows"][0].clone();
        assert_eq!((&listed["book"], &listed["open"]), (&json!(id), &json!(open)));
        let read = agent.call("read", json!({"book":id}));
        assert_eq!(read["title"], if open { "Empty root" } else { "Deep lineage" });
        assert_eq!(listed["title"], read["title"]);
        let sent = agent.call("change", json!({"book":id, "revision":read["revision"], "operation_id":"add", "actions":[{"op":"add", "text":"River"}]}));
        drop(agent);
        let book = app.and_then(|app| app.join().unwrap()).unwrap_or_else(|| store.load(&id).unwrap().unwrap());
        assert_eq!(book.title, read["title"]);
        assert_eq!(book.node(sent["added"][0].as_str().unwrap()).unwrap().markdown, "River");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}

#[test]
fn an_agent_finds_a_parked_book_by_its_own_title_after_the_file_changes() {
    let store = store();
    let app = App::start(&store);
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
    let id = store.open_file(&path).unwrap().id;
    let mut agent = Agent::start(&store);
    agent.begin("open_book", json!({"book_id":id}));
    wait_until(&app, |state| state["book_id"] == id);
    agent.begin("open_book", json!({"title":"Other","content":"Another book."}));
    wait_until(&app, |state| state["book_id"] != id);
    std::fs::write(&path, include_bytes!("fixtures/corpus/05-deep-lineage.canvas")).unwrap();
    let listed = agent.call("library", json!({"query":"Empty root"}));
    assert_eq!(listed["rows"][0]["book"], id);
    assert_eq!(agent.call("read", json!({"book":id}))["title"], "Empty root");
    drop(agent);
    drop(app);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn an_agent_looks_who_has_a_book_only_when_it_is_its_turn() {
    use commonplace::mcp::{Host, serve};
    use futures::StreamExt;

    let store = store();
    std::fs::create_dir_all(store.folder()).unwrap();
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_bytes!("fixtures/corpus/01-empty-root.canvas")).unwrap();
    let book = store.open_file(&path).unwrap();
    let id = book.id.clone();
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
    let mut agent = Agent::start(&store);
    let mut reader = Agent::start(&store);
    [&mut agent, &mut reader].into_iter().for_each(|agent| drop(agent.call("library", json!({}))));
    let read = agent.call("read", json!({"book":id}));
    assert!(asked.try_iter().any(|name| name == "read"));
    // Another agent is still saving when this one wants to add a card. The person opens the book in the meantime.
    let turn = store.wait_for_turn().unwrap();
    agent.begin("change", json!({"book":id, "revision":read["revision"], "operation_id":"add", "actions":[{"op":"add", "text":"Wet"}]}));
    reader.begin("read", json!({"book":id}));
    std::thread::sleep(std::time::Duration::from_millis(300));
    // Reading a closed book writes its working copy, so that waits too.
    assert!(asked.try_iter().all(|name| name == "open_ids"));
    open.send(book).unwrap();
    drop(turn);
    agent.call("read", json!({"book":id}));
    drop(agent);
    drop(reader);
    assert!(app.join().unwrap().nodes.values().any(|node| node.markdown == "Wet"));
    assert!(!std::fs::read_to_string(&path).unwrap().contains("Wet"), "the window saves it");
    std::fs::remove_dir_all(store.folder()).unwrap();
}
