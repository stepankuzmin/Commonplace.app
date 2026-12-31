//! A book: a tree of documents that lies on the canvas and is saved as JSON Canvas, and every change that can be made to it.

pub mod anchor;
pub mod assets;
pub mod blocks;
pub mod change;
pub mod findings;
pub mod fold;
pub mod json_canvas;
pub mod ids;
pub mod layout;
pub mod log;
pub mod loads;
pub mod portable;
pub mod proposals;
pub mod read;
pub mod search;
pub mod tools;
pub mod versions;

use anchor::number;
use anyhow::{Result, bail};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{collections::{HashMap, HashSet}, sync::Arc};

pub const ROOT_SIZE: (f32, f32) = (480., 580.);
pub const CHILD_SIZE: (f32, f32) = (420., 460.);
/// The smallest a card can be. Its title and its buttons still have room.
pub const SMALLEST: (f32, f32) = (200., 80.);
/// Its name in what a node says about its card.
const FIXED_HEIGHT: &str = "fixed_height";

/// The quick questions the app comes with, and what they ask for.
pub const LENSES: [(&str, &str, &str); 3] = [("explain", "Explain", "Explain this further."), ("eli5", "ELI5", "Explain like I'm five."), ("deeper", "Go deeper", "Go one level deeper.")];

/// One document on the canvas: the first document, an answer or a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub markdown: String,
    pub base_url: Option<String>,
    pub base_url_source: Option<String>,
    /// What was asked and where. Other apps may add to it, so it stays as it was read.
    pub origin: Value,
    pub position: (f64, f64),
    pub size: Option<(f64, f64)>,
    pub font_scale: f64,
    pub collapsed: bool,
    pub is_pending: bool,
    pub read: bool,
    pub created_at: Option<String>,
    /// Everything else, by name: `pdf`, `canvas`, `note`, `learn`, `attention` and names this app does not know.
    pub extensions: Map<String, Value>,
    /// The pictures from the web that this text may load. No part of the document.
    pub loads: loads::Loads,
    /// The other versions of a question and its answer.
    pub history: versions::History,
}

impl Node {
    pub fn is_note(&self) -> bool {
        self.origin["kind"] == "note"
    }

    /// A docked note is shown on the card it is about, and has no card of its own.
    pub fn is_docked(&self) -> bool {
        self.is_note() && self.parent_id.is_some() && self.extension("note")["docked"] == true
    }

    pub fn is_reaction(&self) -> bool {
        self.is_docked() && self.extension("note")["reaction"] == true
    }

    pub fn is_followup(&self) -> bool {
        match self.origin["branch_type"].as_str() {
            Some(kind) => kind == "followup",
            None => self.parent_id.is_some() && self.is_note() && self.origin["anchor"].is_null() && self.origin["selected_text"].as_str().is_none_or(str::is_empty),
        }
    }

    /// What was asked: the person's own words, or the name of a quick question.
    pub fn question(&self) -> Option<&str> {
        let text = |name: &str| self.origin[name].as_str().map(str::trim).filter(|text| !text.is_empty());
        text("question").or_else(|| text("lens").map(|lens| LENSES.iter().find(|(key, ..)| *key == lens).map_or(lens, |(_, label, _)| label)))
    }

    pub fn extension(&self, name: &str) -> &Value {
        self.extensions.get(name).unwrap_or(&Value::Null)
    }

    /// Whether the card has exactly the height of `size`. Without it, a short text makes a shorter card.
    pub fn has_fixed_height(&self) -> bool {
        self.extension("canvas")[FIXED_HEIGHT] == true
    }

    /// Whether the person still has to look at this answer.
    pub fn needs_reading(&self) -> bool {
        !self.is_pending && !self.is_note() && self.extension("attention")["seen_at"].as_f64().unwrap_or(0.) == 0.
    }
}

/// What a person asks.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub node_id: String,
    /// None asks about the whole book.
    pub parent_id: Option<String>,
    pub selected_text: String,
    pub question: String,
    pub lens: Option<String>,
    pub instruction: Option<String>,
    pub anchor: Value,
    pub is_followup: bool,
    pub attachments: Vec<String>,
    pub crop: Option<String>,
    pub position: (f64, f64),
    pub size: Option<(f64, f64)>,
}

/// A document that needs no answer: a note, or text that was pasted.
#[derive(Clone, Debug, Default)]
pub struct New {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: Option<String>,
    pub markdown: String,
    pub is_note: bool,
    pub is_docked: bool,
    pub is_by_agent: bool,
    pub selected_text: String,
    pub anchor: Value,
    pub instruction: Option<String>,
    pub position: (f64, f64),
    pub size: Option<(f64, f64)>,
}

/// Parts of a card to change.
#[derive(Clone, Debug, Default)]
pub struct Update {
    pub title: Option<String>,
    /// Only the text of notes can be changed.
    pub markdown: Option<String>,
    pub position: Option<(f64, f64)>,
    pub size: Option<(f64, f64)>,
    pub collapsed: Option<bool>,
    pub font_scale: Option<f64>,
    pub read: Option<bool>,
}

/// Tells parts of one answer from parts of an earlier attempt.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub id: String,
    pub step: u64,
}

/// What only the window knows about a book that is open. No part of the document.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// How tall each card is with its text, by its id.
    pub heights: HashMap<String, f32>,
    /// The cards that the person writes in or holds now.
    pub busy: HashSet<String>,
    /// The cards with an answer that is arriving.
    pub answering: HashSet<String>,
    /// The states that agents were told about lately, by their revisions. They share the nodes with the book.
    pub seen: Vec<(String, IndexMap<String, Arc<Node>>)>,
}

#[derive(Clone, Debug)]
pub struct Book {
    pub id: String,
    pub title: String,
    pub root_id: String,
    pub created_at: Value,
    pub updated_at: Value,
    /// The id that the file has in it. The app may know the book by another one.
    pub(crate) file_id: Option<String>,
    /// The working copy this book was read from. Never written into the document.
    pub(crate) copy_stamp: Option<String>,
    /// Where the person was: the camera, the open document and how far each text is scrolled.
    pub view_state: Value,
    /// Nodes are shared with copies of the book, so that saving a copy costs little.
    pub nodes: IndexMap<String, Arc<Node>>,
    json_canvas: Arc<json_canvas::JsonCanvas>,
    /// The questions that are asked again, and how far each is.
    asking: IndexMap<String, versions::Asking>,
    /// Changed words of questions that have no answer to them yet.
    drafts: IndexMap<String, String>,
    /// The words in fields that were not sent yet, by the key of each field.
    unsent: IndexMap<String, String>,
    /// The passages that have to be found again after the text around them has changed, by the cards that are about them.
    unsettled: IndexMap<String, versions::Unsettled>,
    /// The latest attempt for each answer that is arriving, and the attempts it replaced.
    runs: HashMap<String, (Run, Vec<String>)>,
    pub live: Live,
    /// The last changes that agents made, to undo them and to know them again.
    pub log: log::Log,
    /// The changes of agents that wait for the person, by the names that the agents gave them.
    proposals: IndexMap<String, proposals::Proposal>,
}

impl PartialEq for Book {
    fn eq(&self, other: &Book) -> bool {
        let is_same_text = self.id == other.id && self.title == other.title && self.root_id == other.root_id && self.created_at == other.created_at && self.nodes == other.nodes;
        is_same_text && self.view_state == other.view_state && self.asking == other.asking && self.drafts == other.drafts && self.unsent == other.unsent && self.unsettled == other.unsettled && self.log == other.log && self.proposals == other.proposals
    }
}

pub fn shorten(text: &str, length: usize) -> String {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > length
    });
    end.map_or(text.to_string(), |(at, _)| format!("{}…", text[..at].trim_end()))
}

fn instruction(text: Option<&str>) -> Option<String> {
    text.map(|text| text.trim().chars().take(4000).collect::<String>()).filter(|text| !text.is_empty())
}

impl Book {
    /// A new book with its first document.
    pub fn new(title: &str, markdown: &str, base_url: Option<&str>) -> Book {
        let now = ids::now();
        let base = base_url.and_then(anchor::web_address);
        let mut root = Node {
            id: ids::short(),
            parent_id: None,
            title: title.to_string(),
            markdown: blocks::with_ids(markdown),
            base_url_source: base.is_some().then(|| "explicit".to_string()),
            base_url: base,
            origin: Value::Null,
            position: (0., 0.),
            size: None,
            font_scale: 1.,
            collapsed: false,
            is_pending: false,
            read: true,
            created_at: Some(now.clone()),
            extensions: Map::new(),
            loads: Default::default(),
            history: Default::default(),
        };
        apply_frontmatter(&mut root);
        Book {
            id: ids::whimsical(),
            title: title.to_string(),
            root_id: root.id.clone(),
            created_at: now.clone().into(),
            updated_at: now.into(),
            file_id: None,
            copy_stamp: None,
            view_state: Value::Null,
            nodes: IndexMap::from([(root.id.clone(), Arc::new(root))]),
            json_canvas: Default::default(),
            asking: IndexMap::new(),
            drafts: IndexMap::new(),
            unsent: IndexMap::new(),
            unsettled: IndexMap::new(),
            runs: HashMap::new(),
            live: Live::default(),
            log: Default::default(),
            proposals: IndexMap::new(),
        }
    }

    pub fn node(&self, id: &str) -> Option<&Node> {
        self.nodes.get(id).map(|node| &**node)
    }

    fn node_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.get_mut(id).map(Arc::make_mut)
    }

    fn insert(&mut self, node: Node) {
        if self.nodes.is_empty() {
            self.root_id = node.id.clone();
        }
        self.nodes.insert(node.id.clone(), Arc::new(node));
    }

    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Node> {
        self.nodes.values().map(|node| &**node).filter(move |node| node.parent_id.as_deref() == Some(id))
    }

    /// A node and everything below it.
    pub fn subtree(&self, id: &str) -> Vec<String> {
        let mut found = vec![id.to_string()];
        let mut next = 0;
        while let Some(id) = found.get(next).cloned() {
            for child in self.children(&id) {
                if !found.contains(&child.id) {
                    found.push(child.id.clone());
                }
            }
            next += 1;
        }
        found
    }

    /// The nodes from the start of the tree to this one.
    pub fn lineage(&self, id: &str) -> Vec<&Node> {
        let mut path: Vec<&Node> = vec![];
        let mut next = self.node(id);
        while let Some(node) = next.filter(|node| !path.iter().any(|known| known.id == node.id)) {
            path.push(node);
            next = node.parent_id.as_deref().and_then(|parent| self.node(parent));
        }
        path.reverse();
        path
    }

    /// Adds an empty card that waits for its answer.
    pub fn ask(&mut self, ask: Ask, now: &str) -> Result<()> {
        let context = ask.parent_id.as_deref().unwrap_or(&self.root_id);
        let parent = self.node(context);
        let starts_book = self.nodes.is_empty() && ask.parent_id.is_none();
        if parent.is_none() && !starts_book {
            bail!("Parent node {context} not found");
        }
        if ask.node_id.is_empty() {
            bail!("Branch request node_id is required");
        }
        let base_url = parent.and_then(|parent| parent.base_url.as_deref()).and_then(anchor::web_address);
        let is_on_canvas = ask.parent_id.is_none();
        let selected_text = if is_on_canvas { "" } else { ask.selected_text.trim() };
        let question = ask.question.trim();
        let lens = ask.lens.as_deref().map(str::trim).filter(|lens| *lens == "custom" || LENSES.iter().any(|(key, ..)| key == lens));
        let title = match lens {
            Some(lens) => LENSES.iter().find(|(key, ..)| *key == lens).map_or("Custom question", |(_, label, _)| label).to_string(),
            None if !question.is_empty() => shorten(question, 48),
            None if !ask.attachments.is_empty() => "Pasted image".to_string(),
            None => "…".to_string(),
        };
        let mut origin = Map::new();
        origin.insert("selected_text".into(), selected_text.into());
        origin.insert("question".into(), question.into());
        // The request for a first document has no place for pictures.
        if starts_book && ask.attachments.is_empty() {
            origin.insert("web_root_question".into(), question.into());
        }
        origin.insert("lens".into(), lens.into());
        if let Some(text) = instruction(ask.instruction.as_deref()).filter(|_| lens.is_some()) {
            origin.insert("instruction".into(), text.into());
        }
        origin.insert("anchor".into(), if is_on_canvas { Value::Null } else { anchor::normalize(&ask.anchor).unwrap_or_default() });
        origin.insert("branch_type".into(), if is_on_canvas || ask.is_followup { "followup" } else { "selection" }.into());
        if !ask.attachments.is_empty() {
            origin.insert("attachment_assets".into(), ask.attachments.into());
        }
        if let Some(crop) = ask.crop.filter(|name| assets::check_name(name, "").is_ok()) {
            origin.insert("crop_asset".into(), crop.into());
        }
        self.insert(Node {
            id: ask.node_id,
            parent_id: ask.parent_id,
            title,
            markdown: String::new(),
            base_url_source: base_url.is_some().then(|| "inherited".to_string()),
            base_url,
            origin: origin.into(),
            position: ask.position,
            size: ask.size,
            font_scale: 1.,
            collapsed: false,
            is_pending: true,
            read: false,
            created_at: Some(now.to_string()),
            extensions: Map::new(),
            loads: Default::default(),
            history: Default::default(),
        });
        Ok(())
    }

    /// Whether a note can become a question. A note that something branched from has to stay.
    pub fn can_become_question(&self, id: &str) -> bool {
        self.node(id).is_some_and(|node| node.is_note() && !node.is_reaction() && !node.markdown.trim().is_empty()) && self.children(id).next().is_none()
    }

    /// Makes a note the question it asks. A docked note needs a place of its own for the answer.
    pub fn turn_into_question(&mut self, id: &str, question: &str, place: Option<(f64, f64)>, now: &str) {
        let Some(note) = self.nodes.get(id).cloned() else { return };
        let ask = Ask {
            node_id: id.to_string(),
            parent_id: note.parent_id.clone(),
            selected_text: note.origin["selected_text"].as_str().unwrap_or_default().to_string(),
            question: question.to_string(),
            anchor: note.origin["anchor"].clone(),
            is_followup: note.origin["anchor"].is_null(),
            attachments: assets::images_in(question).into_iter().take(assets::MOST_ATTACHMENTS).collect(),
            position: place.unwrap_or(note.position),
            size: note.size,
            ..Default::default()
        };
        self.ask(ask, now).expect("the parent is in the document");
        if let Some(size) = note.size.filter(|_| note.has_fixed_height()) {
            self.resize(id, size);
        }
    }

    /// Adds a note or a finished document.
    pub fn create(&mut self, new: New, now: &str) -> Result<()> {
        let what = if new.is_note { "Note" } else { "Answer" };
        if new.id.is_empty() {
            bail!("Node create id is required");
        }
        if self.nodes.contains_key(&new.id) {
            bail!("Node {} already exists", new.id);
        }
        if new.markdown.trim().is_empty() {
            bail!("{what} markdown is required");
        }
        if let Some(parent) = new.parent_id.as_ref().filter(|parent| !self.nodes.contains_key(*parent)) {
            bail!("Parent node {parent} not found");
        }
        let mut origin = Map::new();
        if new.is_note {
            origin.insert("kind".into(), "note".into());
            if new.is_by_agent {
                origin.insert("author".into(), "agent".into());
            }
            if new.parent_id.is_some() && !new.anchor.is_null() {
                origin.insert("selected_text".into(), new.selected_text.trim().into());
                origin.insert("anchor".into(), anchor::normalize(&new.anchor).unwrap_or_default());
                origin.insert("branch_type".into(), "selection".into());
            }
            if let Some(text) = instruction(new.instruction.as_deref()) {
                origin.insert("instruction".into(), text.into());
            }
        }
        let mut extensions = Map::new();
        if new.is_note && new.is_docked && new.parent_id.is_some() {
            extensions.insert("note".into(), json!({ "docked": true }));
        }
        self.insert(Node {
            id: new.id,
            parent_id: new.parent_id,
            title: new.title.map(|title| title.trim().to_string()).filter(|title| !title.is_empty()).unwrap_or(what.to_string()),
            markdown: blocks::with_ids(&new.markdown),
            base_url: None,
            base_url_source: None,
            origin: if new.is_note { origin.into() } else { Value::Null },
            position: new.position,
            size: new.size,
            font_scale: 1.,
            collapsed: false,
            is_pending: false,
            read: new.is_note,
            created_at: Some(now.to_string()),
            extensions,
            loads: Default::default(),
            history: Default::default(),
        });
        Ok(())
    }

    /// Shows the part of an answer that has arrived. Returns whether it was newer than what was there.
    pub fn progress(&mut self, id: &str, markdown: &str, run: Option<Run>) -> bool {
        if !self.nodes.contains_key(id) {
            return false;
        }
        if let Some(run) = run {
            let replaced = match self.runs.remove(id) {
                Some((last, replaced)) if (last.id == run.id && run.step <= last.step) || replaced.contains(&run.id) => {
                    self.runs.insert(id.to_string(), (last, replaced));
                    return false;
                }
                Some((last, mut replaced)) => {
                    if last.id != run.id {
                        replaced.push(last.id);
                    }
                    replaced
                }
                None => vec![],
            };
            self.runs.insert(id.to_string(), (run, replaced));
        }
        self.node_mut(id).expect("the node exists").markdown = markdown.to_string();
        true
    }

    /// Sets the address that relative links and images of a text start from.
    pub fn set_base(&mut self, id: &str, address: &str) {
        if let (Some(node), Some(address)) = (self.node_mut(id), anchor::web_address(address)) {
            (node.base_url, node.base_url_source) = (Some(address), Some("explicit".to_string()));
        }
    }

    /// Completes an answer.
    pub fn answer(&mut self, id: &str, title: Option<&str>, markdown: Option<&str>, base_url: Option<&str>) {
        self.runs.remove(id);
        self.asking.shift_remove(id);
        if let Some(draft) = self.draft(id)
            && self.node(id).is_some_and(|node| node.is_pending && node.whole_question() == draft)
        {
            self.drafts.shift_remove(id);
        }
        let Some(node) = self.node_mut(id) else { return };
        let was_pending = node.is_pending;
        let title = title.unwrap_or(&node.title).trim();
        node.title = if title.is_empty() { "Untitled" } else { title }.to_string();
        node.markdown = blocks::with_ids(markdown.unwrap_or(&node.markdown));
        if let Some(base_url) = base_url {
            (node.base_url, node.base_url_source) = (Some(base_url.to_string()), Some("explicit".to_string()));
        }
        (node.is_pending, node.read) = (false, false);
        // Nobody has seen the new text yet.
        node.extensions.shift_remove("attention");
        json_canvas::normalize_base(node);
        apply_frontmatter(node);
        if was_pending {
            self.unsettle(id);
        }
    }

    /// Removes nodes and returns them with the places they had.
    pub fn take(&mut self, ids: &[String]) -> Result<Vec<(usize, Arc<Node>)>> {
        if ids.contains(&self.root_id) {
            bail!("The starting document can't be removed");
        }
        ids.iter().for_each(|id| drop(self.runs.remove(id)));
        let mut places: Vec<usize> = ids.iter().filter_map(|id| self.nodes.get_index_of(id)).collect();
        places.sort();
        let mut taken: Vec<_> = places.into_iter().rev().filter_map(|at| Some((at, self.nodes.shift_remove_index(at)?.1))).collect();
        taken.reverse();
        Ok(taken)
    }

    /// Brings back what was taken, at the same places.
    pub fn put_back(&mut self, taken: Vec<(usize, Arc<Node>)>) {
        for (at, node) in taken {
            self.nodes.shift_insert(at.min(self.nodes.len()), node.id.clone(), node);
        }
    }

    pub fn update(&mut self, id: &str, update: Update) {
        let Some(node) = self.node_mut(id) else { return };
        if let Some(title) = update.title.map(|title| title.trim().to_string()).filter(|title| !title.is_empty()) {
            node.title = title;
        }
        if let Some(markdown) = update.markdown.filter(|markdown| node.is_note() && !markdown.trim().is_empty()) {
            node.markdown = blocks::with_ids(&markdown);
        }
        node.position = update.position.unwrap_or(node.position);
        node.size = update.size.or(node.size);
        node.collapsed = update.collapsed.unwrap_or(node.collapsed);
        node.font_scale = update.font_scale.unwrap_or(node.font_scale);
        node.read = update.read.unwrap_or(node.read);
    }

    /// Whether a person can change the text: an answer, or a document that is no PDF, link, file or group. A note has its own field.
    pub fn can_edit_text(&self, id: &str) -> bool {
        self.node(id).is_some_and(|node| ["answer", "document"].contains(&self.kind(node)))
    }

    /// Changes the text of an answer, which keeps the old one as a version, or of a document. Returns whether it is another text.
    pub fn edit_text(&mut self, id: &str, markdown: &str, now: &str) -> bool {
        let words = markdown.trim();
        let Some(node) = self.nodes.get(id).filter(|node| !node.is_pending && !words.is_empty() && node.markdown.trim() != words) else { return false };
        if node.is_ask() {
            return self.edit_answer(id, words, now);
        }
        self.node_mut(id).expect("it was just there").markdown = blocks::with_ids(words);
        self.unsettle_by_words(id);
        true
    }

    /// Gives a card a size that no longer depends on what is in it.
    pub fn resize(&mut self, id: &str, size: (f64, f64)) {
        let Some(node) = self.node_mut(id) else { return };
        node.size = Some(size);
        let mut view = node.extension("canvas").as_object().cloned().unwrap_or_default();
        view.insert(FIXED_HEIGHT.into(), true.into());
        node.extensions.insert("canvas".into(), view.into());
    }

    /// Lets what is in a card decide its height again, up to the one of `size`.
    pub fn fit_to_text(&mut self, id: &str, size: (f64, f64)) {
        let Some(node) = self.node_mut(id) else { return };
        node.size = Some(size);
        let mut view = node.extension("canvas").as_object().cloned().unwrap_or_default();
        view.shift_remove(FIXED_HEIGHT);
        node.extensions.shift_remove("canvas");
        if !view.is_empty() {
            node.extensions.insert("canvas".into(), view.into());
        }
    }

    pub fn set_origin(&mut self, id: &str, origin: Value) {
        if let Some(node) = self.node_mut(id) {
            node.origin = origin;
        }
    }

    /// Replaces everything stored under one name.
    pub fn set_extension(&mut self, id: &str, name: &str, value: Value) {
        let is_name = name.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if let Some(node) = self.node_mut(id).filter(|_| is_name) {
            node.extensions.insert(name.to_string(), value);
        }
    }

    /// Remembers what the person did with a block, such as the option they chose.
    pub fn set_block_state(&mut self, id: &str, block: &str, state: &Map<String, Value>) {
        let Some(node) = self.node_mut(id).filter(|_| !block.is_empty()) else { return };
        let learn = node.extensions.entry("learn").or_insert_with(|| json!({}));
        if !learn.is_object() {
            *learn = json!({});
        }
        if !learn[block].is_object() {
            learn[block] = json!({});
        }
        for (name, value) in state {
            learn[block][name] = value.clone();
        }
    }

    /// Chooses an option of a quiz, or starts the quiz again. The first answer counts until then.
    pub fn choose(&mut self, id: &str, quiz: &str, option: Option<usize>, answer: usize) {
        let Some(node) = self.node(id) else { return };
        let state = &node.extension("learn")[quiz];
        if option.is_some() && state["revealed"] == true {
            return;
        }
        let attempts = state["attempts"].as_u64().unwrap_or(0);
        let next = match option {
            Some(i) => json!({ "attempts": attempts.saturating_add(1), "last": { "option": i, "correct": i == answer }, "revealed": true }),
            None => json!({ "attempts": attempts, "last": state["last"], "revealed": false }),
        };
        self.set_block_state(id, quiz, next.as_object().expect("it was written as an object"));
    }

    /// The same for a quiz whose answer the caller does not know. None if there is no such quiz or option.
    pub(crate) fn answer_quiz(&mut self, id: &str, quiz: &str, option: Option<usize>) -> Option<()> {
        let (_, source) = blocks::sources(&self.node(id)?.markdown).into_iter().find(|(known, _)| known == quiz)?;
        let check = blocks::Check::parse(source.strip_prefix("check\n")?).ok().filter(|check| option.is_none_or(|option| option < check.options.len()))?;
        self.choose(id, quiz, option, check.answer);
        Some(())
    }

    pub fn set_view_state(&mut self, state: &Value) {
        self.view_state = json_canvas::view_state(state);
    }

    /// Files that only the removed nodes and their versions needed.
    pub fn orphaned_assets(&self, removed: &[(usize, Arc<Node>)]) -> Vec<String> {
        let gone = removed.iter().map(|(_, node)| node).chain(versions::hidden_in(removed.iter().map(|(_, node)| node)));
        let mut names: std::collections::BTreeSet<String> = gone.flat_map(|node| assets::references(node)).collect();
        if !names.is_empty() {
            for name in self.nodes.values().flat_map(|node| assets::references(node)).chain(self.hidden_assets()) {
                names.remove(&name);
            }
        }
        names.into_iter().collect()
    }
}

/// A document can say which address it came from.
fn apply_frontmatter(node: &mut Node) {
    if matches!(node.base_url_source.as_deref(), None | Some("inherited"))
        && let Some(address) = anchor::address_in_frontmatter(&node.markdown)
    {
        (node.base_url, node.base_url_source) = (Some(address), Some("frontmatter".to_string()));
    }
}

pub fn point(value: (f64, f64), names: (&str, &str)) -> Value {
    let mut out = Map::new();
    out.insert(names.0.into(), number(value.0));
    out.insert(names.1.into(), number(value.1));
    out.into()
}

#[cfg(test)]
mod tests;
