//! The app's side: every book that belongs to an agent, and what the agents ask for.
//!
//! Each window owns its document and lends it for a call. Documents of agents that are not on the screen are kept here, so that
//! several agents can work at once. Every call leaves `Change`s, which say what to show and save.

use super::{
    session::{Away, Session, Work, problem, show_pages},
    socket::{Connection, Event, Message, Reply},
    stored,
};
use crate::{
    book::{Book, change, ids, tools},
    store::Store,
};
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use std::{collections::HashMap, time::Instant};

/// A document that an agent wants to open and that has to be read from disk first.
pub struct Opening {
    reply: Reply,
    pub book_id: String,
    /// Whether the agent wrote the first document itself.
    has_content: bool,
    changes: Value,
}

pub enum Change {
    /// Read this document and give it to `Host::open`.
    Load(Opening),
    /// Put this document on the screen, before the person's other windows.
    Show(String),
    /// A question or the agent itself has another state.
    Status(String),
    /// Text of an answer has arrived.
    Text { book: String, node: String },
    /// A card is new, or its answer is complete.
    Card { book: String, node: String },
    /// An agent changed these cards with one call.
    Cards { book: String, nodes: Vec<String>, operation: String },
    /// An agent suggested a change that the person has to decide about.
    Proposal(String),
    /// An answer is complete, and questions below it may wait for it.
    Answered { book: String, node: String },
    Save(String),
}

pub struct Host {
    store: Store,
    sessions: Vec<Session>,
    /// Documents of agents that are not on the screen.
    parked: HashMap<String, Book>,
    /// Why the last agent of a document left. It is gone when another agent opens the document.
    ended: HashMap<String, String>,
    /// How full the memory of each agent is.
    usage: HashMap<u64, Value>,
    changes: Vec<Change>,
}

/// A document on the screen, or a parked one.
fn find<'a>(id: &str, shown: &'a mut [Book], parked: &'a mut HashMap<String, Book>) -> Option<&'a mut Book> {
    shown.iter_mut().find(|book| book.id == id).or_else(|| parked.get_mut(id))
}

fn no_session() -> Value {
    problem("session_closed", "You did not open this book, or somebody closed it. Call open_book first.")
}

/// Says that the app does not have this document open, so that the other side works with the file.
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

    /// The agent of a document.
    pub fn session(&self, book: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.book_id == book)
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    pub fn work(&self, book: &str, node: &str) -> Option<Work> {
        self.session(book)?.work(node)
    }

    pub fn away(&self, book: &str) -> Option<Away> {
        self.session(book)?.away
    }

    /// Why the last agent of a document left.
    pub fn ended(&self, book: &str) -> Option<&str> {
        self.ended.get(book).map(String::as_str)
    }

    pub fn forget_ended(&mut self, book: &str) {
        self.ended.remove(book);
    }

    /// How full the memory of the agent is, and whether that was measured before its last work.
    pub fn usage(&self, book: &str) -> Option<(&Value, bool)> {
        let session = self.session(book)?;
        let usage = self.usage.get(&session.connection.id)?;
        Some((usage, session.is_busy())).filter(|(usage, _)| usage["quality"] == "reported")
    }

    /// A file read must leave the books of agents alone, even after their last save succeeded.
    pub(crate) fn parked_ids(&self) -> Vec<String> {
        self.parked.keys().cloned().collect()
    }

    /// Keeps a document that leaves the screen, if an agent works on it.
    pub fn park(&mut self, book: Book) {
        if self.session(&book.id).is_some() {
            self.parked.insert(book.id.clone(), book);
        }
    }

    /// Gives back a document that comes on the screen. It may be newer than the file.
    pub fn unpark(&mut self, book: &str) -> Option<Book> {
        self.parked.remove(book)
    }

    /// A parked document, to save it.
    pub fn parked(&self, book: &str) -> Option<&Book> {
        self.parked.get(book)
    }

    /// The document that a call brings on the screen. An agent that only listens again to its own book needs no window.
    pub fn wants_to_show(&self, event: &Event) -> Option<String> {
        let Message::Call { name, args, .. } = &event.message else { return None };
        let book = args["book"].as_str()?;
        let is_own = self.session(book).is_some_and(|session| session.connection.id == event.connection.id);
        (name == "open" && (!is_own || args["focus"] == true)).then(|| book.to_string())
    }

    // What agents do.

    pub fn receive(&mut self, event: Event, shown: &mut [Book]) {
        let Event { connection, message } = event;
        match message {
            Message::Call { id, name, args } => {
                let reply = Reply { connection: connection.clone(), id };
                let answer = match name.as_str() {
                    "open" => return self.ask_to_open(reply, &args, shown),
                    "next" => return self.next(reply, &args, shown),
                    "answer" => Ok(self.answer(&connection, &args, shown)),
                    "give_up_text" => Ok(self.pages_missing(&connection, &args, shown)),
                    "open_ids" => Ok(json!(shown.iter().map(|book| &book.id).chain(self.parked.keys()).collect::<Vec<_>>())),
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
                    if let Some(book) = find(&session.book_id, shown, parked) {
                        session.cancel(id, book, changes);
                    }
                }
            }
            Message::Expire(id) => self.sessions.iter_mut().filter(|session| session.connection.id == connection.id).for_each(|session| session.expire(id)),
            Message::Usage(usage) => {
                self.usage.insert(connection.id, usage);
                let books = self.sessions.iter().filter(|session| session.connection.id == connection.id).map(|session| session.book_id.clone());
                self.changes.extend(books.map(Change::Status));
            }
            Message::Gone => {
                self.usage.remove(&connection.id);
                self.close_where(|session| session.connection.id == connection.id, "agent_exited", shown);
            }
        }
    }

    fn ask_to_open(&mut self, reply: Reply, args: &Value, shown: &mut [Book]) {
        let book_id = args["book"].as_str().unwrap_or_default().to_string();
        if args["focus"] == true && self.session(&book_id).is_some_and(|session| session.connection.id == reply.connection.id) {
            self.changes.push(Change::Show(book_id.clone()));
        }
        let opening = Opening { reply, book_id, has_content: args["has_content"] == true, changes: args["changes"].clone() };
        if find(&opening.book_id, shown, &mut self.parked).is_some() {
            self.open(opening, None, shown);
        } else {
            self.changes.push(Change::Load(opening));
        }
    }

    /// Gives a document to an agent. `loaded` is what the file had, for a document that was not open.
    pub fn open(&mut self, opening: Opening, loaded: Option<Result<Book>>, shown: &mut [Book]) {
        let Opening { reply, book_id, has_content, changes } = opening;
        let connection = reply.connection.clone();
        // It may have come on the screen while the file was read. What is on the screen is newer.
        let is_new = find(&book_id, shown, &mut self.parked).is_none();
        if is_new {
            match loaded {
                Some(Ok(book)) => drop(self.parked.insert(book_id.clone(), book)),
                Some(Err(error)) => return reply.send(Err(error)),
                None => return reply.send(Err(anyhow!("Book {book_id} not found."))),
            }
        }
        if !changes.is_null() {
            let book = find(&book_id, shown, &mut self.parked).expect("it was just found or added");
            if let Err(error) = super::open::apply_changes(&self.store, book, &changes) {
                // Nobody works on it, so the next one reads the file again.
                if is_new {
                    self.parked.remove(&book_id);
                }
                return reply.send(Err(error));
            }
            self.changes.push(Change::Save(book_id.clone()));
        }
        if self.session(&book_id).is_none_or(|session| session.connection.id != connection.id) {
            let parked = self.parked.remove(&book_id);
            self.close_where(|session| session.book_id == book_id, "superseded", shown);
            self.parked.extend(parked.map(|book| (book_id.clone(), book)));
            self.ended.remove(&book_id);
            let id = std::iter::repeat_with(ids::short).find(|id| self.sessions.iter().all(|session| session.id != *id)).expect("there are more ids than sessions");
            let book = find(&book_id, shown, &mut self.parked).expect("it was just found or added");
            let mut session = Session::new(connection.clone(), book, &self.store, id);
            if has_content {
                session.has(&book.root_id);
            }
            connection.notice(json!({ "opened": session.id, "book_id": book_id }));
            self.sessions.push(session);
            self.changes.push(Change::Show(book_id.clone()));
        }
        let session = self.session(&book_id).expect("it has a session").id.clone();
        let book = find(&book_id, shown, &mut self.parked).expect("the document of a session is open");
        let revision = book.revision();
        book.remember(&revision);
        reply.send(Ok(json!({ "status": "open", "session_id": session, "book": book.id, "title": book.title, "root": book.root_id, "revision": revision, "cards": book.nodes.len() })));
    }

    /// Lets an agent wait for the next question.
    fn next(&mut self, reply: Reply, args: &Value, shown: &mut [Book]) {
        let id = stored::id(args, "book").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == reply.connection.id && session.book_id == id) else { return reply.send(Ok(no_session())) };
        let book = find(&id, shown, &mut self.parked).expect("the document of a session is open");
        session.wait(reply, book, &mut self.changes);
    }

    fn answer(&mut self, connection: &Connection, args: &Value, shown: &mut [Book]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "book").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.book_id == id) else { return no_session() };
        let book = find(&id, shown, &mut self.parked).expect("the document of a session is open");
        session.answer(book, sent, by, &mut self.changes)
    }

    fn files_for(&mut self, connection: &Connection, args: &Value, shown: &mut [Book]) -> Value {
        let (id, request) = (stored::id(args, "book").unwrap_or_default(), stored::id(args, "request").unwrap_or_default());
        let Some(session) = self.sessions.iter().find(|session| session.connection.id == connection.id && session.book_id == id) else { return json!({}) };
        find(&id, shown, &mut self.parked).map_or(json!({}), |book| session.files_for(book, &request))
    }

    /// The other side could not draw the pages of a PDF.
    fn pages_missing(&mut self, connection: &Connection, args: &Value, shown: &mut [Book]) -> Value {
        let (id, card) = (stored::id(args, "book").unwrap_or_default(), stored::id(args, "card").unwrap_or_default());
        if let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.book_id == id)
            && let Some(book) = find(&id, shown, &mut self.parked)
        {
            session.give_up_text(book, Some(&card), &mut self.changes);
        }
        json!({})
    }

    fn draw(&mut self, connection: &Connection, call: &str, args: &Value, shown: &mut [Book]) -> Value {
        let id = stored::id(args, "book").unwrap_or_default();
        let Some(session) = self.sessions.iter_mut().find(|session| session.connection.id == connection.id && session.book_id == id) else { return no_session() };
        let book = find(&id, shown, &mut self.parked).expect("the document of a session is open");
        if call == "draw" { session.draw(book, &self.store, args, &mut self.changes) } else { session.drawn(book, args, &mut self.changes) }
    }

    /// Runs a call of the model that answers in the app itself. It has no connection, because it is no other program.
    pub fn for_model(&mut self, name: &str, args: &Value, shown: &mut [Book]) -> Value {
        match name {
            "open_ids" => json!(shown.iter().map(|book| &book.id).chain(self.parked.keys()).collect::<Vec<_>>()),
            "change" => self.change(None, args, shown),
            "app" => self.suggest(args, shown),
            name => self.look(None, name, args, shown),
        }
    }

    fn look(&mut self, connection: Option<&Connection>, name: &str, args: &Value, shown: &mut [Book]) -> Value {
        let id = stored::id(args, "book").unwrap_or_default();
        let Some(book) = find(&id, shown, &mut self.parked) else { return not_open() };
        let result = tools::look(book, name, args);
        if let Some(revision) = result["revision"].as_str() {
            book.remember(revision);
        }
        if let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == id && connection.is_some_and(|connection| session.connection.id == connection.id)) {
            session.has_read(book, &result);
        }
        result
    }

    /// Suggests something that a window has to do, so only a book on the screen will do.
    fn suggest(&mut self, args: &Value, shown: &mut [Book]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "book").unwrap_or_default();
        let Some(book) = shown.iter_mut().find(|book| book.id == id) else { return problem("session_closed", "The book is not on the screen. Call open_book with show first.") };
        let result = book.propose_for_app(sent, by).unwrap_or_else(|refusal| refusal.write());
        if result["status"] == "needs_confirmation" {
            self.changes.extend([Change::Proposal(id.clone()), Change::Save(id)]);
        }
        result
    }

    fn change(&mut self, connection: Option<&Connection>, args: &Value, shown: &mut [Book]) -> Value {
        let (sent, by) = (&args["sent"], args["by"].as_str().unwrap_or_default());
        let id = stored::id(sent, "book").unwrap_or_default();
        let Some(book) = find(&id, shown, &mut self.parked) else { return not_open() };
        let result = change::change(book, sent, by, &ids::now()).unwrap_or_else(|refusal| refusal.write());
        if result["error"].is_string() || result["duplicate"] == true {
            return result;
        }
        if result["status"] != "saved" {
            self.changes.extend([Change::Proposal(id.clone()), Change::Save(id)]);
            return result;
        }
        let ids = |name: &str| result[name].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
        if let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == id) {
            session.changed(&ids("changed"));
            // An agent knows what it wrote itself.
            if connection.is_some_and(|connection| session.connection.id == connection.id) {
                ids("added").iter().filter_map(|id| book.node(id)).for_each(|node| session.published(node));
            }
        }
        self.changes.push(Change::Cards { book: id.clone(), nodes: ids("changed"), operation: sent["operation_id"].as_str().unwrap_or_default().to_string() });
        self.changes.push(Change::Save(id));
        result
    }

    // What the person does.

    /// Sends a question to the agent of a document. Returns whether it has one.
    pub fn ask(&mut self, node: &str, book: &Book) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == book.id) else { return false };
        session.ask(book, &self.store, node, &mut self.changes);
        true
    }

    /// Asks the agent of a document for the text of a PDF. Returns whether it has an agent.
    pub fn ask_for_text(&mut self, node: &str, book: &mut Book) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == book.id) else { return false };
        session.ask_for_text(book, node, &mut self.changes)
    }

    /// Shows the pages of a PDF again and drops the text that an agent writes, or that waits for an agent.
    pub fn give_up_text(&mut self, node: &str, book: &mut Book) {
        match self.sessions.iter_mut().find(|session| session.book_id == book.id) {
            Some(session) => session.give_up_text(book, Some(node), &mut self.changes),
            None => show_pages(book, node, &mut self.changes),
        }
    }

    /// The person deleted a document, and with it the work of its agent.
    pub fn deleted(&mut self, book: &str, shown: &mut [Book]) {
        self.close(book, "session_closed", shown);
        self.ended.remove(book);
    }

    /// Changes a document that is not on the screen, and sends its agent the questions that `work` returns.
    pub fn go_on(&mut self, id: &str, work: impl FnOnce(&mut Book) -> Vec<String>) {
        let Some(book) = self.parked.get_mut(id) else { return };
        let ready = work(book);
        if let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == id) {
            ready.iter().for_each(|node| session.ask(book, &self.store, node, &mut self.changes));
        }
        self.changes.push(Change::Save(id.to_string()));
    }

    /// The person changed the text of cards.
    pub fn changed(&mut self, book: &str, nodes: &[String]) {
        if let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == book) {
            session.changed(nodes);
        }
    }

    /// The person removed cards.
    pub fn removed(&mut self, book: &str, nodes: &[String]) {
        if let Some(session) = self.sessions.iter_mut().find(|session| session.book_id == book) {
            session.removed(nodes);
        }
    }

    /// Ends the session of a document.
    pub fn close(&mut self, book: &str, reason: &str, shown: &mut [Book]) {
        self.close_where(|session| session.book_id == book, reason, shown);
    }

    /// Ends every session and returns when the agents have been told.
    pub fn close_all(&mut self, shown: &mut [Book]) {
        let connections: Vec<Connection> = self.sessions.iter().map(|session| session.connection.clone()).collect();
        self.close_where(|_| true, "session_closed", shown);
        connections.iter().for_each(Connection::flush);
    }

    fn close_where(&mut self, is_one: impl Fn(&Session) -> bool, reason: &str, shown: &mut [Book]) {
        for session in self.sessions.extract_if(.., |session| is_one(session)) {
            let id = session.book_id.clone();
            session.close(reason, find(&id, shown, &mut self.parked), &mut self.changes);
            self.parked.remove(&id);
            self.ended.insert(id.clone(), reason.to_string());
            self.changes.push(Change::Status(id));
        }
    }

    /// Notices agents that have been quiet for too long. Call this now and then.
    pub fn check_quiet(&mut self, now: Instant, shown: &mut [Book]) {
        for session in &mut self.sessions {
            let book = find(&session.book_id, shown, &mut self.parked).expect("the document of a session is open");
            session.check_quiet(now, book, &mut self.changes);
        }
    }
}
