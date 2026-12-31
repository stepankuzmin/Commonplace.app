//! The MCP server that an agent starts: `Commonplace mcp`. It speaks JSON-RPC, one message on each line.
//!
//! This process has no window. Tools for saved canvases work on the files, and everything about an open canvas goes to the
//! running app through a socket.

mod context;
mod draw;
mod gauge;
mod host;
pub mod line;
pub mod model;
mod open;
mod pictures;
mod schema;
mod session;
mod socket;
mod stored;

pub use host::{Change, Host, Opening};
pub use session::{Away, QUIET, Work};
#[cfg(test)]
pub use socket::{Connection, connection};
pub use socket::{Event, Message, serve};

use crate::{ai::Stop, book::tools::{self, Refusal}, store::Store};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use pictures::Pictures;
use socket::{App, Lost};
use std::{
    collections::HashMap,
    io::{self, BufRead, Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// The longest message an agent may send.
const LINE: u64 = 64 * 1024 * 1024;

/// How often an agent that asks for progress hears that its call still waits.
const PROGRESS: Duration = Duration::from_secs(4 * 60);

/// How often the server looks for changed settings.
const SETTINGS: Duration = Duration::from_secs(1);

struct Server {
    store: Store,
    output: Mutex<Box<dyn Write + Send>>,
    /// The name of the agent, for the person.
    agent: Mutex<String>,
    app: Mutex<Option<Arc<App>>>,
    /// Calls without a result, by the text of their JSON-RPC ids.
    running: Mutex<HashMap<String, Stop>>,
    has_images: AtomicBool,
    pictures: Pictures,
    /// Lets each canvas get one picture after the other, by the ids of the sessions.
    drawing: Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

/// A tool call that has no result yet.
struct Call {
    server: Arc<Server>,
    id: Value,
    name: String,
    stop: Stop,
    /// The files that go away again if the call changes nothing.
    files: Option<open::NewFiles>,
    /// Ends the progress notices when it is dropped.
    _progress: Option<mpsc::Sender<()>>,
}

fn text(text: impl Into<Value>) -> Value {
    json!({ "content": [{ "type": "text", "text": text.into() }] })
}

fn failed(message: String) -> Value {
    let mut result = text(message);
    result["isError"] = true.into();
    result
}

impl Call {
    /// Sends the result. An agent that cancelled the call expects none.
    fn end(mut self, result: Result<Value>) {
        if let Some(files) = self.files.take().filter(|_| result.as_ref().map_or(true, |value| value["error"].is_string())) {
            files.remove(&self.server.store);
        }
        if let Err(error) = &result {
            eprintln!("[commonplace] {} failed: {error}", self.name);
        }
        // The app only says which file it is. Reading and drawing happen here, so that nobody at the canvas waits.
        if self.name == "asset"
            && let Ok(found) = result.as_ref().map(Value::clone)
            && !found["error"].is_string()
        {
            std::thread::spawn(move || {
                let result = pictures::with_file(&self.server.store, found).unwrap_or_else(|error| failed(Refusal::new("missing_source", format!("{error:#}")).write().to_string()));
                self.send(result);
            });
            return;
        }
        self.send(match result {
            // A tool that did nothing says why with a code.
            Ok(value) if value["error"].is_string() => failed(value.to_string()),
            Ok(value) => text(value.to_string()),
            Err(error) => failed(format!("Error: {error}")),
        });
    }

    fn send(self, result: Value) {
        self.server.running.lock().unwrap().remove(&self.id.to_string());
        if !self.stop.is_stopped() {
            self.server.reply(&self.id, result);
        }
    }

    /// Sends the call to the app. It ends when the app has a result. The number is the one that the app knows it by.
    fn forward(self, app: &Arc<App>, name: &str, args: &Value) -> u64 {
        let (stop, canceller) = (self.stop.clone(), app.clone());
        let canvas = stored::id(args, "canvas");
        let lost = app.clone();
        let call = app.call(name, args, move |result| {
            // Drawing takes a while, and other results must not wait for it.
            if let Ok(event) = &result
                && Pictures::are_missing(event)
            {
                let event = event.clone();
                std::thread::spawn(move || {
                    open::with_pictures(self, &lost, event);
                });
                return;
            }
            // The app went away with this canvas.
            let session = lost.sessions().into_iter().find(|(_, open)| Some(open) == canvas.as_ref()).map(|(session, _)| session);
            self.end(match (result, session) {
                (Err(error), Some(session)) if error.is::<Lost>() => Ok(json!({ "status": "session_closed", "session_id": session, "reason": "server_error" })),
                (result, _) => result,
            });
        });
        stop.set(move || canceller.cancel(call));
        call
    }
}

/// Runs until the input ends, and then tells the app that the agent is gone.
pub fn run(store: Store, mut input: impl BufRead, output: impl Write + Send + 'static) -> io::Result<()> {
    let server = Arc::new(Server { store, output: Mutex::new(Box::new(output)), agent: Mutex::new(name_of(&Value::Null)), app: Mutex::default(), running: Mutex::default(), has_images: AtomicBool::new(false), drawing: Mutex::default(), pictures: Pictures::new() });
    server.check_images();
    server.clone().follow_settings();
    let mut line = vec![];
    loop {
        line.clear();
        input.by_ref().take(LINE).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            break;
        }
        // This ignores what is no message.
        if let Ok(message) = serde_json::from_slice::<Value>(&line)
            && message["jsonrpc"] == "2.0"
        {
            server.receive(&message);
        }
    }
    if let Some(app) = server.app.lock().unwrap().take() {
        app.leave();
    }
    server.pictures.forget_all();
    Ok(())
}

impl Server {
    fn write(&self, message: &Value) {
        let mut output = self.output.lock().unwrap();
        // An agent that has closed its end gets no answer, and the input ends soon.
        let _ = writeln!(output, "{message}").and_then(|()| output.flush());
    }

    fn reply(&self, id: &Value, result: Value) {
        self.write(&json!({ "result": result, "jsonrpc": "2.0", "id": id }));
    }

    fn refuse(&self, id: &Value, code: i32, message: &str) {
        self.write(&json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    fn receive(self: &Arc<Self>, message: &Value) {
        let Some(method) = message["method"].as_str() else { return };
        let Some(id) = message.get("id").filter(|id| id.is_string() || id.is_number()) else {
            if method == "notifications/cancelled" {
                let call = self.running.lock().unwrap().remove(&message["params"]["requestId"].to_string());
                call.iter().for_each(Stop::stop);
            }
            return;
        };
        let params = &message["params"];
        let has_images = self.has_images.load(Ordering::SeqCst);
        match method {
            "ping" => self.reply(id, json!({})),
            "tools/list" => self.reply(id, json!({ "tools": tools::for_agent(has_images) })),
            "initialize" => match schema::check_params(message, &[("protocolVersion", "string", true), ("capabilities", "object", true), ("clientInfo", "object", true)]) {
                Ok(()) => {
                    *self.agent.lock().unwrap() = name_of(&params["clientInfo"]);
                    self.reply(id, initialize(params));
                }
                Err(problem) => self.refuse(id, -32603, &problem),
            },
            "tools/call" => match schema::check_params(message, &[("name", "string", true), ("arguments", "record", false)]) {
                Ok(()) => self.call(id, params, has_images),
                Err(problem) => self.refuse(id, -32603, &problem),
            },
            _ => self.refuse(id, -32601, "Method not found"),
        }
    }

    fn call(self: &Arc<Self>, id: &Value, params: &Value, has_images: bool) {
        let name = params["name"].as_str().unwrap_or_default();
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let checked = match tools::check(name, &args) {
            Some(_) if name == "generate_image" && !has_images => Err(Refusal::new("forbidden", "The person has not turned AI images on.")),
            Some(checked) => checked,
            None => Err(Refusal::new("invalid_action", format!("There is no tool {name}."))),
        };
        if let Err(refusal) = checked {
            return self.reply(id, failed(refusal.write().to_string()));
        }
        let args = &args;
        let stop = Stop::default();
        self.running.lock().unwrap().insert(id.to_string(), stop.clone());
        let is_waiting = name == "next_question";
        let progress = is_waiting.then(|| self.report_progress(&params["_meta"]["progressToken"])).flatten();
        let call = Call { server: self.clone(), id: id.clone(), name: name.to_string(), stop, files: None, _progress: progress };
        match name {
            "library" => self.list(call, args),
            "read" | "search" | "asset" => self.look(call, name, args),
            "change" | "compact" => self.change(call, &tools::as_change(name, args)),
            "app" => match self.app() {
                Some(app) => {
                    call.forward(&app, "app", &json!({ "sent": args, "by": *self.agent.lock().unwrap() }));
                }
                None => call.end(Ok(Refusal::new("session_closed", "Commonplace does not run. Call open_canvas first.").write())),
            },
            "answer" => open::answer(call, args, &self.agent.lock().unwrap().clone()),
            "open_canvas" => open::open(call, args),
            "next_question" => self.next(call, args),
            _ => draw::draw(call, args.clone()),
        }
    }

    /// Offers the tool that draws only while the person wants it and Codex can do it. Returns whether that changed.
    fn check_images(&self) -> bool {
        let has_images = crate::settings::draws_images(&self.store) && draw::is_ready(&self.store);
        self.has_images.swap(has_images, Ordering::SeqCst) != has_images
    }

    /// Looks now and then whether the person has changed the settings.
    fn follow_settings(self: Arc<Self>) {
        let changed_at = move |server: &Server| server.store.folder().join("preferences.json").metadata().and_then(|file| file.modified()).ok();
        std::thread::spawn(move || {
            let mut known = changed_at(&self);
            loop {
                std::thread::sleep(SETTINGS);
                let now = changed_at(&self);
                if std::mem::replace(&mut known, now) != now && self.check_images() {
                    self.write(&json!({ "method": "notifications/tools/list_changed", "jsonrpc": "2.0" }));
                }
            }
        });
    }

    /// Tells the agent now and then that a call still waits, if it wants to know.
    fn report_progress(self: &Arc<Self>, token: &Value) -> Option<mpsc::Sender<()>> {
        if !token.is_string() && !token.is_number() {
            return None;
        }
        let configured = std::env::var("COMMONPLACE_PROGRESS_INTERVAL_MS").ok().and_then(|text| text.parse().ok()).filter(|time| *time > 0);
        let pause = configured.map_or(PROGRESS, Duration::from_millis);
        let (sender, ended) = mpsc::channel();
        let (server, token) = (self.clone(), token.clone());
        std::thread::spawn(move || {
            let mut progress = 0;
            while ended.recv_timeout(pause) == Err(mpsc::RecvTimeoutError::Timeout) {
                progress += 1;
                let params = json!({ "progressToken": token, "progress": progress, "message": "Waiting for canvas activity." });
                server.write(&json!({ "method": "notifications/progress", "params": params, "jsonrpc": "2.0" }));
            }
        });
        Some(sender)
    }

    /// The running app, if there is one.
    fn app(&self) -> Option<Arc<App>> {
        let mut app = self.app.lock().unwrap();
        if app.as_ref().is_none_or(|app| app.is_lost()) {
            *app = App::connect(&self.store).ok();
            app.iter().cloned().for_each(gauge::watch);
        }
        app.clone()
    }

    /// Lets the app do something with a canvas that it has open, or else does it with the file.
    /// First comes the turn, and then the question who has the canvas. Otherwise the app could open it in between.
    fn open_or_saved(self: &Arc<Self>, call: Call, name: &str, args: &Value, saved: impl FnOnce(&Store, &Value) -> Result<Value> + Send + 'static) {
        let turn = match self.store.wait_for_turn() {
            Ok(turn) => turn,
            Err(error) => return call.end(Err(error)),
        };
        let Some(app) = self.app() else { return call.end(saved(&self.store, args)) };
        let own_args = args.clone();
        app.call(name, args, move |result| {
            let is_open = !matches!(&result, Ok(value) if value["is_open"] == false) && !matches!(&result, Err(error) if error.is::<Lost>());
            let result = if is_open { result } else { saved(&call.server.store, &own_args) };
            drop(turn);
            call.end(result);
        });
    }

    fn list(&self, call: Call, args: &Value) {
        let Some(app) = self.app() else { return call.end(Ok(stored::list(&self.store, args, &[], None))) };
        let args = args.clone();
        app.call("open_ids", &Value::Null, move |result| {
            let store = &call.server.store;
            let result = match result {
                Ok(ids) => serde_json::from_value(ids).map(|ids: Vec<String>| stored::list(&store.keeping(ids.clone()), &args, &ids, None)).map_err(Into::into),
                Err(error) if error.is::<Lost>() => Ok(stored::list(store, &args, &[], None)),
                Err(error) => Err(error),
            };
            call.end(result);
        });
    }

    fn look(self: &Arc<Self>, call: Call, name: &str, args: &Value) {
        let own_name = name.to_string();
        self.open_or_saved(call, name, args, move |store, args| Ok(stored::look(store, &own_name, args)));
    }

    /// Waits for the next question, or as long as the agent wants.
    fn next(&self, call: Call, args: &Value) {
        let Some(app) = self.app() else { return call.end(Ok(Refusal::new("session_closed", "Commonplace does not run. Call open_canvas first.").write())) };
        let number = call.forward(&app, "next", args);
        if let Some(seconds) = args["seconds"].as_u64() {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(seconds));
                app.expire(number);
            });
        }
    }

    /// Changes a canvas. The agent cannot say who it is, because that decides what it may change.
    fn change(self: &Arc<Self>, call: Call, args: &Value) {
        let files = match open::new_files(&self.store, args) {
            Ok(files) => files,
            Err(error) => return call.end(Ok(Refusal::new("invalid_action", format!("{error}.")).write())),
        };
        // The files must be there before the text that shows them.
        if let Err(error) = files.add(&self.store) {
            return call.end(Err(error));
        }
        let args = json!({ "sent": args, "by": *self.agent.lock().unwrap() });
        let call = Call { files: Some(files), ..call };
        self.open_or_saved(call, "change", &args, stored::change);
    }
}

/// An agent as the person knows it.
fn name_of(client: &Value) -> String {
    match client["name"].as_str().unwrap_or_default().trim() {
        "" => "An agent".into(),
        "claude-code" => "Claude Code".into(),
        name if name.starts_with("codex") => "Codex".into(),
        name => name.chars().filter(|letter| !letter.is_control()).take(40).collect(),
    }
}

fn initialize(params: &Value) -> Value {
    let wanted = params["protocolVersion"].as_str().unwrap_or_default();
    let known = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05", "2024-10-07"];
    let version = known.iter().find(|version| **version == wanted).unwrap_or(&known[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": true } },
        "serverInfo": { "name": "commonplace", "version": env!("CARGO_PKG_VERSION") },
        "instructions": schema::INSTRUCTIONS,
    })
}

/// Checks a web address among the arguments.
fn check_base_url(args: &Value) -> Result<()> {
    let Some(address) = args["base_url"].as_str() else { return Ok(()) };
    let url = url::Url::parse(address).ok().filter(|url| matches!(url.scheme(), "http" | "https"));
    let Some(url) = url else { anyhow::bail!("base_url must be an absolute http: or https: URL") };
    ensure!(url.username().is_empty() && url.password().is_none(), "base_url must not include credentials");
    Ok(())
}

#[test]
fn a_repeated_change_finishes_the_save_before_reporting_success() {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(&path, include_bytes!("../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let canvas = store.open_file(&path).unwrap();
    let args = add(&canvas.id, &canvas.revision(), "learn", "A rocky planet.");
    let away = store.folder().join(".Trash/river.canvas");
    std::fs::create_dir(away.parent().unwrap()).unwrap();
    std::fs::rename(&path, &away).unwrap();
    assert!(stored::change(&store, &args).is_err());
    assert!(stored::change(&store, &args).is_err());
    std::fs::rename(&away, &path).unwrap();
    assert_eq!(stored::change(&store, &args).unwrap()["duplicate"], true);
    assert!(store.is_safe(&canvas.id));
    assert_eq!(std::fs::read_to_string(path).unwrap().matches("A rocky planet.").count(), 1);
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn searching_by_title_finds_the_replacement_and_forgets_the_old_title() {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(
        &path,
        include_bytes!("../../tests/fixtures/corpus/01-empty-root.canvas"),
    )
    .unwrap();
    let canvas = store.open_file(&path).unwrap();
    store.tidy();
    std::fs::write(
        &path,
        include_str!("../../tests/fixtures/corpus/05-deep-lineage.canvas").replace("corpus-deep", "corpus-empty"),
    )
    .unwrap();
    assert_eq!(
        stored::list(&store, &json!({"query":"Empty root"}), &[], None)["total"],
        0
    );
    assert_eq!(
        stored::list(&store, &json!({"query":"Deep lineage"}), &[], None)["rows"][0]["canvas"],
        canvas.id
    );
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[cfg(test)]
fn add(canvas: &str, revision: &str, operation: &str, text: &str) -> Value {
    json!({ "sent": { "canvas": canvas, "revision": revision, "operation_id": operation, "actions": [{ "op": "add", "text": text }] }, "by": "Claude Code" })
}

/// Reads and changes a canvas as one step, as an agent does that reads again after a conflict.
#[cfg(test)]
fn change_in_turn(store: &Store, canvas: &str, agent: usize) -> Value {
    let _turn = store.wait_for_turn().unwrap();
    let revision = stored::look(store, "read", &json!({ "canvas": canvas }))["revision"].as_str().unwrap().to_string();
    stored::change(store, &add(canvas, &revision, &format!("o{agent}"), &format!("Card {agent}"))).unwrap()
}

#[test]
fn agents_that_add_at_the_same_time_keep_the_cards_of_each_other() {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(&path, include_bytes!("../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let canvas = store.open_file(&path).unwrap();
    std::thread::scope(|scope| {
        for agent in 0..8 {
            // Each agent has a process of its own.
            let (store, id) = (Store::at(store.folder().to_owned()), canvas.id.clone());
            scope.spawn(move || change_in_turn(&store, &id, agent));
        }
    });
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!((0..8).all(|agent| saved.contains(&format!("Card {agent}"))));
    std::fs::remove_dir_all(store.folder()).unwrap();
}
