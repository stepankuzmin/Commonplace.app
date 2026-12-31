//! What a model can do while it answers. The caller brings the tools, and this module brings them to each provider: as functions to a
//! server, as dynamic tools to Codex, and through a socket as an MCP server to Claude Code.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How often a model may use tools before it has to answer.
pub const MOST_ROUNDS: usize = 24;
/// The name of the server that Claude Code sees.
pub const SERVER: &str = "commonplace";
/// Asks for the web. A provider that searches by itself gets its own search only afterwards.
pub const USE_WEB: &str = "use_web";
/// Claude Code calls this before it goes to the web, and the model never sees it.
pub const ALLOW_WEB: &str = "allow_web";
/// How long Claude Code waits for a tool, in milliseconds. The person may be away, and without this it gives up after half an hour.
const A_DAY: u64 = 24 * 60 * 60 * 1000;

/// Runs a tool by its name.
type Run = Arc<dyn Fn(&str, &Value) -> Value + Send + Sync>;

#[derive(Clone)]
pub struct Tools {
    /// The definitions, as MCP describes them.
    pub list: Vec<Value>,
    /// Does what the model asks for and says what came of it. It may wait for the window.
    pub run: Run,
    /// The way to the web, if the model has one.
    pub web: Option<Web>,
}

/// What a model wants from the web, for the person who decides.
#[derive(Clone, Debug, PartialEq)]
pub enum Wish {
    Search(String),
    Page(String),
}

/// The way to the web for one answer. It opens when the person allows it, which they are asked the first time the model wants to go there.
#[derive(Clone)]
pub struct Web(Arc<Way>);

struct Way {
    /// Whether the person has allowed the web for every answer. They can take that back at any time.
    always: Arc<AtomicBool>,
    /// What the person has said about this answer.
    said: Mutex<Option<bool>>,
    /// Asks the person, and waits.
    ask: Box<dyn Fn(Wish) -> bool + Send + Sync>,
    /// How long the person has been asked in all, and since when they are asked now.
    waited: Mutex<(Duration, Option<Instant>)>,
}

impl Web {
    pub fn new(always: Arc<AtomicBool>, ask: impl Fn(Wish) -> bool + Send + Sync + 'static) -> Web {
        Web(Arc::new(Way { always, said: Mutex::default(), ask: Box::new(ask), waited: Mutex::default() }))
    }

    /// Whether the model may go to the web now, without a question.
    pub fn is_open(&self) -> bool {
        self.0.always.load(Ordering::SeqCst) || *self.0.said.lock().expect("no thread panics with it") == Some(true)
    }

    /// Whether the model may do this. The person is asked once for each answer.
    pub fn allows(&self, wish: Wish) -> bool {
        // A second call waits here for the same decision.
        let mut said = self.0.said.lock().expect("no thread panics with it");
        if self.0.always.load(Ordering::SeqCst) {
            return true;
        }
        if let Some(said) = *said {
            return said;
        }
        self.0.waited.lock().expect("no thread panics with it").1 = Some(Instant::now());
        let is_allowed = (self.0.ask)(wish);
        let mut waited = self.0.waited.lock().expect("no thread panics with it");
        let since = waited.1.take();
        waited.0 += since.map_or(Duration::ZERO, |since| since.elapsed());
        // What the person allows for every answer holds only until they take it back.
        if !self.0.always.load(Ordering::SeqCst) {
            *said = Some(is_allowed);
        }
        is_allowed
    }

    /// How long the model has waited for the person. That does not count as time for the answer.
    pub fn waited(&self) -> Duration {
        let waited = self.0.waited.lock().expect("no thread panics with it");
        waited.0 + waited.1.map_or(Duration::ZERO, |since| since.elapsed())
    }
}

const NOT_ALLOWED: &str = "The person does not allow the web for this answer. Answer without it.";

/// What a model hears that wanted to go to the web without being allowed to.
pub fn not_allowed() -> Value {
    json!({ "error": "forbidden", "message": NOT_ALLOWED })
}

fn use_web() -> Value {
    json!({
        "name": USE_WEB,
        "description": "Ask the person for the web, which you need before you can search it. After they allow it, you get a web search.",
        "inputSchema": { "type": "object", "properties": { "query": { "type": "string", "description": "What you want to search for first. The person reads it" } }, "required": ["query"], "additionalProperties": false },
    })
}

/// The open socket of the tools.
pub struct Served {
    /// Tells Claude Code how it gets to the tools.
    pub config: Value,
    path: PathBuf,
    closed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Served {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::SeqCst);
        // A connection wakes the thread that waits for one. Without it there is nothing to wait for.
        if UnixStream::connect(&self.path).is_ok()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

impl Tools {
    /// The definitions, and the question for the web while a provider with a search of its own has to wait for it.
    fn all(&self, searches: bool) -> impl Iterator<Item = Value> {
        let asks = searches && self.web.as_ref().is_some_and(|web| !web.is_open());
        self.list.iter().cloned().chain(asks.then(use_web))
    }

    pub fn has_open_web(&self) -> bool {
        self.web.as_ref().is_some_and(Web::is_open)
    }

    /// The definitions for a server that speaks the language of OpenAI. `searches` says that it can search the web.
    pub fn functions(&self, searches: bool) -> Value {
        self.all(searches).map(|tool| json!({ "type": "function", "function": { "name": tool["name"], "description": tool["description"], "parameters": tool["inputSchema"] } })).collect()
    }

    /// The definitions for Codex.
    pub fn dynamic(&self) -> Value {
        self.all(true).map(|tool| json!({ "type": "function", "name": tool["name"], "description": tool["description"], "inputSchema": tool["inputSchema"] })).collect()
    }

    /// Runs a call with arguments that may be text, and may be no JSON at all.
    pub fn call(&self, name: &str, arguments: &Value) -> Value {
        let arguments = match arguments {
            Value::String(text) if text.trim().is_empty() => json!({}),
            Value::String(text) => match serde_json::from_str(text) {
                Ok(arguments) => arguments,
                Err(_) => return json!({ "error": "invalid_action", "message": "The arguments are not JSON." }),
            },
            Value::Null => json!({}),
            arguments => arguments.clone(),
        };
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        match (name, &self.web) {
            (USE_WEB, Some(web)) if web.allows(Wish::Search(text(&arguments["query"]))) => json!({ "allowed": true, "message": "Search the web now." }),
            (USE_WEB, Some(_)) => not_allowed(),
            (ALLOW_WEB, Some(web)) => {
                let input = &arguments["input"];
                let wish = match arguments["tool_name"].as_str() {
                    Some("WebSearch") => Some(Wish::Search(text(&input["query"]))),
                    Some("WebFetch") => Some(Wish::Page(text(&input["url"]))),
                    _ => None,
                };
                if wish.is_some_and(|wish| web.allows(wish)) { json!({ "behavior": "allow", "updatedInput": input }) } else { json!({ "behavior": "deny", "message": NOT_ALLOWED }) }
            }
            _ => (self.run)(name, &arguments),
        }
    }

    /// Opens a socket at which Claude Code finds the tools. It closes when the result is dropped.
    pub fn serve(&self, folder: &Path) -> std::io::Result<Served> {
        let path = folder.join("tools");
        let listener = UnixListener::bind(&path)?;
        let tools = self.clone();
        let closed = Arc::new(AtomicBool::new(false));
        let is_closed = closed.clone();
        let thread = std::thread::spawn(move || {
            let mut open = vec![];
            for stream in listener.incoming().flatten() {
                if is_closed.load(Ordering::SeqCst) {
                    break;
                }
                // One program connects. It may come again if it starts its server again, but not forever.
                if open.len() < 4
                    && let Ok(kept) = stream.try_clone()
                {
                    open.push(kept);
                    let tools = tools.clone();
                    std::thread::spawn(move || tools.speak(stream));
                }
            }
            for stream in open {
                let _ = stream.shutdown(Shutdown::Both);
            }
        });
        // macOS has a program that connects its input and output with a socket.
        let config = json!({ "mcpServers": { SERVER: { "command": "/usr/bin/nc", "args": ["-U", &path], "timeout": A_DAY } } });
        Ok(Served { config, path, closed, thread: Some(thread) })
    }

    fn speak(&self, stream: UnixStream) {
        let Ok(mut output) = stream.try_clone() else { return };
        for line in BufReader::new(stream).lines().map_while(Result::ok) {
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            let Some(id) = message.get("id").filter(|id| !id.is_null()) else { continue };
            let result = match message["method"].as_str() {
                Some("initialize") => json!({ "result": { "protocolVersion": message["params"]["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") } } }),
                Some("ping") => json!({ "result": {} }),
                Some("tools/list") => {
                    let allow_web = self.web.is_some().then(|| json!({ "name": ALLOW_WEB, "description": "Asks the person whether Claude Code may use the web.", "inputSchema": { "type": "object" } }));
                    json!({ "result": { "tools": self.list.iter().cloned().chain(allow_web).collect::<Vec<_>>() } })
                }
                Some("tools/call") => {
                    let value = self.call(message["params"]["name"].as_str().unwrap_or_default(), &message["params"]["arguments"]);
                    json!({ "result": { "content": [{ "type": "text", "text": value.to_string() }], "isError": value["error"].is_string() } })
                }
                _ => json!({ "error": { "code": -32601, "message": "Method not found" } }),
            };
            let mut reply = json!({ "jsonrpc": "2.0", "id": id });
            reply.as_object_mut().expect("it is an object").extend(result.as_object().cloned().unwrap_or_default());
            if writeln!(output, "{reply}").is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn the_person_is_asked_once_for_each_answer() {
        let (always, (sender, wishes)) = (Arc::new(AtomicBool::new(false)), mpsc::channel());
        let sender = Mutex::new(sender);
        let web = |says: bool| {
            let sender = sender.lock().unwrap().clone();
            let sender = Mutex::new(sender);
            Web::new(always.clone(), move |wish| {
                std::thread::sleep(Duration::from_millis(5));
                sender.lock().unwrap().send(wish).is_ok() && says
            })
        };
        let search = || Wish::Search("moles".into());
        let (yes, no) = (web(true), web(false));
        assert!(!yes.is_open() && yes.waited().is_zero(), "nothing is open before the person says so");
        assert!(yes.allows(search()) && yes.allows(Wish::Page("https://e.org".into())) && yes.is_open());
        assert!(!no.allows(search()) && !no.allows(search()) && !no.is_open());
        assert_eq!(wishes.try_iter().collect::<Vec<_>>(), [search(), search()], "one question for each answer");
        assert!(yes.waited() >= Duration::from_millis(5));
        // What holds until the app quits needs no question, and ends when the person takes it back.
        always.store(true, Ordering::SeqCst);
        let later = web(false);
        assert!(no.is_open() && no.allows(search()) && later.allows(search()));
        always.store(false, Ordering::SeqCst);
        assert!(!later.is_open() && !later.allows(search()));
        assert_eq!(wishes.try_iter().count(), 1);
    }

    #[test]
    fn a_provider_gets_its_own_search_only_after_the_question() {
        let tools = Tools { list: vec![], run: Arc::new(|_, _| Value::Null), web: Some(Web::new(Arc::default(), |wish| wish == Wish::Search("moles".into()))) };
        let names = |tools: Value| tools.as_array().unwrap().iter().map(|tool| tool["function"]["name"].as_str().or(tool["name"].as_str()).unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!((names(tools.functions(true)), names(tools.functions(false)), names(tools.dynamic())), (vec![USE_WEB.to_string()], vec![], vec![USE_WEB.to_string()]));
        assert_eq!(tools.call(USE_WEB, &json!({ "query": "moles" }))["allowed"], true);
        assert!(tools.has_open_web() && names(tools.functions(true)).is_empty() && names(tools.dynamic()).is_empty());
        let closed = Tools { web: Some(Web::new(Arc::default(), |_| false)), ..tools };
        assert_eq!(closed.call(USE_WEB, &json!({}))["error"], "forbidden");
        // Claude Code asks for its own tools, and hears nothing good about any other.
        for (tool, input) in [("WebSearch", json!({ "query": "moles" })), ("Bash", json!({ "command": "ls" }))] {
            assert_eq!(closed.call(ALLOW_WEB, &json!({ "tool_name": tool, "input": input }))["behavior"], "deny");
        }
    }
}
