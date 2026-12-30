//! What a model can do while it answers. The caller brings the tools, and this module brings them to each provider: as functions to a
//! server, as dynamic tools to Codex, and through a socket as an MCP server to Claude Code.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};

/// How often a model may use tools before it has to answer.
pub const MOST_ROUNDS: usize = 24;
/// The name of the server that Claude Code sees.
pub const SERVER: &str = "commonplace";

/// Runs a tool by its name.
type Run = Arc<dyn Fn(&str, &Value) -> Value + Send + Sync>;

#[derive(Clone)]
pub struct Tools {
    /// The definitions, as MCP describes them.
    pub list: Vec<Value>,
    /// Does what the model asks for and says what came of it. It may wait for the window.
    pub run: Run,
    /// Whether the model may search the web.
    pub web: bool,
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
    /// The definitions for a server that speaks the language of OpenAI.
    pub fn functions(&self) -> Value {
        self.list.iter().map(|tool| json!({ "type": "function", "function": { "name": tool["name"], "description": tool["description"], "parameters": tool["inputSchema"] } })).collect()
    }

    /// The definitions for Codex.
    pub fn dynamic(&self) -> Value {
        self.list.iter().map(|tool| json!({ "type": "function", "name": tool["name"], "description": tool["description"], "inputSchema": tool["inputSchema"] })).collect()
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
        (self.run)(name, &arguments)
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
        let config = json!({ "mcpServers": { SERVER: { "command": "/usr/bin/nc", "args": ["-U", &path] } } });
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
                Some("tools/list") => json!({ "result": { "tools": self.list } }),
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
