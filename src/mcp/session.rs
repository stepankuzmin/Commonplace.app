//! One book that belongs to an agent: the questions that wait for it, and the call it waits with.
//!
//! The agent has at most one waiting call for each book. A question goes to that call, or into a queue until the agent
//! calls again. The rules are the original's.

use super::{
    context::{self, SentNotes},
    host::Change,
    socket::{Connection, Reply},
    stored,
};
use crate::{
    book::{Book, Node, Run, anchor::web_address, assets, ids},
    ai::prompts::TRANSCRIBE,
    pdf::{Region, convert, page::Page},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::{
    collections::{HashSet, VecDeque},
    time::{Duration, Instant},
};

/// An agent that has a question and does nothing for this long counts as gone.
pub const QUIET: Duration = Duration::from_secs(4 * 60);

/// Why the person should not expect an answer now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Away {
    /// The waiting call was cancelled.
    Cancelled,
    /// It has a question and has done nothing for a while.
    Quiet,
}

/// What happens with a question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// The agent is still busy with an earlier question.
    Queued,
    Thinking,
    /// Another agent, which the agent started, works on it.
    Delegated,
    Drawing,
}

/// The text of an answer that has arrived so far.
struct Draft {
    run: Run,
    text: String,
}

/// Everything about one question, from the moment it is asked until the book closes.
#[derive(Default)]
struct Request {
    /// The card that waits. None after the answer, and after the person removed the card.
    node: Option<String>,
    draft: Option<Draft>,
    /// The event the agent got. It gets it again if it asks for the next one before it answers.
    sent: Option<Value>,
    is_delegated: bool,
    /// The last part of the answer does not wait for the next question.
    returns_at_once: bool,
    /// The person removed the card. Holds whether the last part of the answer returns at once.
    cancelled: Option<bool>,
    /// The card that has the answer.
    answered: Option<String>,
    quiet_at: Option<Instant>,
    is_drawing: bool,
    /// The answer becomes the text of a PDF. The card is not a question, and it shows the PDF again if the agent gives up.
    is_text: bool,
}

pub struct Session {
    pub id: String,
    pub book_id: String,
    pub(super) connection: Connection,
    requests: IndexMap<String, Request>,
    queue: VecDeque<Value>,
    waiting: Option<Reply>,
    pub away: Option<Away>,
    /// The documents and notes the agent already has.
    sent: HashSet<String>,
    sent_notes: SentNotes,
}

fn text<'a>(value: &'a Value, name: &str) -> &'a str {
    value[name].as_str().unwrap_or_default()
}

/// What the agent gets for a question. The map, the texts and the notes come later, when it is sent.
fn question(session: &str, request: &str, book: &Book, node: &Node, is_saved: bool) -> Value {
    let parent = node.parent_id.as_deref().unwrap_or(&book.root_id);
    let origin = &node.origin;
    let mut event = json!({
        "status": "branch_request",
        "session_id": session,
        "request_id": request,
        "node_id": node.id,
        "parent_node_id": parent,
        "parent_node_title": book.node(parent).map_or("Untitled", context::title),
        "selected_text": if node.parent_id.is_none() { "" } else { text(origin, "selected_text") },
        "question": text(origin, "question"),
        "lens": origin["lens"],
    });
    if !text(origin, "instruction").is_empty() {
        event["instruction"] = origin["instruction"].clone();
    }
    if origin["anchor"]["block"].is_object() {
        event["anchor"] = json!({ "block": origin["anchor"]["block"] });
    }
    event["lineage"] = context::lineage_titles(book, parent).into();
    if is_saved {
        event["saved"] = true.into();
    }
    event
}

/// Something that is wrong with a picture, as the agent hears it.
pub fn problem(code: &str, message: &str) -> Value {
    json!({ "status": "error", "code": code, "message": message })
}

fn not_pending() -> Value {
    problem("request_not_pending", "The request is no longer pending.")
}

/// Whether this can be the id of a conversation. It comes from a file, and it becomes an argument of a command and part of a path.
fn is_thread(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_converting(node: &Node) -> bool {
    let pdf = node.extension("pdf");
    pdf["version"] == 2 && pdf["converting"] == true
}

/// Notes in a document whether a PDF waits for an agent that writes its text.
fn set_wanted(book: &mut Book, node: &str, is_wanted: bool) {
    let Some(mut pdf) = book.node(node).map(|node| node.extension("pdf").clone()).filter(Value::is_object) else { return };
    pdf["convert_request"] = is_wanted.into();
    book.set_extension(node, "pdf", pdf);
}

/// Gives a PDF its own text back and forgets that an agent should write another one.
pub fn show_pages(book: &mut Book, node: &str, changes: &mut Vec<Change>) {
    convert::finish(book, node, false);
    set_wanted(book, node, false);
    changes.push(Change::Card { book: book.id.clone(), node: node.to_string() });
    changes.push(Change::Save(book.id.clone()));
}

/// Adds the pictures of a question: those the person attached, or else the part of a page it is about, which `pictures` draws.
fn add_pictures(event: &mut Value, store: &Store, book: &Book, node: &Node) {
    let file = |name: &str| store.asset(&book.id, name).ok().filter(|path| path.is_file());
    let attached: Vec<Value> =
        assets::attachments(&node.origin["attachment_assets"]).iter().filter_map(|name| file(name)).map(|path| json!({ "kind": "image", "image_path": path, "source": "pasted_image" })).collect();
    if !attached.is_empty() {
        event["attachments"] = attached.into();
        return;
    }
    if let Some(region) = Region::of(book, node) {
        event["region"] = region.write();
    }
}

impl Session {
    /// Takes over a book with every question on it that has no answer yet, older ones first.
    pub fn new(connection: Connection, book: &mut Book, store: &Store, id: String) -> Session {
        let mut session = Session {
            id,
            book_id: book.id.clone(),
            connection,
            requests: IndexMap::new(),
            queue: VecDeque::new(),
            waiting: None,
            away: None,
            sent: HashSet::new(),
            sent_notes: SentNotes::new(),
        };
        // A question whose passage has to be found again goes out later, like one below an answer.
        let unplaced: Vec<String> = book.nodes.values().filter(|node| node.is_pending && book.lacks_passage(&node.id)).map(|node| node.id.clone()).collect();
        unplaced.iter().for_each(|id| book.wait_for_passage(id));
        let mut pending: Vec<&Node> = book.nodes.values().map(|node| &**node).filter(|node| node.is_pending && node.origin.is_object() && !unplaced.contains(&node.id)).collect();
        pending.sort_by_key(|node| &node.created_at);
        for id in pending.into_iter().map(|node| node.id.clone()).collect::<Vec<_>>() {
            // An answer that broke off starts again from the beginning.
            book.progress(&id, "", None);
            let request = session.new_request(&id);
            let node = book.node(&id).expect("it is in the document");
            let mut event = question(&session.id, &request, book, node, true);
            add_pictures(&mut event, store, book, node);
            session.queue.push_back(event);
        }
        let unfinished: Vec<(String, bool)> =
            book.nodes.values().filter(|node| is_converting(node)).map(|node| (node.id.clone(), node.extension("pdf")["convert_request"] == true)).collect();
        for (id, is_wanted) in unfinished {
            convert::finish(book, &id, false);
            let event = if is_wanted { session.want_text(book, &id, true) } else { None };
            session.queue.extend(event);
        }
        session
    }

    /// Remembers that the agent wrote this document itself.
    pub fn has(&mut self, node: &str) {
        self.sent.insert(node.to_string());
    }

    pub fn new_request_id(&self) -> String {
        std::iter::repeat_with(ids::short).find(|id| !self.requests.contains_key(id)).expect("there are more ids than questions")
    }

    fn new_request(&mut self, node: &str) -> String {
        let id = self.new_request_id();
        self.requests.insert(id.clone(), Request { node: Some(node.to_string()), ..Default::default() });
        id
    }

    /// Whether the agent works on something now.
    pub fn is_busy(&self) -> bool {
        self.requests.values().any(|request| request.quiet_at.is_some())
    }

    fn change_away(&mut self, away: Option<Away>, changes: &mut Vec<Change>) {
        if self.away != away {
            self.away = away;
            changes.push(Change::Status(self.book_id.clone()));
        }
    }

    /// The cards the agent was asked about, with the most recent request first.
    pub fn questions(&self) -> impl Iterator<Item = &str> {
        self.requests.values().rev().filter_map(|request| request.node.as_deref())
    }

    /// What happens with the question of a card.
    pub fn work(&self, node: &str) -> Option<Work> {
        let (id, request) = self.requests.iter().find(|(_, request)| request.node.as_deref() == Some(node))?;
        Some(match request {
            _ if request.is_drawing => Work::Drawing,
            _ if request.is_delegated => Work::Delegated,
            _ if self.queue.iter().any(|event| event["request_id"] == **id) => Work::Queued,
            _ => Work::Thinking,
        })
    }

    // Questions, from the person to the agent.

    /// Sends a question that is already on the canvas.
    pub fn ask(&mut self, book: &Book, store: &Store, node: &str, changes: &mut Vec<Change>) {
        // Its old answer is not the one that comes now.
        self.changed(&[node.to_string()]);
        let request = self.new_request(node);
        let Some(node) = book.node(node) else { return };
        let mut event = question(&self.id, &request, book, node, false);
        add_pictures(&mut event, store, book, node);
        self.push(event, book, changes);
    }

    /// Asks for the text of a PDF. Returns whether the document has pages to read.
    pub fn ask_for_text(&mut self, book: &mut Book, node: &str, changes: &mut Vec<Change>) -> bool {
        let Some(event) = self.want_text(book, node, false) else { return false };
        self.push(event, book, changes);
        true
    }

    fn want_text(&mut self, book: &mut Book, node: &str, is_saved: bool) -> Option<Value> {
        let source = convert::begin(book, node)?;
        set_wanted(book, node, true);
        let id = self.new_request(node);
        self.requests.get_mut(&id).expect("it is new").is_text = true;
        let pages: Vec<Value> = source.pages.iter().map(Page::write).collect();
        // The other side draws the pages of this file and puts the places of the pictures here.
        let mut event = json!({
            "status": "convert_request", "session_id": self.id, "request_id": id, "node_id": node,
            "page_count": pages.len(), "pages": pages, "rules": TRANSCRIBE, "asset": source.asset,
        });
        if is_saved {
            event["saved"] = true.into();
        }
        Some(event)
    }

    /// Shows the pages of a PDF again instead of a text that will not be finished. Without a card, this gives up every text
    /// that has begun. A text that has not begun still waits for an agent.
    pub fn give_up_text(&mut self, book: &mut Book, card: Option<&str>, changes: &mut Vec<Change>) {
        for request in self.requests.values_mut().filter(|request| request.is_text) {
            let has_begun = request.draft.as_ref().is_some_and(|draft| !draft.text.is_empty());
            let Some(node) = request.node.take_if(|node| card.map_or(has_begun, |card| node == card)) else { continue };
            *request = Request { cancelled: Some(false), ..Default::default() };
            self.queue.retain(|event| event["node_id"] != *node);
            show_pages(book, &node, changes);
        }
    }

    fn push(&mut self, event: Value, book: &Book, changes: &mut Vec<Change>) {
        match self.waiting.take() {
            Some(reply) => {
                let event = self.deliver(event, book);
                reply.send(Ok(event));
            }
            None => self.queue.push_back(event),
        }
        changes.push(Change::Status(book.id.clone()));
    }

    /// Completes an event with what the agent does not know yet.
    fn deliver(&mut self, bare: Value, book: &Book) -> Value {
        let mut event = bare.clone();
        let is_question = event["status"] == "branch_request";
        if is_question || event["status"] == "convert_request" {
            event["book_id"] = book.id.clone().into();
        }
        if is_question {
            event["map"] = context::map(book, &self.sent_notes);
            let parent = text(&bare, "parent_node_id");
            // A document that was too long to send is offered again with the next question.
            let thread = context::unsent_thread(book, parent, &self.sent);
            let whole: Vec<Value> = thread.iter().filter(|entry| entry["omitted"] != true).cloned().collect();
            if !thread.is_empty() {
                event["thread"] = thread.into();
            }
            self.sent.extend(whole.iter().map(|entry| text(entry, "id").to_string()));
            let in_thread: HashSet<&str> = context::notes_of(&whole).map(|note| text(note, "note_id")).collect();
            let mut notes = context::notes_for(book, parent, &self.sent_notes);
            notes.retain(|note| !in_thread.contains(text(note, "note_id")));
            context::note_sent(&mut self.sent_notes, notes.iter().chain(context::notes_of(&whole)));
            if !notes.is_empty() {
                event["notes"] = notes.into();
            }
        }
        if let Some(request) = self.requests.get_mut(text(&bare, "request_id")) {
            request.quiet_at = Some(Instant::now() + QUIET);
            request.sent = Some(bare);
        }
        event
    }

    /// Answers a call when there is something to do, now or later.
    pub fn wait(&mut self, reply: Reply, book: &Book, changes: &mut Vec<Change>) {
        self.change_away(None, changes);
        let open = |request: &&Request| !request.is_delegated && request.node.is_some();
        let next = self.queue.pop_front().or_else(|| self.requests.values().filter(open).find_map(|request| request.sent.clone()));
        if let Some(event) = next {
            let event = self.deliver(event, book);
            changes.push(Change::Status(book.id.clone()));
            return reply.send(Ok(event));
        }
        if self.waiting.is_some() {
            return reply.send(Ok(json!({
                "status": "already_listening",
                "session_id": self.id,
                "book_id": self.book_id,
                "instruction": "This session already has an active background listener. Do not attach another one; \
                    the existing call will receive the next canvas event.",
            })));
        }
        self.waiting = Some(reply);
    }

    /// The agent gave up a call. Returns whether it was the waiting one.
    pub fn cancel(&mut self, call: u64, book: &mut Book, changes: &mut Vec<Change>) -> bool {
        let is_waiting = self.waiting.as_ref().is_some_and(|reply| reply.id == call);
        if is_waiting && let Some(reply) = self.waiting.take() {
            self.requests.values_mut().for_each(|request| request.quiet_at = None);
            self.change_away(Some(Away::Cancelled), changes);
            self.give_up_text(book, None, changes);
            reply.send(Ok(json!({ "status": "cancelled", "session_id": self.id })));
        }
        is_waiting
    }

    /// Notices that the agent has been quiet for too long.
    pub fn check_quiet(&mut self, now: Instant, book: &mut Book, changes: &mut Vec<Change>) {
        let mut is_quiet = false;
        for request in self.requests.values_mut().filter(|request| request.quiet_at.is_some_and(|at| at <= now)) {
            (request.quiet_at, is_quiet) = (None, true);
        }
        if is_quiet && self.away.is_none() {
            self.change_away(Some(Away::Quiet), changes);
            self.give_up_text(book, None, changes);
        }
    }

    // Answers, from the agent to the canvas.

    fn pending<'a>(&self, book: &'a Book, request: &str) -> Result<&'a Node> {
        let node = self.requests.get(request).and_then(|request| request.node.as_deref()).with_context(|| format!("No pending branch request {request}"))?;
        book.node(node).filter(|node| node.is_pending).with_context(|| format!("Node {node} is not pending"))
    }

    /// What the other side needs to prepare the files of an answer: the document if the question still waits, and for the text
    /// of a PDF also what has arrived so far.
    pub fn files_for(&self, book: &Book, request: &str) -> Value {
        let Some((request, node)) = self.requests.get(request).and_then(|request| Some((request, book.node(request.node.as_deref()?)?))) else { return json!({}) };
        let mut answer = json!({ "book_id": book.id });
        if request.is_text {
            let pdf = node.extension("pdf");
            answer["text"] = request.draft.as_ref().map(|draft| draft.text.as_str()).unwrap_or_default().into();
            (answer["asset"], answer["pages"]) = (pdf["source"]["asset"].clone(), pdf["pages"].clone());
        }
        answer
    }

    fn delegate(&mut self, book: &Book, id: &str, is_delegated: bool, changes: &mut Vec<Change>) -> Result<Value> {
        ensure!(self.requests.get(id).is_none_or(|request| !request.is_text), "PDF conversion requests cannot be delegated");
        let node = self.pending(book, id)?.id.clone();
        let request = self.requests.get_mut(id).expect("it is pending");
        (request.is_delegated, request.returns_at_once) = (is_delegated, is_delegated);
        if is_delegated {
            request.quiet_at = None;
        }
        let sent = request.sent.clone().filter(|_| !is_delegated && self.waiting.is_some());
        changes.push(Change::Status(self.book_id.clone()));
        // A waiting call gets a question back that nobody else works on any more.
        if let Some(event) = sent {
            self.push(event, book, changes);
        }
        Ok(json!({ "ok": true, "node_id": node, "request_id": id, "delegated": is_delegated }))
    }

    pub fn answer(&mut self, reply: Reply, book: &mut Book, args: &Value, changes: &mut Vec<Change>) {
        match self.take_answer(book, args, changes) {
            Ok(Some(result)) => reply.send(Ok(result)),
            Ok(None) => self.wait(reply, book, changes),
            Err(error) => reply.send(Err(error)),
        }
    }

    /// Puts an answer or a part of it on the canvas. Without a result, the call now waits for the next question.
    fn take_answer(&mut self, book: &mut Book, args: &Value, changes: &mut Vec<Change>) -> Result<Option<Value>> {
        self.change_away(None, changes);
        let id = stored::required_id(args, "request_id")?;
        let is_partial = args["partial"] == true;
        if let Some(node) = self.requests.get(&id).and_then(|request| request.answered.as_ref()) {
            return Ok(Some(json!({ "ok": true, "node_id": node, "request_id": id, "duplicate": true, "completed": true })));
        }
        if let Some(is_delegated) = args["delegated"].as_bool() {
            return self.delegate(book, &id, is_delegated, changes).map(Some);
        }
        let Some(request) = self.requests.get_mut(&id) else { bail!("No pending branch request {id}") };
        (request.is_delegated, request.sent, request.quiet_at) = (false, None, None);
        if let Some(returns_at_once) = request.cancelled {
            if is_partial {
                return Ok(Some(json!({ "ok": true, "node_id": null, "request_id": id, "partial": true, "cancelled": true })));
            }
            request.cancelled = None;
            return Ok(returns_at_once.then(|| json!({ "ok": true, "node_id": null, "request_id": id, "cancelled": true, "completed": true, "delegated": true })));
        }
        let Some(node) = request.node.clone() else { bail!("No pending branch request {id}") };
        let Some(title) = book.node(&node).map(|node| node.title.clone()) else { bail!("Node {node} not found") };
        let draft = request.draft.get_or_insert_with(|| Draft { run: Run { id: ids::short(), step: 0 }, text: String::new() });
        let content = text(args, "content");
        let base_url = args["base_url"].as_str().and_then(web_address);
        if is_partial {
            draft.text += content;
            draft.run.step += 1;
            book.progress(&node, &draft.text, Some(draft.run.clone()));
            if let Some(base_url) = base_url.as_ref().filter(|_| !request.is_text) {
                book.set_base(&node, base_url);
            }
            request.quiet_at = Some(Instant::now() + QUIET);
            changes.push(Change::Text { book: book.id.clone(), node: node.clone() });
            return Ok(Some(json!({ "ok": true, "node_id": node, "request_id": id, "partial": true })));
        }
        if request.is_text {
            // The other side has cut out the figures and sends the whole text.
            book.progress(&node, if args["is_whole"] == true { content } else { &draft.text }, None);
            convert::finish(book, &node, true);
            set_wanted(book, &node, false);
            *request = Request { answered: Some(node.clone()), ..Default::default() };
            changes.push(Change::Card { book: book.id.clone(), node: node.clone() });
            changes.push(Change::Save(book.id.clone()));
            self.sent.insert(node);
            return Ok(None);
        }
        // The last part is either the rest of the answer or all of it again.
        let whole = if !draft.text.is_empty() && content.starts_with(&draft.text) { content.to_string() } else { format!("{}{content}", draft.text) };
        book.answer(&node, Some(args["title"].as_str().unwrap_or(&title)), Some(&whole), base_url.as_deref());
        let returns_at_once = request.returns_at_once;
        *request = Request { answered: Some(node.clone()), ..Default::default() };
        changes.push(Change::Card { book: book.id.clone(), node: node.clone() });
        changes.push(Change::Answered { book: book.id.clone(), node: node.clone() });
        changes.push(Change::Save(book.id.clone()));
        if returns_at_once {
            return Ok(Some(json!({ "ok": true, "node_id": node, "request_id": id, "completed": true, "delegated": true })));
        }
        // The text of another agent stays new to this one, which gets the next question about it.
        self.sent.insert(node);
        Ok(None)
    }

    // Pictures that the agent draws for an answer.

    /// Prepares a picture: the card it is for, the earlier picture it changes and the file it starts from.
    /// Something that is missing comes back as a code and a message for the agent.
    pub fn draw(&mut self, book: &Book, store: &Store, args: &Value, changes: &mut Vec<Change>) -> Value {
        let id = stored::id(args, "request_id").unwrap_or_default();
        let Ok(node) = self.pending(book, &id).map(|node| node.id.clone()) else { return not_pending() };
        let mut plan = json!({ "book_id": book.id });
        if let Some(name) = args["edit_of"].as_str().filter(|name| !name.is_empty()) {
            let thread = book.nodes.values().find_map(|node| node.extension("generated_images")[name]["thread_id"].as_str()).filter(|thread| is_thread(thread));
            let Some(thread) = thread else { return problem("bad_reference", &format!("Generated image {name} was not found in this book.")) };
            plan["thread_id"] = thread.into();
        }
        if let Some(name) = args["reference"].as_str().filter(|name| !name.is_empty()) {
            let file = if assets::is_image(name) { store.asset(&book.id, name).ok() } else { None };
            let Some(file) = file.filter(|file| file.is_file()) else { return problem("bad_reference", "The image reference is not available in this session.") };
            plan["reference"] = file.to_string_lossy().into();
        }
        self.requests.get_mut(&id).expect("it is pending").is_drawing = true;
        changes.push(Change::Status(book.id.clone()));
        plan["node_id"] = node.into();
        plan
    }

    /// Ends a picture. With a name and a record, the card remembers where the picture came from.
    pub fn drawn(&mut self, book: &mut Book, args: &Value, changes: &mut Vec<Change>) -> Value {
        let id = stored::id(args, "request_id").unwrap_or_default();
        if let Some(request) = self.requests.get_mut(&id) {
            request.is_drawing = false;
            changes.push(Change::Status(book.id.clone()));
        }
        let Some(name) = args["asset"].as_str() else { return json!({}) };
        let Ok(node) = self.pending(book, &id) else { return not_pending() };
        let mut images = Some(node.extension("generated_images")).filter(|images| images.is_object()).cloned().unwrap_or_else(|| json!({}));
        images[name] = args["record"].clone();
        let node = node.id.clone();
        book.set_extension(&node, "generated_images", images);
        changes.push(Change::Save(book.id.clone()));
        json!({})
    }

    /// These cards have another text than the one the agent knows, so it gets them again.
    pub fn changed(&mut self, nodes: &[String]) {
        self.sent.retain(|known| !nodes.contains(known));
    }

    /// The person removed these cards. A late answer to one of them is accepted and dropped.
    pub fn removed(&mut self, nodes: &[String]) {
        for request in self.requests.values_mut().filter(|request| request.node.as_ref().is_some_and(|node| nodes.contains(node))) {
            *request = Request { cancelled: Some(request.returns_at_once), ..Default::default() };
        }
        self.queue.retain(|event| !nodes.iter().any(|node| event["node_id"] == *node));
    }

    // Reading and publishing by the agent that this book belongs to.

    pub fn read(&mut self, book: &Book, args: &Value) -> Result<Value> {
        let result = stored::read(book, args, &self.sent_notes)?;
        for list in ["thread", "nodes"] {
            let entries = result[list].as_array().map_or(&[][..], Vec::as_slice);
            context::note_sent(&mut self.sent_notes, context::notes_of(entries));
            for node in entries.iter().filter_map(|entry| book.node(text(entry, "id"))) {
                if node.is_note() {
                    context::note_sent(&mut self.sent_notes, [&context::note(node)]);
                } else if !node.is_pending {
                    self.sent.insert(node.id.clone());
                }
            }
        }
        context::note_sent(&mut self.sent_notes, result["notes"].as_array().into_iter().flatten());
        Ok(result)
    }

    /// Remembers that the agent has a card it published.
    pub fn published(&mut self, node: &Node) {
        if node.is_note() {
            context::note_sent(&mut self.sent_notes, [&context::note(node)]);
        } else {
            self.sent.insert(node.id.clone());
        }
    }

    /// Ends the session. The waiting call learns why, and gets the notes the agent has not seen.
    pub fn close(mut self, reason: &str, mut book: Option<&mut Book>, changes: &mut Vec<Change>) {
        if let Some(book) = &mut book {
            self.give_up_text(book, None, changes);
        }
        self.connection.notice(json!({ "closed": self.id }));
        if let Some(reply) = self.waiting.take() {
            let mut event = json!({ "status": "session_closed", "session_id": self.id, "reason": reason });
            let notes = book.map(|book| context::new_notes(book, &self.sent_notes)).unwrap_or_default();
            if !notes.is_empty() {
                event["notes"] = notes.into();
            }
            reply.send(Ok(event));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_cannot_smuggle_arguments_into_a_command() {
        assert!(is_thread("0198-ab_c") && !is_thread("--config=x") && !is_thread("../x") && !is_thread(""));
    }
}
