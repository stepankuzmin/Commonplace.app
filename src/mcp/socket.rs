//! The connection between the MCP server that an agent starts and the running app: a Unix socket in the app's folder, for
//! this user only. Both sides send one JSON object on each line.
//!
//! An agent has one connection for all its canvases. When the connection ends, the agent is gone.

use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail, ensure};
use futures::channel::mpsc as events;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, BufRead, BufReader, Read, Write},
    os::{
        fd::AsRawFd,
        unix::{
            fs::{DirBuilderExt, MetadataExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// The longest line. An answer may have 10 million characters, and each may take six when it is written as JSON.
const LINE: u64 = 64 * 1024 * 1024;
const MOST_CONNECTIONS: usize = 64;

fn folder(store: &Store) -> PathBuf {
    store.folder().join("mcp")
}

fn path(store: &Store) -> PathBuf {
    folder(store).join("app.sock")
}

/// Reads a line, or none at the end. A line that is too long ends the connection.
fn read_line(input: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut line = vec![];
    input.by_ref().take(LINE).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

fn is_own_user(stream: &UnixStream) -> bool {
    let (mut user, mut group) = (0, 0);
    // SAFETY: The descriptor is open, and both results have a place.
    unsafe { libc::getpeereid(stream.as_raw_fd(), &mut user, &mut group) == 0 && user == libc::geteuid() }
}

// The app's side.

/// An agent's connection, as the app sees it.
#[derive(Clone)]
pub struct Connection {
    pub id: u64,
    lines: mpsc::Sender<Value>,
    /// How many lines are not written yet.
    unsent: Arc<AtomicUsize>,
}

impl Connection {
    /// Tells the other side something it did not ask for.
    pub fn notice(&self, value: Value) {
        self.unsent.fetch_add(1, Ordering::SeqCst);
        if self.lines.send(value).is_err() {
            self.unsent.store(0, Ordering::SeqCst);
        }
    }

    /// Waits until everything is written, but not for long.
    pub fn flush(&self) {
        let start = Instant::now();
        while self.unsent.load(Ordering::SeqCst) > 0 && start.elapsed() < Duration::from_millis(300) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

/// A connection for tests, and everything the app says on it.
#[cfg(test)]
pub fn connection(id: u64) -> (Connection, mpsc::Receiver<Value>) {
    let (lines, received) = mpsc::channel();
    (Connection { id, lines, unsent: Arc::default() }, received)
}

/// The place where the result of a call goes.
pub struct Reply {
    pub connection: Connection,
    pub id: u64,
}

impl Reply {
    pub fn send(self, result: Result<Value>) {
        self.connection.notice(match result {
            Ok(value) => json!({ "id": self.id, "value": value }),
            Err(error) => json!({ "id": self.id, "error": error.to_string() }),
        });
    }
}

pub enum Message {
    Call { id: u64, name: String, args: Value },
    Cancel(u64),
    /// The agent did not want to wait longer.
    Expire(u64),
    Usage(Value),
    Gone,
}

pub struct Event {
    pub connection: Connection,
    pub message: Message,
}

/// Starts to listen for agents. The events end when nobody receives them any more.
pub fn serve(store: &Store) -> Result<events::UnboundedReceiver<Event>> {
    let (folder, path) = (folder(store), path(store));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder)?;
    let owner = std::fs::symlink_metadata(&folder)?;
    // SAFETY: This only asks for the user of this process.
    ensure!(owner.is_dir() && owner.uid() == unsafe { libc::geteuid() } && owner.mode() & 0o077 == 0, "{} must be a folder that only you can open.", folder.display());
    if UnixStream::connect(&path).is_ok() {
        bail!("Another window of the app already answers agents.");
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path).with_context(|| format!("{} could not be opened", path.display()))?;
    let (sender, receiver) = events::unbounded();
    std::thread::Builder::new().name("agents".into()).spawn(move || {
        let open = Arc::new(AtomicUsize::new(0));
        for (id, stream) in listener.incoming().flatten().enumerate() {
            if !is_own_user(&stream) || open.load(Ordering::SeqCst) >= MOST_CONNECTIONS {
                continue;
            }
            open.fetch_add(1, Ordering::SeqCst);
            let (sender, open) = (sender.clone(), open.clone());
            std::thread::spawn(move || {
                receive(id as u64, stream, &sender);
                open.fetch_sub(1, Ordering::SeqCst);
            });
        }
    })?;
    Ok(receiver)
}

fn receive(id: u64, stream: UnixStream, sender: &events::UnboundedSender<Event>) {
    let Ok(mut output) = stream.try_clone() else { return };
    let (lines, received) = mpsc::channel::<Value>();
    let unsent = Arc::new(AtomicUsize::new(0));
    let connection = Connection { id, lines, unsent: unsent.clone() };
    std::thread::spawn(move || {
        while let Ok(line) = received.recv() {
            let is_written = writeln!(output, "{line}").is_ok();
            unsent.try_update(Ordering::SeqCst, Ordering::SeqCst, |count| count.checked_sub(1)).ok();
            if !is_written {
                break;
            }
        }
        unsent.store(0, Ordering::SeqCst);
        // Everything is said, so the other side may stop to listen.
        let _ = output.shutdown(std::net::Shutdown::Both);
    });
    let mut input = BufReader::new(stream);
    while let Ok(Some(mut line)) = read_line(&mut input) {
        let message = match (line["id"].as_u64(), line["call"].take()) {
            (Some(id), Value::String(name)) => Message::Call { id, name, args: line["args"].take() },
            (Some(id), _) if line["cancel"] == true => Message::Cancel(id),
            (Some(id), _) if line["expire"] == true => Message::Expire(id),
            _ if line["usage"].is_object() => Message::Usage(line["usage"].take()),
            _ => break,
        };
        if sender.unbounded_send(Event { connection: connection.clone(), message }).is_err() {
            return;
        }
    }
    let _ = sender.unbounded_send(Event { connection, message: Message::Gone });
}

// The side of the MCP server.

/// The result of a call that did not end because the app went away.
#[derive(Debug)]
pub struct Lost;

impl std::fmt::Display for Lost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Commonplace was closed.")
    }
}

impl std::error::Error for Lost {}

type Done = Box<dyn FnOnce(Result<Value>) + Send>;

/// The app, as the MCP server sees it.
pub struct App {
    stream: Mutex<UnixStream>,
    calls: Mutex<Option<HashMap<u64, Done>>>,
    next: AtomicU64,
    /// The open canvases of this agent: the ids of the session and of the canvas.
    sessions: Mutex<Vec<(String, String)>>,
}

impl App {
    /// Connects to the running app. `notice` hears what the app says on its own, and that a session is over.
    pub fn connect(store: &Store) -> io::Result<Arc<App>> {
        let stream = UnixStream::connect(path(store))?;
        if !is_own_user(&stream) {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        let input = BufReader::new(stream.try_clone()?);
        let app = Arc::new(App { stream: Mutex::new(stream), calls: Mutex::new(Some(HashMap::new())), next: AtomicU64::new(1), sessions: Mutex::default() });
        let own = app.clone();
        std::thread::spawn(move || own.receive(input));
        Ok(app)
    }

    fn receive(&self, mut input: impl BufRead) {
        while let Ok(Some(mut line)) = read_line(&mut input) {
            if let Some(id) = line["id"].as_u64() {
                let done = self.calls.lock().unwrap().as_mut().and_then(|calls| calls.remove(&id));
                let result = match line["error"].as_str() {
                    Some(error) => Err(anyhow!("{error}")),
                    None => Ok(line["value"].take()),
                };
                if let Some(done) = done {
                    done(result);
                }
            } else if let (Some(session), Some(canvas)) = (line["opened"].as_str(), line["canvas_id"].as_str()) {
                self.sessions.lock().unwrap().push((session.to_string(), canvas.to_string()));
            } else if let Some(closed) = line["closed"].as_str() {
                self.sessions.lock().unwrap().retain(|(session, _)| session != closed);
            }
        }
        let calls = self.calls.lock().unwrap().take();
        calls.into_iter().flatten().for_each(|(_, done)| done(Err(Lost.into())));
    }

    fn write(&self, line: &Value) -> io::Result<()> {
        writeln!(self.stream.lock().unwrap(), "{line}")
    }

    /// Calls the app. `done` gets the result on another thread. The number cancels the call.
    pub fn call(&self, name: &str, args: &Value, done: impl FnOnce(Result<Value>) + Send + 'static) -> u64 {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let done: Done = Box::new(done);
        let refused = match &mut *self.calls.lock().unwrap() {
            Some(calls) => calls.insert(id, done),
            None => Some(done),
        };
        if let Some(done) = refused {
            done(Err(Lost.into()));
        } else {
            // When this fails, the thread that reads finds out too, and ends the call.
            let _ = self.write(&json!({ "id": id, "call": name, "args": args }));
        }
        id
    }

    /// Calls the app and waits for the result.
    pub fn ask(&self, name: &str, args: &Value) -> Result<Value> {
        let (sender, receiver) = mpsc::channel();
        self.call(name, args, move |result| drop(sender.send(result)));
        receiver.recv().unwrap_or_else(|_| Err(Lost.into()))
    }

    pub fn cancel(&self, call: u64) {
        let _ = self.write(&json!({ "id": call, "cancel": true }));
    }

    pub fn expire(&self, call: u64) {
        let _ = self.write(&json!({ "id": call, "expire": true }));
    }

    pub fn tell_usage(&self, usage: &Value) {
        let _ = self.write(&json!({ "usage": usage }));
    }

    pub fn is_lost(&self) -> bool {
        self.calls.lock().unwrap().is_none()
    }

    pub fn sessions(&self) -> Vec<(String, String)> {
        self.sessions.lock().unwrap().clone()
    }

    /// Says goodbye and waits until the app has answered every call, but not for long.
    pub fn leave(&self) {
        let _ = self.stream.lock().unwrap().shutdown(std::net::Shutdown::Write);
        let start = Instant::now();
        while !self.is_lost() && start.elapsed() < Duration::from_secs(2) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}
