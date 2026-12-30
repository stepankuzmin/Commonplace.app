//! The app without a window: it answers agents through the socket, shows one document at a time and saves like the real one.
//! A test acts as the person with the events the original's page sends.

use futures::StreamExt;
use commonplace::{
    book::{Ask, Book, New, ids},
    mcp::{Change, Event, Host, serve},
    store::Store,
};
use serde_json::{Value, json};
use std::{sync::mpsc, thread::JoinHandle, time::Instant};

pub enum Act {
    Agent(Event),
    /// An event of the page. The answer tells what is on the screen afterwards.
    Person(Value, mpsc::Sender<Value>),
    Quit,
}

pub struct App {
    acts: mpsc::Sender<Act>,
    thread: Option<JoinHandle<()>>,
}

struct Screen {
    store: Store,
    host: Host,
    shown: Option<Book>,
}

impl App {
    pub fn start(store: &Store) -> App {
        let mut events = serve(store).unwrap();
        let (acts, received) = mpsc::channel();
        let from_agents = acts.clone();
        std::thread::spawn(move || {
            while let Some(event) = futures::executor::block_on(events.next()) {
                if from_agents.send(Act::Agent(event)).is_err() {
                    return;
                }
            }
        });
        let mut screen = Screen { store: store.clone(), host: Host::new(store.clone()), shown: None };
        let thread = std::thread::spawn(move || {
            for act in received {
                match act {
                    Act::Agent(event) => screen.host.receive(event, screen.shown.as_mut_slice()),
                    Act::Person(event, answer) => {
                        screen.act(&event);
                        screen.change();
                        let _ = answer.send(screen.state());
                    }
                    Act::Quit => return screen.host.close_all(screen.shown.as_mut_slice()),
                }
                screen.change();
            }
        });
        App { acts, thread: Some(thread) }
    }

    /// Does what a person does and returns what the screen shows then.
    pub fn person(&self, event: Value) -> Value {
        let (sender, receiver) = mpsc::channel();
        self.acts.send(Act::Person(event, sender)).unwrap();
        receiver.recv().unwrap()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.acts.send(Act::Quit);
        let _ = self.thread.take().unwrap().join();
    }
}

impl Screen {
    fn act(&mut self, event: &Value) {
        let text = |name: &str| event[name].as_str().map(str::to_string);
        if event["type"] == "wait_long" {
            return self.host.check_quiet(Instant::now() + commonplace::mcp::QUIET, self.shown.as_mut_slice());
        }
        let Some(book) = &mut self.shown else { return };
        let position = (0., 0.);
        match event["type"].as_str().unwrap_or_default() {
            "branch_request" => {
                let id = text("node_id").unwrap_or_else(ids::uuid);
                let ask = Ask {
                    node_id: id.clone(),
                    parent_id: text("parent_id"),
                    selected_text: text("selected_text").unwrap_or_default(),
                    question: text("question").unwrap_or_default(),
                    lens: text("lens"),
                    instruction: text("instruction"),
                    anchor: event["anchor"].clone(),
                    is_followup: event["branch_type"] == "followup",
                    attachments: event["attachment_assets"].as_array().into_iter().flatten().filter_map(|name| Some(name.as_str()?.to_string())).collect(),
                    position,
                    ..Default::default()
                };
                book.ask(ask, &ids::now()).unwrap();
                self.host.ask(&id, book);
                self.store.save(book, &ids::now().into()).unwrap();
            }
            "node_create" => {
                let is_note = event["origin"]["kind"] == "note";
                let selected_text = event["origin"]["selected_text"].as_str().unwrap_or_default().to_string();
                let new = New { id: text("id").unwrap(), parent_id: text("parent_id"), title: text("title"), markdown: text("markdown").unwrap(), is_note, selected_text, anchor: event["origin"]["anchor"].clone(), position, ..Default::default() };
                book.create(new, &ids::now()).unwrap();
            }
            "node_update" => {
                let update = commonplace::book::Update { markdown: text("markdown"), title: text("title"), ..Default::default() };
                book.update(&text("node_id").unwrap(), update);
            }
            "convert_pdf" => assert!(self.host.ask_for_text(&text("node_id").unwrap(), book)),
            "convert_cancel" => self.host.give_up_text(&text("node_id").unwrap(), book),
            "delete_node" => {
                let nodes = book.subtree(&text("node_id").unwrap());
                book.take(&nodes).unwrap();
                let id = book.id.clone();
                self.host.removed(&id, &nodes);
            }
            "done" => {
                let id = book.id.clone();
                self.host.close(&id, "done", self.shown.as_mut_slice());
            }
            "look" | "view_state" => {}
            other => panic!("unknown event {other}"),
        }
    }

    fn change(&mut self) {
        // Reading and showing a document cause more changes.
        while let changes = self.host.take_changes()
            && !changes.is_empty()
        {
            for change in changes {
                match change {
                    Change::Load(opening) => {
                        let loaded = self.store.load(&opening.book_id).transpose();
                        self.host.open(opening, loaded, self.shown.as_mut_slice());
                    }
                    Change::Show(id) if self.shown.as_ref().is_none_or(|book| book.id != id) => {
                        if let Some(book) = self.shown.take() {
                            self.host.park(book);
                        }
                        self.shown = self.host.unpark(&id);
                    }
                    Change::Save(id) => {
                        if let Some(book) = self.shown.as_ref().filter(|book| book.id == id).or_else(|| self.host.parked(&id)) {
                            self.store.save(book, &ids::now().into()).unwrap();
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    /// The document on the screen, what happens with each question, and the state of the agent.
    fn state(&self) -> Value {
        let Some(book) = &self.shown else { return Value::Null };
        let work = |id: &str| self.host.work(&book.id, id).map(|work| format!("{work:?}"));
        let nodes: serde_json::Map<String, Value> = book
            .nodes
            .values()
            .map(|node| (node.id.clone(), json!({ "title": node.title, "markdown": node.markdown, "is_pending": node.is_pending, "base_url": node.base_url, "work": work(&node.id) })))
            .collect();
        json!({
            "book_id": book.id,
            "root_id": book.root_id,
            "nodes": nodes,
            "away": self.host.away(&book.id).map(|away| format!("{away:?}")),
            "ended": self.host.ended(&book.id),
            "usage": self.host.usage(&book.id).map(|(usage, is_old)| json!([usage["percent"], is_old])),
        })
    }
}
