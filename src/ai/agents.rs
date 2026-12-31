//! Claude Code and Codex, the command-line tools, with the sign-in the person already has. They get no files and no memory, and no
//! tools but the ones that this app gives them.

use super::{
    Failure, Kind,
    openai::Model,
    title::TitleReader,
    tools::{ALLOW_WEB, SERVER, Tools, USE_WEB, Web},
};
use crate::book::ids;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Agent {
    Claude,
    Codex,
}

/// How long a tool may take to start, and to write a whole answer.
const START: Duration = Duration::from_secs(20);
const WHOLE: Duration = Duration::from_secs(300);
/// The longest JSON value a tool may print.
const LONGEST: u64 = 16 * 1024 * 1024;

impl Agent {
    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "Claude Code",
            Agent::Codex => "Codex",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
        }
    }

    pub fn install_command(self) -> &'static str {
        match self {
            Agent::Claude => "npm install -g @anthropic-ai/claude-code",
            Agent::Codex => "npm install -g @openai/codex",
        }
    }

    pub fn login_command(self) -> &'static str {
        match self {
            Agent::Claude => "claude /login",
            Agent::Codex => "codex login",
        }
    }

    fn failure(self, detail: &str) -> Failure {
        let detail = detail.to_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| detail.contains(word));
        if has(&["not logged in", "authenticat", "bearer token", "run /login", "401", "unauthorized", "unauthorised", "api key"]) {
            return self.signed_out();
        }
        if detail.contains("model") && has(&["not exist", "not found", "unknown", "access", "unsupported", "selected model"]) {
            return Failure::new(Kind::Model, format!("{} could not use that model. Refresh models and try again.", self.name()));
        }
        Failure::new(Kind::Provider, format!("{} could not finish the answer. Try again.", self.name()))
    }

    fn signed_out(self) -> Failure {
        Failure::new(Kind::SignedOut, format!("{} is signed out. Run `{}` and try again.", self.name(), self.login_command()))
    }
}

/// The folders people install these tools in. An app that Finder starts does not get the PATH of the terminal.
fn folders() -> Vec<PathBuf> {
    let home = std::env::home_dir().unwrap_or_default();
    let known = [home.join(".local/bin"), "/opt/homebrew/bin".into(), "/usr/local/bin".into(), "/usr/bin".into(), "/bin".into()];
    let inherited = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect::<Vec<_>>()).unwrap_or_default();
    // Tests put their stand-ins first.
    let tests = std::env::var_os("COMMONPLACE_AGENT_DIR").map(PathBuf::from);
    tests.into_iter().chain(known).chain(inherited).collect()
}

pub(crate) fn find(agent: Agent) -> Result<PathBuf, Failure> {
    let is_command = |path: &PathBuf| path.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    let found = folders().into_iter().map(|folder| folder.join(agent.command())).find(is_command);
    found.ok_or_else(|| Failure::new(Kind::Missing, format!("{} is not installed. Run `{}`.", agent.name(), agent.install_command())))
}

/// A private folder that disappears with this value.
struct Private(PathBuf);

impl Private {
    fn new() -> std::io::Result<Private> {
        let path = std::env::temp_dir().join(format!("commonplace-turn-{}", ids::short()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Private(path))
    }
}

impl Drop for Private {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A running tool. It ends when this is dropped.
struct Running {
    child: Arc<Mutex<Child>>,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
}

/// Ends a tool from any thread.
#[derive(Clone)]
pub struct Cancel(Arc<Mutex<Child>>);

impl Cancel {
    pub fn cancel(&self) {
        end(&self.0);
    }
}

fn end(child: &Arc<Mutex<Child>>) {
    let is_running = |child: &Arc<Mutex<Child>>| matches!(child.lock().expect("no thread panics with it").try_wait(), Ok(None));
    if !is_running(child) {
        return;
    }
    let id = child.lock().expect("no thread panics with it").id() as i32;
    // SAFETY: The process has not been waited for, so its number cannot belong to another process.
    unsafe { libc::kill(id, libc::SIGTERM) };
    let child = child.clone();
    std::thread::spawn(move || {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(50));
            if !is_running(&child) {
                return;
            }
        }
        let _ = child.lock().expect("no thread panics with it").kill();
    });
}

/// Takes other accounts away from a tool. An API key in the environment would be used instead of the sign-in, and cost money.
pub(crate) fn forget_keys(command: &mut Command) {
    for name in ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN", "CLAUDE_CONFIG_DIR", "CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT"] {
        command.env_remove(name);
    }
}

fn start(agent: Agent, arguments: &[&str], folder: &Path, environment: &[(&str, &Path)]) -> Result<Running, Failure> {
    let path = std::env::join_paths(folders()).unwrap_or_default();
    let mut command = Command::new(find(agent)?);
    command.args(arguments).current_dir(folder).env("PATH", path).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    forget_keys(&mut command);
    // The app leaves out the settings of the person, and with them a choice to send no usage statistics and error reports.
    if agent == Agent::Claude {
        command.envs([("DISABLE_TELEMETRY", "1"), ("DISABLE_ERROR_REPORTING", "1")]);
    }
    command.envs(environment.iter().copied());
    let mut child = command.spawn().map_err(|_| Failure::new(Kind::Missing, format!("Could not start {}.", agent.name())))?;
    let input = child.stdin.take();
    let output = child.stdout.take().expect("the output is piped");
    let (sender, lines) = mpsc::channel();
    std::thread::spawn(move || read_values(output, &sender));
    Ok(Running { child: Arc::new(Mutex::new(child)), input, lines })
}

/// Sends each JSON value the tool prints. A value may go on over several lines.
pub(super) fn read_values(output: impl Read, sender: &mpsc::Sender<Value>) {
    let mut output = BufReader::new(output);
    let mut text = vec![];
    loop {
        let length = output.by_ref().take(LONGEST - text.len() as u64).read_until(b'\n', &mut text).unwrap_or(0);
        if length == 0 || (text.len() as u64 == LONGEST && text.last() != Some(&b'\n')) {
            return;
        }
        match serde_json::from_slice(&text) {
            Ok(value) => {
                if sender.send(value).is_err() {
                    return;
                }
                text.clear();
            }
            // The value goes on in the next line.
            Err(error) if error.is_eof() => {}
            // The tools may print a line that is not JSON. It says nothing to the app.
            Err(_) => text.clear(),
        }
    }
}

impl Running {
    /// What the tool says next, until the time for the answer is over. The time in which the person decides about the web does not count.
    fn next(&self, end: Instant, web: Option<&Web>) -> Option<Value> {
        loop {
            let left = (end + web.map_or(Duration::ZERO, Web::waited)).saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(value) => return Some(value),
                Err(mpsc::RecvTimeoutError::Timeout) if !left.is_zero() => {}
                Err(_) => return None,
            }
        }
    }

    fn send(&mut self, value: &Value) -> Result<(), Failure> {
        let failed = |_| Failure::new(Kind::Provider, "Could not send the request to the tool.");
        let input = self.input.as_mut().expect("the input is open");
        writeln!(input, "{value}").and_then(|()| input.flush()).map_err(failed)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        end(&self.child);
    }
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// What the tools get: the instructions, the conversation as text, and the pictures as addresses with their data.
fn split(messages: &Value) -> (String, String, Vec<String>) {
    let messages = messages.as_array().map(Vec::as_slice).unwrap_or_default();
    let system = messages.iter().filter(|message| message["role"] == "system").map(|message| text_of(&message["content"])).collect::<Vec<_>>().join("\n\n");
    let turns = messages.iter().filter(|message| message["role"] != "system").map(|message| {
        let role = if message["role"] == "assistant" { "assistant" } else { "user" };
        format!("<{role}>{}</{role}>", text_of(&message["content"]))
    });
    let transcript = format!("Conversation transcript:\n{}", turns.collect::<Vec<_>>().join("\n"));
    let parts = messages.iter().filter_map(|message| message["content"].as_array()).flatten();
    let images = parts.filter_map(|part| part["image_url"]["url"].as_str()).filter(|address| address.starts_with("data:image/")).map(str::to_string).collect();
    (system, transcript, images)
}

/// What a tool is asked, and with what.
#[derive(Clone, Copy)]
pub struct Turn<'a> {
    pub model: &'a str,
    pub reasoning: &'a str,
    pub messages: &'a Value,
    /// Where Codex keeps the settings that this app gives it.
    pub home: &'a Path,
    pub tools: Option<&'a Tools>,
}

pub fn stream(agent: Agent, turn: Turn, started: impl FnOnce(Cancel), text: impl FnMut(&str)) -> Result<String, Failure> {
    let folder = Private::new().map_err(|error| Failure::new(Kind::Provider, error.to_string()))?;
    match agent {
        Agent::Claude => ask_claude(turn, &folder.0, started, text),
        Agent::Codex => ask_codex(turn, &folder.0, started, text),
    }
}

/// What Claude Code brings itself to look at the web.
const CLAUDE_WEB: &str = "WebSearch,WebFetch";
/// Claude Code reads the documentation of well-known projects without a question. This rule makes it ask for every page.
const ASK_FOR_PAGES: &str = r#"{"permissions":{"ask":["WebFetch"]}}"#;
const NO_SERVERS: &str = r#"{"mcpServers":{}}"#;

fn ask_claude(turn: Turn, folder: &Path, started: impl FnOnce(Cancel), mut text: impl FnMut(&str)) -> Result<String, Failure> {
    let Turn { model, reasoning, messages, tools, .. } = turn;
    let (system, transcript, images) = split(messages);
    let effort = if reasoning.is_empty() { "medium" } else { reasoning };
    // The socket closes when the answer ends, however it ends.
    let served = tools.map(|tools| tools.serve(folder)).transpose().map_err(|error| Failure::new(Kind::Provider, error.to_string()))?;
    let servers = served.as_ref().map_or_else(|| NO_SERVERS.to_string(), |served| served.config.to_string());
    let web = tools.and_then(|tools| tools.web.as_ref());
    let own = web.map_or("", |_| CLAUDE_WEB);
    let (allowed, allow_web) = (format!("mcp__{SERVER}"), format!("mcp__{SERVER}__{ALLOW_WEB}"));
    #[rustfmt::skip]
    let mut arguments = vec![
        "-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--model", model, "--effort", effort,
        "--system-prompt", &system, "--tools", own, "--disable-slash-commands", "--no-session-persistence", "--strict-mcp-config", "--mcp-config", &servers,
    ];
    // Safe mode also leaves out servers from the command line, so with tools the settings of the person are left out by name.
    match tools {
        Some(_) => arguments.extend(["--setting-sources", "", "--allowedTools", &allowed]),
        None => arguments.push("--safe-mode"),
    }
    if !own.is_empty() {
        // Everything that is not allowed yet, which is only the web, goes to the app first. Without a mode, some versions start in one
        // in which a model decides instead of the person.
        arguments.extend(["--permission-mode", "default", "--settings", ASK_FOR_PAGES, "--permission-prompt-tool", &allow_web]);
    }
    let mut running = start(Agent::Claude, &arguments, folder, &[])?;
    started(Cancel(running.child.clone()));
    let mut content = vec![json!({ "type": "text", "text": transcript })];
    for image in images {
        let (kind, data) = image.trim_start_matches("data:").split_once(";base64,").ok_or_else(|| Failure::new(Kind::Provider, "The picture could not be read."))?;
        content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }));
    }
    running.send(&json!({ "type": "user", "message": { "role": "user", "content": content } }))?;
    running.input = None; // The question is complete.

    let mut end = Instant::now() + START;
    let whole = Instant::now() + WHOLE;
    let mut answered_by = model.to_owned();
    let (mut has_text, mut is_next) = (false, false);
    while let Some(event) = running.next(end, web) {
        end = whole;
        if let Some(name) = event["event"]["message"]["model"].as_str().or(event["message"]["model"].as_str()).filter(|name| !name.is_empty()) {
            answered_by = name.to_owned();
        }
        match event["type"].as_str() {
            Some("system") if event["subtype"] == "init" => {
                if let Some(name) = event["model"].as_str().filter(|name| !name.is_empty()) {
                    answered_by = name.to_owned();
                }
                let names = |list: &str, name: &str| event[list].as_array().into_iter().flatten().map(|one| one.as_str().or(one[name].as_str()).unwrap_or_default().to_string()).collect::<Vec<_>>();
                let is_known = |name: &String| tools.is_some() && (name.starts_with(&format!("mcp__{SERVER}__")) || own.split(',').any(|known| known == name));
                if !names("tools", "name").iter().all(is_known) || names("mcp_servers", "name").iter().any(|name| tools.is_none() || name != SERVER) {
                    return Err(Failure::new(Kind::Provider, "Claude Code started with unexpected tools. The question was not sent."));
                }
                if tools.is_some() && names("mcp_servers", "status") != ["connected"] {
                    return Err(Failure::new(Kind::Provider, "Claude Code couldn't connect to the tools in Commonplace."));
                }
            }
            // What it writes after it has used a tool is a paragraph of its own.
            Some("stream_event") if event["event"]["type"] == "message_start" && has_text => is_next = true,
            Some("stream_event") if event["event"]["delta"]["type"] == "text_delta" => {
                if let Some(part) = event["event"]["delta"]["text"].as_str() {
                    if std::mem::take(&mut is_next) {
                        text("\n\n");
                    }
                    has_text = true;
                    text(part);
                }
            }
            Some("result") => {
                let result = event["result"].as_str().unwrap_or_default();
                if event["is_error"] != false {
                    return Err(Agent::Claude.failure(&format!("{result} {}", event["api_error_status"])));
                }
                if !has_text {
                    text(result);
                }
                return Ok(answered_by);
            }
            _ => {}
        }
    }
    Err(Failure::new(Kind::Provider, if end != whole { "Claude Code did not start in time." } else { "Claude Code stopped before finishing the answer." }))
}

/// A conversation with `codex app-server`: requests with a number, their results, and events in between.
struct Server {
    running: Running,
    next: u64,
}

impl Server {
    /// Codex gets settings of its own, without skills, servers or tools, and only the sign-in of the person.
    fn start(folder: &Path, home: &Path, started: impl FnOnce(Cancel)) -> Result<(Server, Value), Failure> {
        prepare_home(home).map_err(|error| Failure::new(Kind::Provider, format!("Codex could not be prepared. {error}")))?;
        let running = start(Agent::Codex, &["app-server", "--listen", "stdio://"], folder, &[("CODEX_HOME", home)])?;
        started(Cancel(running.child.clone()));
        let mut server = Server { running, next: 1 };
        let client = json!({ "name": "commonplace", "title": "Commonplace", "version": env!("CARGO_PKG_VERSION") });
        server.request("initialize", json!({ "clientInfo": client, "capabilities": { "experimentalApi": true } }))?;
        server.running.send(&json!({ "method": "initialized", "params": {} }))?;
        let modes = server.request("collaborationMode/list", json!({}))?;
        let account = server.request("account/read", json!({}))?;
        if account["account"].is_null() {
            return Err(Agent::Codex.signed_out());
        }
        let mode = default_mode(&modes).ok_or_else(|| Failure::new(Kind::Provider, "Codex does not expose Default mode."))?;
        Ok((server, mode))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, Failure> {
        let id = self.next;
        self.next += 1;
        self.running.send(&json!({ "method": method, "id": id, "params": params }))?;
        while let Ok(mut message) = self.running.lines.recv_timeout(START) {
            if message["id"] != id {
                continue;
            }
            if !message["error"].is_null() {
                return Err(Agent::Codex.failure(message["error"]["message"].as_str().unwrap_or_default()));
            }
            return Ok(message["result"].take());
        }
        Err(Failure::new(Kind::Provider, "Codex did not respond in time."))
    }
}

fn default_mode(value: &Value) -> Option<Value> {
    if value["mode"].as_str().is_some_and(|mode| mode.eq_ignore_ascii_case("default")) {
        return Some(value["mode"].clone());
    }
    match value {
        Value::Array(items) => items.iter().find_map(default_mode),
        Value::Object(fields) => fields.values().find_map(default_mode),
        _ => None,
    }
}

const CODEX_SETTINGS: &str = r#"sandbox_mode = "read-only"
approval_policy = "never"
web_search = "disabled"

[analytics]
enabled = false

[history]
persistence = "none"

[features]
multi_agent = false

[skills]
include_instructions = false

[skills.bundled]
enabled = false

[tools.experimental_request_user_input]
enabled = false

[orchestrator.skills]
enabled = false

[orchestrator.mcp]
enabled = false
"#;

pub(crate) fn prepare_home(home: &Path) -> std::io::Result<()> {
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(home)?;
    std::fs::write(home.join("config.toml"), CODEX_SETTINGS)?;
    let (link, sign_in) = (home.join("auth.json"), std::env::home_dir().unwrap_or_default().join(".codex/auth.json"));
    if std::fs::read_link(&link).ok().as_ref() != Some(&sign_in) {
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(sign_in, link)?;
    }
    Ok(())
}

fn ask_codex(turn: Turn, folder: &Path, started: impl FnOnce(Cancel), mut text: impl FnMut(&str)) -> Result<String, Failure> {
    let Turn { model, reasoning, messages, home, tools } = turn;
    let (system, transcript, images) = split(messages);
    if !images.is_empty() && codex_models(folder, home)?.iter().any(|known| known.id == model && known.sees == Some(false)) {
        return Err(Failure::new(Kind::NoImages, "Codex cannot use this image with the selected model."));
    }
    let (mut server, mode) = Server::start(folder, home, started)?;
    let (mut said, mut done) = (String::new(), vec![]);
    // Codex learns only at the start of a thread whether it can search the web. Once the person allows it, the answer goes on in a new one.
    loop {
        let mut before = if said.is_empty() { String::new() } else { format!("\n<assistant>{said}</assistant>") };
        if !done.is_empty() {
            before += &format!("\n<tools>These calls have already run for this answer. What they did is done, so never repeat one that worked.\n{}</tools>", done.join("\n"));
        }
        let mut input = vec![json!({ "type": "text", "text": transcript.clone() + &before })];
        input.extend(images.iter().map(|image| json!({ "type": "image", "url": image, "detail": "auto" })));
        let thread = Thread { model, reasoning, system: &system, input, folder, mode: &mode, tools };
        let mut is_first = !said.is_empty();
        // Every thread is told to start with a title, but the answer has only one.
        let mut title = is_first.then(|| TitleReader::new(""));
        let mut write = |part: &str| {
            if part.is_empty() {
                return;
            }
            for part in std::mem::take(&mut is_first).then_some("\n\n").into_iter().chain([part]) {
                said += part;
                text(part);
            }
        };
        let answered_by = server.answer(thread, &mut done, &mut |part: &str| match &mut title {
            Some(title) => write(&title.push(part)),
            None => write(part),
        })?;
        if let Some(title) = &mut title {
            write(title.finish().trim_end());
        }
        if let Some(answered_by) = answered_by {
            return Ok(answered_by);
        }
    }
}

/// What Codex needs for one thread.
struct Thread<'a> {
    model: &'a str,
    reasoning: &'a str,
    system: &'a str,
    input: Vec<Value>,
    folder: &'a Path,
    mode: &'a Value,
    tools: Option<&'a Tools>,
}

impl Server {
    /// Asks in a new thread and returns the model that answered, or nothing when the question needs a thread with the web. `done` gets the
    /// calls that have run, for the next thread.
    fn answer(&mut self, thread: Thread, done: &mut Vec<String>, text: &mut impl FnMut(&str)) -> Result<Option<String>, Failure> {
        let Thread { model, reasoning, system, input, folder, mode, tools } = thread;
        let web = tools.and_then(|tools| tools.web.as_ref());
        let has_web = web.is_some_and(Web::is_open);
        #[rustfmt::skip]
        let thread = self.request("thread/start", json!({
            "model": model, "cwd": folder, "approvalPolicy": "never", "sandbox": "read-only", "ephemeral": true, "developerInstructions": system,
            "environments": [], "dynamicTools": tools.map_or_else(|| json!([]), Tools::dynamic), "selectedCapabilityRoots": [],
            "config": { "web_search": if has_web { "live" } else { "disabled" } },
        }))?;
        let mut answered_by = thread["model"].as_str().unwrap_or(model).to_owned();
        let thread = thread["thread"]["id"].as_str().ok_or_else(|| Failure::new(Kind::Provider, "Codex could not start the answer."))?.to_string();
        let effort = if reasoning.is_empty() { Value::Null } else { reasoning.into() };
        #[rustfmt::skip]
        let request = json!({
            "threadId": thread, "input": input, "cwd": folder, "environments": [], "approvalPolicy": "never",
            "sandboxPolicy": { "type": "readOnly", "networkAccess": false }, "model": model, "effort": effort, "summary": "none",
            "collaborationMode": { "mode": mode, "settings": { "model": model, "reasoning_effort": effort, "developer_instructions": system } },
        });
        let id = self.next;
        self.running.send(&json!({ "method": "turn/start", "id": id, "params": request }))?;

        let end = Instant::now() + WHOLE;
        let (mut streamed, mut is_next) = (String::new(), false);
        while let Some(message) = self.running.next(end, web) {
            if message["id"] == id && !message["error"].is_null() {
                return Err(Agent::Codex.failure(message["error"]["message"].as_str().unwrap_or_default()));
            }
            let params = &message["params"];
            if params["threadId"] != thread.as_str() {
                continue;
            }
            // Codex asks this app to do something, and waits.
            if let Some(call) = message.get("id").filter(|_| message["method"].is_string()) {
                let reply = match tools.filter(|_| message["method"] == "item/tool/call") {
                    Some(tools) => {
                        let name = params["tool"].as_str().unwrap_or_default();
                        let value = tools.call(name, &params["arguments"]);
                        if name != USE_WEB {
                            done.push(format!("{name} {} returned {value}", params["arguments"]));
                        }
                        json!({ "id": call, "result": { "success": !value["error"].is_string(), "contentItems": [{ "type": "inputText", "text": value.to_string() }] } })
                    }
                    None => json!({ "id": call, "error": { "code": -32601, "message": "Unsupported" } }),
                };
                self.running.send(&reply)?;
                if !has_web && params["tool"] == USE_WEB && web.is_some_and(Web::is_open) {
                    self.request("turn/interrupt", json!({ "threadId": thread, "turnId": params["turnId"] }))?;
                    return Ok(None);
                }
                continue;
            }
            match message["method"].as_str() {
                Some("model/rerouted") => {
                    if let Some(name) = params["toModel"].as_str() {
                        answered_by = name.to_owned();
                    }
                }
                Some("item/agentMessage/delta") => {
                    if let Some(part) = params["delta"].as_str() {
                        if std::mem::take(&mut is_next) {
                            text("\n\n");
                        }
                        streamed += part;
                        text(part);
                    }
                }
                Some("item/completed") if params["item"]["type"] == "agentMessage" => {
                    // The whole text may have an end that was never streamed.
                    if let Some(rest) = params["item"]["text"].as_str().and_then(|whole| whole.strip_prefix(streamed.as_str())).filter(|rest| !rest.is_empty()) {
                        if std::mem::take(&mut is_next) {
                            text("\n\n");
                        }
                        streamed += rest;
                        text(rest);
                    }
                    // The next message starts from nothing.
                    is_next |= !std::mem::take(&mut streamed).is_empty();
                }
                Some("turn/completed") => {
                    let turn = &params["turn"];
                    if turn["status"] == "completed" && turn["error"].is_null() {
                        return Ok(Some(answered_by));
                    }
                    return Err(Agent::Codex.failure(turn["error"]["message"].as_str().unwrap_or_default()));
                }
                _ => {}
            }
        }
        Err(Failure::new(Kind::Provider, "Codex stopped unexpectedly."))
    }
}

/// Checks that a tool is installed and signed in, and lists its models. It asks no question, so it uses nothing of a plan.
pub fn models(agent: Agent, home: &Path) -> Result<Vec<Model>, Failure> {
    let folder = Private::new().map_err(|error| Failure::new(Kind::Provider, error.to_string()))?;
    match agent {
        Agent::Claude => claude_models(&folder.0),
        Agent::Codex => codex_models(&folder.0, home),
    }
}

fn claude_models(folder: &Path) -> Result<Vec<Model>, Failure> {
    let last = |arguments: &[&str]| {
        let mut running = start(Agent::Claude, arguments, folder, &[])?;
        running.input = None;
        let mut last = Value::Null;
        while let Ok(line) = running.lines.recv_timeout(START) {
            last = line;
        }
        Ok::<Value, Failure>(last)
    };
    if last(&["auth", "status"])?["loggedIn"] != true {
        return Err(Agent::Claude.signed_out());
    }
    let answer = last(&["-p", "/model", "--output-format", "json", "--tools", "", "--safe-mode", "--strict-mcp-config", "--mcp-config", NO_SERVERS])?;
    let text = answer["result"].as_str().unwrap_or_default();
    let names = text.split_once("Available:").map_or("", |(_, names)| names).split(',').map(str::trim);
    // `best` and `default` stand for another model of the list.
    let names = names.filter(|name| !name.is_empty() && !name.contains(char::is_whitespace) && !["best", "default"].contains(&name.to_lowercase().as_str()));
    let efforts = ["low", "medium", "high", "xhigh", "max"].map(str::to_string).to_vec();
    let models: Vec<Model> = names.map(|name| Model { id: name.to_string(), name: claude_name(name), sees: Some(true), acts: Some(true), reasoning: efforts.clone(), default_reasoning: "medium".into(), price: None }).collect();
    if models.is_empty() { Err(Failure::new(Kind::Provider, "Claude Code returned an empty model list.")) } else { Ok(models) }
}

/// `opus[1m]` is shown as `Opus · 1M context`.
fn claude_name(alias: &str) -> String {
    let base = alias.strip_suffix("[1m]").unwrap_or(alias);
    let capital = |word: &str| word.chars().next().map(|first| first.to_uppercase().collect::<String>() + &word[first.len_utf8()..]).unwrap_or_default();
    let name = base.split(['-', '_']).filter(|word| !word.is_empty()).map(capital).collect::<Vec<_>>().join(" ");
    if base == alias { name } else { format!("{name} · 1M context") }
}

fn codex_models(folder: &Path, home: &Path) -> Result<Vec<Model>, Failure> {
    let (mut server, _) = Server::start(folder, home, |_| {})?;
    let (mut models, mut cursor) = (vec![], Value::Null);
    loop {
        let mut params = json!({ "limit": 100, "includeHidden": false });
        if !cursor.is_null() {
            params["cursor"] = cursor;
        }
        let mut page = server.request("model/list", params)?;
        models.extend(page["data"].as_array().into_iter().flatten().filter(|model| model["hidden"] != true).filter_map(codex_model));
        cursor = page["nextCursor"].take();
        if cursor.as_str().is_none_or(str::is_empty) {
            break;
        }
    }
    if models.is_empty() { Err(Failure::new(Kind::Provider, "Codex returned an empty model list.")) } else { Ok(models) }
}

fn codex_model(model: &Value) -> Option<Model> {
    let id = model["model"].as_str()?.to_string();
    let efforts = model["supportedReasoningEfforts"].as_array().into_iter().flatten();
    let reasoning: Vec<String> = efforts.filter_map(|effort| effort.as_str().or(effort["reasoningEffort"].as_str())).map(str::to_string).collect();
    Some(Model {
        name: model["displayName"].as_str().or(model["name"].as_str()).unwrap_or(&id).to_string(),
        sees: Some(model["inputModalities"].as_array().is_some_and(|inputs| inputs.iter().any(|input| input == "image"))),
        acts: Some(true),
        default_reasoning: model["defaultReasoningEffort"].as_str().map(str::to_string).or(reasoning.first().cloned()).unwrap_or("medium".into()),
        reasoning,
        price: None,
        id,
    })
}
