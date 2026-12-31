//! A canvas: a tree of documents that is saved as JSON Canvas, and every change that can be made to it.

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
/// Its name in what a document says about its card.
const FIXED_HEIGHT: &str = "fixed_height";

/// The quick questions the app comes with, and what they ask for.
pub const QUICK_QUESTIONS: [(&str, &str, &str); 3] = [("explain", "Explain", "Explain this further."), ("eli5", "ELI5", "Explain like I'm five."), ("deeper", "Go deeper", "Go one level deeper.")];

/// One document of the canvas: a starting document, an answer or a note.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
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
    /// The pictures from the web that this text may load. No part of the canvas.
    pub loads: loads::Loads,
    /// The other versions of a question and its answer.
    pub history: versions::History,
}

impl Document {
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
        text("question").or_else(|| text("lens").map(|quick_question| QUICK_QUESTIONS.iter().find(|(key, ..)| *key == quick_question).map_or(quick_question, |(_, label, _)| label)))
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
    pub document_id: String,
    /// None asks about the whole canvas.
    pub parent_id: Option<String>,
    pub selected_text: String,
    pub question: String,
    pub quick_question: Option<String>,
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

/// What only the window knows about a canvas that is open. No part of the canvas.
#[derive(Clone, Debug, Default)]
pub struct Live {
    /// How tall each card is with its text, by its id.
    pub heights: HashMap<String, f32>,
    /// The cards that the person writes in or holds now.
    pub busy: HashSet<String>,
    /// The cards with an answer that is arriving.
    pub answering: HashSet<String>,
    /// The states that agents were told about lately, by their revisions. They share the documents with the canvas.
    pub seen: Vec<(String, IndexMap<String, Arc<Document>>)>,
}

#[derive(Clone, Debug)]
pub struct Canvas {
    pub id: String,
    pub title: String,
    pub root_id: String,
    pub created_at: Value,
    pub updated_at: Value,
    /// The id that the file has in it. The app may know the canvas by another one.
    pub(crate) file_id: Option<String>,
    /// The working copy this canvas was read from. Never written into the file.
    pub(crate) copy_stamp: Option<String>,
    /// Where the person was: the camera, the open document and how far each text is scrolled.
    pub view_state: Value,
    /// Documents are shared with copies of the canvas, so that saving a copy costs little.
    pub documents: IndexMap<String, Arc<Document>>,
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

impl PartialEq for Canvas {
    fn eq(&self, other: &Canvas) -> bool {
        let is_same_text = self.id == other.id && self.title == other.title && self.root_id == other.root_id && self.created_at == other.created_at && self.documents == other.documents;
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

impl Canvas {
    /// A new canvas with its starting document.
    pub fn new(title: &str, markdown: &str, base_url: Option<&str>) -> Canvas {
        let now = ids::now();
        let base = base_url.and_then(anchor::web_address);
        let mut root = Document {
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
        Canvas {
            id: ids::whimsical(),
            title: title.to_string(),
            root_id: root.id.clone(),
            created_at: now.clone().into(),
            updated_at: now.into(),
            file_id: None,
            copy_stamp: None,
            view_state: Value::Null,
            documents: IndexMap::from([(root.id.clone(), Arc::new(root))]),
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

    pub fn document(&self, id: &str) -> Option<&Document> {
        self.documents.get(id).map(|document| &**document)
    }

    fn document_mut(&mut self, id: &str) -> Option<&mut Document> {
        self.documents.get_mut(id).map(Arc::make_mut)
    }

    fn insert(&mut self, document: Document) {
        if self.documents.is_empty() {
            self.root_id = document.id.clone();
        }
        self.documents.insert(document.id.clone(), Arc::new(document));
    }

    pub fn children<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a Document> {
        self.documents.values().map(|document| &**document).filter(move |document| document.parent_id.as_deref() == Some(id))
    }

    /// A document and everything below it.
    pub fn branch(&self, id: &str) -> Vec<String> {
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

    /// The documents from the start of the tree to this one.
    pub fn trail(&self, id: &str) -> Vec<&Document> {
        let mut path: Vec<&Document> = vec![];
        let mut next = self.document(id);
        while let Some(document) = next.filter(|document| !path.iter().any(|known| known.id == document.id)) {
            path.push(document);
            next = document.parent_id.as_deref().and_then(|parent| self.document(parent));
        }
        path.reverse();
        path
    }

    /// Adds an empty card that waits for its answer.
    pub fn ask(&mut self, ask: Ask, now: &str) -> Result<()> {
        let context = ask.parent_id.as_deref().unwrap_or(&self.root_id);
        let parent = self.document(context);
        let starts_canvas = self.documents.is_empty() && ask.parent_id.is_none();
        if parent.is_none() && !starts_canvas {
            bail!("Parent document {context} not found");
        }
        if ask.document_id.is_empty() {
            bail!("Branch request node_id is required");
        }
        let base_url = parent.and_then(|parent| parent.base_url.as_deref()).and_then(anchor::web_address);
        let is_on_canvas = ask.parent_id.is_none();
        let selected_text = if is_on_canvas { "" } else { ask.selected_text.trim() };
        let question = ask.question.trim();
        let quick_question = ask.quick_question.as_deref().map(str::trim).filter(|quick_question| *quick_question == "custom" || QUICK_QUESTIONS.iter().any(|(key, ..)| key == quick_question));
        let title = match quick_question {
            Some(quick_question) => QUICK_QUESTIONS.iter().find(|(key, ..)| *key == quick_question).map_or("Custom question", |(_, label, _)| label).to_string(),
            None if !question.is_empty() => shorten(question, 48),
            None if !ask.attachments.is_empty() => "Pasted image".to_string(),
            None => "…".to_string(),
        };
        let mut origin = Map::new();
        origin.insert("selected_text".into(), selected_text.into());
        origin.insert("question".into(), question.into());
        // The request for a first document has no place for pictures.
        if starts_canvas && ask.attachments.is_empty() {
            origin.insert("web_root_question".into(), question.into());
        }
        origin.insert("lens".into(), quick_question.into());
        if let Some(text) = instruction(ask.instruction.as_deref()).filter(|_| quick_question.is_some()) {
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
        self.insert(Document {
            id: ask.document_id,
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
        self.document(id).is_some_and(|document| document.is_note() && !document.is_reaction() && !document.markdown.trim().is_empty()) && self.children(id).next().is_none()
    }

    /// Makes a note the question it asks. A docked note needs a place of its own for the answer.
    pub fn turn_into_question(&mut self, id: &str, question: &str, place: Option<(f64, f64)>, now: &str) {
        let Some(note) = self.documents.get(id).cloned() else { return };
        let ask = Ask {
            document_id: id.to_string(),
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
        self.ask(ask, now).expect("the parent is in the canvas");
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
        if self.documents.contains_key(&new.id) {
            bail!("Node {} already exists", new.id);
        }
        if new.markdown.trim().is_empty() {
            bail!("{what} markdown is required");
        }
        if let Some(parent) = new.parent_id.as_ref().filter(|parent| !self.documents.contains_key(*parent)) {
            bail!("Parent document {parent} not found");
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
        self.insert(Document {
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
        if !self.documents.contains_key(id) {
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
        self.document_mut(id).expect("the document exists").markdown = markdown.to_string();
        true
    }

    /// Sets the address that relative links and images of a text start from.
    pub fn set_base(&mut self, id: &str, address: &str) {
        if let (Some(document), Some(address)) = (self.document_mut(id), anchor::web_address(address)) {
            (document.base_url, document.base_url_source) = (Some(address), Some("explicit".to_string()));
        }
    }

    /// Completes an answer.
    pub fn answer(&mut self, id: &str, title: Option<&str>, markdown: Option<&str>, base_url: Option<&str>) {
        self.runs.remove(id);
        self.asking.shift_remove(id);
        if let Some(draft) = self.draft(id)
            && self.document(id).is_some_and(|document| document.is_pending && document.whole_question() == draft)
        {
            self.drafts.shift_remove(id);
        }
        let Some(document) = self.document_mut(id) else { return };
        let was_pending = document.is_pending;
        let title = title.unwrap_or(&document.title).trim();
        document.title = if title.is_empty() { "Untitled" } else { title }.to_string();
        document.markdown = blocks::with_ids(markdown.unwrap_or(&document.markdown));
        if let Some(base_url) = base_url {
            (document.base_url, document.base_url_source) = (Some(base_url.to_string()), Some("explicit".to_string()));
        }
        (document.is_pending, document.read) = (false, false);
        // Nobody has seen the new text yet.
        document.extensions.shift_remove("attention");
        json_canvas::normalize_base(document);
        apply_frontmatter(document);
        if was_pending {
            self.unsettle(id);
        }
    }

    /// Removes documents and returns them with the places they had.
    pub fn take(&mut self, ids: &[String]) -> Result<Vec<(usize, Arc<Document>)>> {
        if ids.contains(&self.root_id) {
            bail!("The starting document can't be removed");
        }
        ids.iter().for_each(|id| drop(self.runs.remove(id)));
        let mut places: Vec<usize> = ids.iter().filter_map(|id| self.documents.get_index_of(id)).collect();
        places.sort();
        let mut taken: Vec<_> = places.into_iter().rev().filter_map(|at| Some((at, self.documents.shift_remove_index(at)?.1))).collect();
        taken.reverse();
        Ok(taken)
    }

    /// Brings back what was taken, at the same places.
    pub fn put_back(&mut self, taken: Vec<(usize, Arc<Document>)>) {
        for (at, document) in taken {
            self.documents.shift_insert(at.min(self.documents.len()), document.id.clone(), document);
        }
    }

    pub fn update(&mut self, id: &str, update: Update) {
        let Some(document) = self.document_mut(id) else { return };
        if let Some(title) = update.title.map(|title| title.trim().to_string()).filter(|title| !title.is_empty()) {
            document.title = title;
        }
        if let Some(markdown) = update.markdown.filter(|markdown| document.is_note() && !markdown.trim().is_empty()) {
            document.markdown = blocks::with_ids(&markdown);
        }
        document.position = update.position.unwrap_or(document.position);
        document.size = update.size.or(document.size);
        document.collapsed = update.collapsed.unwrap_or(document.collapsed);
        document.font_scale = update.font_scale.unwrap_or(document.font_scale);
        document.read = update.read.unwrap_or(document.read);
    }

    /// Whether a person can change the text: an answer, or a document that is no PDF, link, file or group. A note has its own field.
    pub fn can_edit_text(&self, id: &str) -> bool {
        self.document(id).is_some_and(|document| ["answer", "document"].contains(&self.kind(document)))
    }

    /// Changes the text of an answer, which keeps the old one as a version, or of a document. Returns whether it is another text.
    pub fn edit_text(&mut self, id: &str, markdown: &str, now: &str) -> bool {
        let words = markdown.trim();
        let Some(document) = self.documents.get(id).filter(|document| !document.is_pending && !words.is_empty() && document.markdown.trim() != words) else { return false };
        if document.is_ask() {
            return self.edit_answer(id, words, now);
        }
        self.document_mut(id).expect("it was just there").markdown = blocks::with_ids(words);
        self.unsettle_by_words(id);
        true
    }

    /// Gives a card a size that no longer depends on what is in it.
    pub fn resize(&mut self, id: &str, size: (f64, f64)) {
        let Some(document) = self.document_mut(id) else { return };
        document.size = Some(size);
        let mut view = document.extension("canvas").as_object().cloned().unwrap_or_default();
        view.insert(FIXED_HEIGHT.into(), true.into());
        document.extensions.insert("canvas".into(), view.into());
    }

    /// Lets what is in a card decide its height again, up to the one of `size`.
    pub fn fit_to_text(&mut self, id: &str, size: (f64, f64)) {
        let Some(document) = self.document_mut(id) else { return };
        document.size = Some(size);
        let mut view = document.extension("canvas").as_object().cloned().unwrap_or_default();
        view.shift_remove(FIXED_HEIGHT);
        document.extensions.shift_remove("canvas");
        if !view.is_empty() {
            document.extensions.insert("canvas".into(), view.into());
        }
    }

    pub fn set_origin(&mut self, id: &str, origin: Value) {
        if let Some(document) = self.document_mut(id) {
            document.origin = origin;
        }
    }

    /// Replaces everything stored under one name.
    pub fn set_extension(&mut self, id: &str, name: &str, value: Value) {
        let is_name = name.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-');
        if let Some(document) = self.document_mut(id).filter(|_| is_name) {
            document.extensions.insert(name.to_string(), value);
        }
    }

    /// Remembers what the person did with a block, such as the option they chose.
    pub fn set_block_state(&mut self, id: &str, block: &str, state: &Map<String, Value>) {
        let Some(document) = self.document_mut(id).filter(|_| !block.is_empty()) else { return };
        let learn = document.extensions.entry("learn").or_insert_with(|| json!({}));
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
        let Some(document) = self.document(id) else { return };
        let state = &document.extension("learn")[quiz];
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
        let (_, source) = blocks::sources(&self.document(id)?.markdown).into_iter().find(|(known, _)| known == quiz)?;
        let check = blocks::Check::parse(source.strip_prefix("check\n")?).ok().filter(|check| option.is_none_or(|option| option < check.options.len()))?;
        self.choose(id, quiz, option, check.answer);
        Some(())
    }

    pub fn set_view_state(&mut self, state: &Value) {
        self.view_state = json_canvas::view_state(state);
    }

    /// Files that only the removed documents and their versions needed.
    pub fn orphaned_assets(&self, removed: &[(usize, Arc<Document>)]) -> Vec<String> {
        let gone = removed.iter().map(|(_, document)| document).chain(versions::hidden_in(removed.iter().map(|(_, document)| document)));
        let mut names: std::collections::BTreeSet<String> = gone.flat_map(|document| assets::references(document)).collect();
        if !names.is_empty() {
            for name in self.documents.values().flat_map(|document| assets::references(document)).chain(self.hidden_assets()) {
                names.remove(&name);
            }
        }
        names.into_iter().collect()
    }
}

/// A document can say which address it came from.
fn apply_frontmatter(document: &mut Document) {
    if matches!(document.base_url_source.as_deref(), None | Some("inherited"))
        && let Some(address) = anchor::address_in_frontmatter(&document.markdown)
    {
        (document.base_url, document.base_url_source) = (Some(address), Some("frontmatter".to_string()));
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
