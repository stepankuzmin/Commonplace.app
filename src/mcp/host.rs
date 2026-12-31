//! The app's side: every canvas that belongs to an agent, and what the agents ask for.
//!
//! Each window owns its document and lends it for a call. Documents of agents that are not on the screen are kept here, so that
//! several agents can work at once. Every call leaves `Change`s, which say what to show and save.

use super::{
    session::{Away, Session, Work, problem, show_pages},
    socket::{Connection, Event, Message, Reply},
    stored,
};
use crate::{
    book::{Canvas, change, ids, tools},
    store::Store,
};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Instant};

/// A document that an agent wants to open and that has to be read from disk first.
pub struct Opening {
    reply: Reply,
    pub canvas_id: String,
    /// Whether the agent wrote the starting document itself.
    has_content: bool,
    changes: Value,
}

pub enum Change {
    /// Read this canvas and give it to `Host::open`.
    Load(Opening),
    /// Put this canvas on the screen, before the person's other windows.
    Show(String),
    /// A question or the agent itself has another state.
    Status(String),
    /// Text of an answer has arrived.
    Text { canvas: String, document: String },
    /// A card is new, or its answer is complete.
    Card { canvas: String, document: String },
    /// An agent changed these cards with one call.
    Cards { canvas: String, documents: Vec<String>, operation: String },
    /// An agent suggested a change that the person has to decide about.
    Proposal(String),
    /// An answer is complete, and questions below it may wait for it.
    Answered { canvas: String, document: String },
    Save(String),
}

pub struct Host {
    store: Store,
    sessions: Vec<Session>,
    /// Documents of agents that are not on the screen.
    parked: HashMap<String, Canvas>,
    /// Why the last agent of a canvas left. It is gone when another agent opens the canvas.
    ended: HashMap<String, String>,
    /// How full the memory of each agent is.
    usage: HashMap<u64, Value>,
    changes: Vec<Change>,
}

/// A document on the screen, or a parked one.
fn find<'a>(id: &str, shown: &'a mut [Canvas], parked: &'a mut HashMap<String, Canvas>) -> Option<&'a mut Canvas> {
    shown.iter_mut().find(|canvas| canvas.id == id).or_else(|| parked.get_mut(id))
}

fn no_session() -> Value {
    problem("session_closed", "You did not open this canvas, or somebody closed it. Call open_canvas first.")
}

/// Says that the app does not have this canvas open, so that the other side works with the file.
fn not_open() -> Value {
    json!({ "is_open": false })
}

impl Host {
    pub fn new(store: Store) -> Host {
        Host { store, sessions: vec![], parked: HashMap::new(), ended: HashMap::new(), usage: HashMap::new(), changes: vec![] }
    }

    /// Everything that has changed since the last time.
    pub fn take_changes(&mut self) -> Vec<Change> {
        std::mem::take(&mut self.changes)
    }

    /// The agent of a canvas.
    pub fn session(&self, canvas: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.canvas_id == canvas)
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    pub fn work(&self, canvas: &str, document: &str) -> Option<Work> {
        self.session(canvas)?.work(document)
    }

    pub fn away(&self, canvas: &str) -> Option<Away> {
        self.session(canvas)?.away
    }

    /// Why the last agent of a canvas left.
    pub fn ended(&self, canvas: &str) -> Option<&str> {
        self.ended.get(canvas).map(String::as_str)
    }

    pub fn forget_ended(&mut self, canvas: &str) {
        self.ended.remove(canvas);
    }

    /// How full the memory of the agent is, and whether that was measured before its last work.
    pub fn usage(&self, canvas: &str) -> Option<(&Value, bool)> {
        let session = self.session(canvas)?;
        let usage = self.usage.get(&session.connection.id)?;
        Some((usage, session.is_busy())).filter(|(usage, _)| usage["quality"] == "reported")
    }

    /// A file read must leave the canvases of agents alone, even after their last save succeeded.
    pub(crate) fn parked_ids(&self) -> Vec<String> {
        self.parked.keys().cloned().collect()
    }

    /// Keeps a canvas that leaves the screen, if an agent works on it.
    pub fn park(&mut self, canvas: Canvas) {
        if self.session(&canvas.id).is_some() {
            self.parked.insert(canvas.id.clone(), canvas);
        }
    }

    /// Gives back a canvas that comes on the screen. It may be newer than the file.
    pub fn unpark(&mut self, canvas: &str) -> Option<Canvas> {
        self.parked.remove(canvas)
    }

    /// A parked document, to save it.
    pub fn parked(&self, canvas: &str) -> Option<&Canvas> {
        self.parked.get(canvas)
    }

    /// The canvas that a call brings on the screen. An agent that only listens again to its own canvas needs no window.
    pub fn wants_to_show(&self, event: &Event) -> Option<String> {
        let Message::Call { name, args, .. } = &event.message else { return None };
        let canvas = args["canvas"].as_str()?;
        let is_own = self.session(canvas).is_some_and(|session| session.connection.id == event.connection.id);
        (name == "open" && (!is_own || args["focus"] == true)).then(|| canvas.to_string())
    }

    // What agents do.

    pub fn receive(&mut self, event: Event, shown: &mut [Canvas]) {
        let Event { connection, message } = event;
        match message {
            Message::Call { id, name, args } => {
                let reply = Reply { connection: connection.clone(), id };
                let answer = match name.as_str() {
                    "open" => return self.ask_to_open(reply, &args, shown),
                    "next" => return self.next(reply, &args, shown),
                    "answer" => Ok(self.answer(&connection, &args, shown)),
                    "give_up_text" => Ok(self.pages_missing(&connection, &args, shown)),
                    "open_ids" => Ok(json!(shown.iter().map(|canvas| &canvas.id).chain(self.parked.keys()).collect::<Vec<_>>())),
                    "read" | "search" | "asset" => Ok(self.look(Some(&connection), &name, &args, shown)),
                    "change" => Ok(self.change(Some(&connection), &args, shown)),
                    "app" => Ok(self.suggest(&args, shown)),
                    "files_for" => Ok(self.files_for(&connection, &args, shown)),
                    "draw" | "drawn" => Ok(self.draw(&connection, &name, &args, shown)),
                    _ => Err(anyhow!("Unknown call {name}")),
                };
                reply.send(answer);
            }
            Message::Cancel(id) => {
                let (changes, parked) = (&mut self.changes, &mut self.parked);
                for session in self.sessions.iter_mut().filter(|session| session.connection.id == connection.id) {
                    if let Some(canvas) = find(&session.canvas_id, shown, parked) {
                        session.cancel(id, canvas, changes);
                    }
                }
            }
            Message::Expire(id) => self.sessions.iter_mut().filter(|session| session.connection.id == connection.id).for_each(|session| session.expire(id)),
            Message::Usage(usage) => {
                self.usage.insert(connection.id, usage);
                let canvases = self.sessions.iter().filter(|session| session.connection.id == connection.id).map(|session| session.canvas_id.clone());
                self.changes.extend(canvases.map(Change::Status));
            }
            Message::Gone => {
                self.usage.remove(&connection.id);
                self.close_where(|session| session.connection.id == connection.id, "agent_exited", shown);
            }
        }
    }

    fn ask_to_open(&mut self, reply: Reply, args: &Value, shown: &mut [Canvas]) {
        let canvas_id = args["canvas"].as_str().unwrap_or_default().to_string();
        if args["focus"] == true && self.session(&canvas_id).is_some_and(|session| session.connection.id == reply.connection.id) {
            self.changes.push(Change::Show(canvas_id.clone()));
        }
        let opening = Opening { reply, canvas_id, has_content: args["has_content"] == true, changes: args["changes"].clone() };
        if find(&opening.canvas_id, shown, &mut self.parked).is_some() {
            self.open(opening, None, shown);
        } else {
            self.changes.push(Change::Load(opening));
        }
    }

    /// Gives a canvas to an agent. `loaded` is what the file had, for a canvas that was not open.
    pub fn open(&mut self, opening: Opening, loaded: Option<Result<Canvas>>, shown: &mut [Canvas]) {
        let Opening { reply, canvas_id, has_content, changes } = opening;
        let connection = reply.connection.clone();
        // It may have come on the screen while the file was read. What is on the screen is newer.
        let is_new = find(&canvas_id, shown, &mut self.parked).is_none();
        if is_new {
            match loaded {
                Some(Ok(canvas)) => drop(self.parked.insert(canvas_id.clone(), canvas)),
                Some(Err(error)) => return reply.send(Err(error)),
                None => return reply.send(Err(anyhow!("Canvas {canvas_id} not found."))),
            }
        }
        if !changes.is_null() {
            let canvas = find(&canvas_id, shown, &mut self.parked).expect("it was just found or added");
            if let Err(error) = super::open::apply_changes(&self.store, canvas, &changes) {
                // Nobody works on it, so the next one reads the file again.
                if is_new {
                    self.parked.remove(&canvas_id);
                }
                return reply.send(Err(error));
            }
            self.changes.push(Change::Save(canvas_id.clone()));
        }
        if self.session(&canvas_id).is_none_or(|session| session.connection.id != connection.id) {
            let parked = self.parked.remove(&canvas_id);
            self.close_where(|session| session.canvas_id == canvas_id, "superseded", shown);
            self.parked.extend(parked.map(|canvas| (canvas_id.clone(), canvas)));
            self.ended.remove(&canvas_id);
            let id = std::iter::repeat_with(ids::short).find(|id| self.sessions.iter().all(|session| session.id != *id)).expect("there are more ids than sessions");
            let canvas = find(&canvas_id, shown, &mut self.parked).expect("it was just found or added");
            let mut session = Session::new(connection.clone(), canvas, &self.store, id);
            if has_content {
                session.has(&canvas.root_id);
            }
            connection.notice(json!({ "opened": session.id, "canvas_id": canvas_id }));
            self.sessions.push(session);
            self.changes.push(Change::Show(canvas_id.clone()));
        }
        let session = self.session(&canvas_id).expect("it has a session").id.clone();
        let canvas = find(&canvas_id, shown, &mut self.parked).expect("the canvas of a session is open");
        let revision = canvas.revision();
        canvas.remember(&revision);
        reply.send(Ok(json!({ "status": "open", "session_id": session, "canvas": canvas.id, "title": canvas.title, "root": canvas.root_id, "revision": revision, "cards": canvas.documents.len() })));
    }

    /// Lets an agent wait for the next question.
    fn next(&mut self, reply: Reply, args: &Value, shown: &mut [Canvas]) {
        let id = stored::id(args, "canvas").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == reply.connection.id && session.canvas_id == id) else { return reply.send(Ok(no_session())) };
        let canvas = find(&id, shown, &mut self.parked).expect("the canvas of a session is open");
        session.wait(reply, canvas, &mut self.changes);
    }

    fn answer(&mut self, connection: &Connection, args: &Value, shown: &mut [Canvas]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "canvas").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.canvas_id == id) else { return no_session() };
        let canvas = find(&id, shown, &mut self.parked).expect("the canvas of a session is open");
        session.answer(canvas, sent, by, &mut self.changes)
    }

    fn files_for(&mut self, connection: &Connection, args: &Value, shown: &mut [Canvas]) -> Value {
        let (id, request) = (stored::id(args, "canvas").unwrap_or_default(), stored::id(args, "request").unwrap_or_default());
        let Some(session) = self.sessions.iter().find(|session| session.connection.id == connection.id && session.canvas_id == id) else { return json!({}) };
        find(&id, shown, &mut self.parked).map_or(json!({}), |canvas| session.files_for(canvas, &request))
    }

    /// The other side could not draw the pages of a PDF.
    fn pages_missing(&mut self, connection: &Connection, args: &Value, shown: &mut [Canvas]) -> Value {
        let (id, card) = (stored::id(args, "canvas").unwrap_or_default(), stored::id(args, "card").unwrap_or_default());
        if let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.canvas_id == id)
            && let Some(canvas) = find(&id, shown, &mut self.parked)
        {
            session.give_up_text(canvas, Some(&card), &mut self.changes);
        }
        json!({})
    }

    fn draw(&mut self, connection: &Connection, call: &str, args: &Value, shown: &mut [Canvas]) -> Value {
        let id = stored::id(args, "canvas").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.canvas_id == id) else { return no_session() };
        let canvas = find(&id, shown, &mut self.parked).expect("the canvas of a session is open");
        if call == "draw" { session.draw(canvas, &self.store, args, &mut self.changes) } else { session.drawn(canvas, args, &mut self.changes) }
    }

    /// Runs a call of the model that answers in the app itself. It has no connection, because it is no other program.
    pub fn for_model(&mut self, name: &str, args: &Value, shown: &mut [Canvas]) -> Value {
        match name {
            "open_ids" => json!(shown.iter().map(|canvas| &canvas.id).chain(self.parked.keys()).collect::<Vec<_>>()),
            "change" => self.change(None, args, shown),
            "app" => self.suggest(args, shown),
            name => self.look(None, name, args, shown),
        }
    }

    fn look(&mut self, connection: Option<&Connection>, name: &str, args: &Value, shown: &mut [Canvas]) -> Value {
        let id = stored::id(args, "canvas").unwrap_or_default();
        let Some(canvas) = find(&id, shown, &mut self.parked) else { return not_open() };
        let result = tools::look(canvas, name, args);
        if let Some(revision) = result["revision"].as_str() {
            canvas.remember(revision);
        }
        if let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == id && connection.is_some_and(|connection| session.connection.id == connection.id)) {
            session.has_read(canvas, &result);
        }
        result
    }

    /// Suggests something that a window has to do, so only a canvas on the screen will do.
    fn suggest(&mut self, args: &Value, shown: &mut [Canvas]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "canvas").unwrap_or_default();
        let Some(canvas) = shown.iter_mut().find(|canvas| canvas.id == id) else { return problem("session_closed", "The canvas is not on the screen. Call open_canvas with show first.") };
        let result = canvas.propose_for_app(sent, by).unwrap_or_else(|refusal| refusal.write());
        if result["status"] == "needs_confirmation" {
            self.changes.extend([Change::Proposal(id.clone()), Change::Save(id)]);
        }
        result
    }

    fn change(&mut self, connection: Option<&Connection>, args: &Value, shown: &mut [Canvas]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "canvas").unwrap_or_default();
        let Some(canvas) = find(&id, shown, &mut self.parked) else { return not_open() };
        let result = change::change(canvas, sent, by, &ids::now()).unwrap_or_else(|refusal| refusal.write());
        if result["error"].is_string() || result["duplicate"] == true {
            return result;
        }
        if result["status"] != "saved" {
            self.changes.extend([Change::Proposal(id.clone()), Change::Save(id)]);
            return result;
        }
        let ids = |name: &str| result[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
        if let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == id) {
            session.changed(&ids("changed"));
            // An agent knows what it wrote itself.
            if connection.is_some_and(|connection| session.connection.id == connection.id) {
                ids("added").iter().filter_map(|id| canvas.document(id)).for_each(|document| session.published(document));
            }
        }
        self.changes.push(Change::Cards { canvas: id.clone(), documents: ids("changed"), operation: sent["operation_id"].as_str().unwrap_or_default().to_string() });
        self.changes.push(Change::Save(id));
        result
    }

    // What the person does.

    /// Sends a question to the agent of a canvas. Returns whether it has one.
    pub fn ask(&mut self, document: &str, canvas: &Canvas) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == canvas.id) else { return false };
        session.ask(canvas, &self.store, document, &mut self.changes);
        true
    }

    /// Asks the agent of a canvas for the text of a PDF. Returns whether it has an agent.
    pub fn ask_for_text(&mut self, document: &str, canvas: &mut Canvas) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == canvas.id) else { return false };
        session.ask_for_text(canvas, document, &mut self.changes)
    }

    /// Shows the pages of a PDF again and drops the text that an agent writes, or that waits for an agent.
    pub fn give_up_text(&mut self, document: &str, canvas: &mut Canvas) {
        match self.sessions.iter_mut().find(|session| session.canvas_id == canvas.id) {
            Some(session) => session.give_up_text(canvas, Some(document), &mut self.changes),
            None => show_pages(canvas, document, &mut self.changes),
        }
    }

    /// The person deleted a canvas, and with it the work of its agent.
    pub fn deleted(&mut self, canvas: &str, shown: &mut [Canvas]) {
        self.close(canvas, "session_closed", shown);
        self.ended.remove(canvas);
    }

    /// Changes a canvas that is not on the screen, and sends its agent the questions that `work` returns.
    pub fn go_on(&mut self, id: &str, work: impl FnOnce(&mut Canvas) -> Vec<String>) {
        let Some(canvas) = self.parked.get_mut(id) else { return };
        let ready = work(canvas);
        if let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == id) {
            ready.iter().for_each(|document| session.ask(canvas, &self.store, document, &mut self.changes));
        }
        self.changes.push(Change::Save(id.to_string()));
    }

    /// The person changed the text of cards.
    pub fn changed(&mut self, canvas: &str, documents: &[String]) {
        if let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == canvas) {
            session.changed(documents);
        }
    }

    /// The person removed cards.
    pub fn removed(&mut self, canvas: &str, documents: &[String]) {
        if let Some(session) = self.sessions.iter_mut().find(|session| session.canvas_id == canvas) {
            session.removed(documents);
        }
    }

    /// Ends the session of a canvas.
    pub fn close(&mut self, canvas: &str, reason: &str, shown: &mut [Canvas]) {
        self.close_where(|session| session.canvas_id == canvas, reason, shown);
    }

    /// Ends every session and returns when the agents have been told.
    pub fn close_all(&mut self, shown: &mut [Canvas]) {
        let connections: Vec<Connection> = self.sessions.iter().map(|session| session.connection.clone()).collect();
        self.close_where(|_| true, "session_closed", shown);
        connections.iter().for_each(Connection::flush);
    }

    fn close_where(&mut self, is_one: impl Fn(&Session) -> bool, reason: &str, shown: &mut [Canvas]) {
        for session in self.sessions.extract_if(.., |session| is_one(session)) {
            let id = session.canvas_id.clone();
            session.close(reason, find(&id, shown, &mut self.parked), &mut self.changes);
            self.parked.remove(&id);
            self.ended.insert(id.clone(), reason.to_string());
            self.changes.push(Change::Status(id));
        }
    }

    /// Notices agents that have been quiet for too long. Call this now and then.
    pub fn check_quiet(&mut self, now: Instant, shown: &mut [Canvas]) {
        for session in &mut self.sessions {
            let canvas = find(&session.canvas_id, shown, &mut self.parked).expect("the canvas of a session is open");
            session.check_quiet(now, canvas, &mut self.changes);
        }
    }
}
