//! What is saved of a canvas has two parts. The file has the finished content and is complete without the app. The state is everything
//! else: what is unfinished, and what the person has done with the canvas. It belongs to this app, and no file for the person has it.

use super::{
    Canvas, Document,
    change::WROTE,
    json_canvas,
    log::Log,
    proposals::{self, Proposal},
    read::short_digest,
    versions::{self, ARCHIVE, Archive, Asking, Unsettled, VERSIONS, unfinished_in, versions_in},
};
use anyhow::Result;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{collections::HashSet, sync::Arc};

/// What the app knows about a canvas and its file does not.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// Where the person was: the camera, the open document and how far each text is scrolled.
    pub view_state: Value,
    /// Files added to the canvas itself, even before a document uses them.
    pub attachments: HashSet<String>,
    /// The questions that are asked again, and how far each is.
    pub(super) asking: IndexMap<String, Asking>,
    /// Changed words of questions that have no answer to them yet.
    pub(super) drafts: IndexMap<String, String>,
    /// The words in fields that were not sent yet, by the key of each field.
    pub(super) unsent: IndexMap<String, String>,
    /// The passages that have to be found again after the text around them has changed, by the cards that are about them.
    pub(super) unsettled: IndexMap<String, Unsettled>,
    /// The last changes that agents made, to undo them and to know them again.
    pub log: Log,
    /// The changes of agents that wait for the person, by the names that the agents gave them.
    pub(super) proposals: IndexMap<String, Proposal>,
}

/// What a document says about the person and about agents: what was read, what was chosen in a quiz, and which agent wrote it.
const MARKS: [&str; 3] = ["attention", "learn", WROTE];
/// The parts of the state that files had in them before.
const IN_OLD_FILES: [&str; 6] = ["asking", "drafts", "unsent", "unsettled", "changes", "proposals"];
/// What a working copy calls the state beside its content.
const STATE: &str = "state";

/// A canvas as it is on the disk.
#[derive(Clone)]
pub struct Saved {
    pub file: Value,
    pub state: Value,
}

impl Saved {
    /// Separates what is finished from everything else. Nothing else writes a canvas.
    pub fn of(canvas: &Canvas, updated_at: &Value) -> Saved {
        let mut canvas = canvas.clone();
        let transcribing = canvas.rest();
        let root = canvas.root_id.clone();
        let waiting = canvas.take_waiting();
        let mut archive = Archive::with_state();
        let mut place = |documents: &[(usize, Arc<Document>)]| documents.iter().map(|(at, document)| json!([at, archive.place(&canvas, document)])).collect::<Vec<_>>();
        let mut unfinished: HashSet<String> = waiting.iter().map(|(_, document)| document.id.clone()).collect();
        let placed_waiting = place(&waiting);
        let mut kept = Map::new();
        for version in versions_in(canvas.documents.values()) {
            let ids = unfinished_in(&version.branch);
            let below = place(&version.branch.iter().cloned().enumerate().filter(|(_, document)| ids.contains(&document.id)).collect::<Vec<_>>());
            if !below.is_empty() || !version.drafts.is_empty() {
                kept.insert(key(&version.document.id, &version.document.markdown), json!({ "drafts": versions::write_words(&version.drafts), "waiting": below }));
            }
            unfinished.extend(ids);
        }
        let changes = canvas.state.log.write(|document| archive.place(&canvas, document));
        let is_unfinished = |edge: &Value| ["fromNode", "toNode"].iter().any(|end| edge[end].as_str().is_some_and(|id| unfinished.contains(id)));
        let (edges, finished): (Vec<Value>, Vec<Value>) = canvas.edges().cloned().partition(is_unfinished);
        *canvas.edges_mut() = finished;

        let private_title = waiting.iter().find(|(_, document)| document.id == root && document.title == canvas.title).map(|_| std::mem::replace(&mut canvas.title, "Untitled".into()));
        let mut file = json_canvas::write(&canvas, updated_at);
        if !canvas.documents.contains_key(&root) {
            file["commonplace"]["root"] = canvas.documents.keys().next().cloned().unwrap_or_default().into();
        }
        let marks = take_marks(&mut file);
        let state = &canvas.state;
        let state = json!({ "title": private_title, "attachments": state.attachments, "root": root, "view_state": state.view_state, "nodes": archive.nodes(), "edges": edges, "waiting": placed_waiting, "versions": kept, "marks": marks, "transcribing": transcribing,
            "asking": versions::write_asking(&state.asking), "drafts": versions::write_words(&state.drafts), "unsent": versions::write_words(&state.unsent), "unsettled": versions::write_unsettled(&state.unsettled),
            "changes": changes, "proposals": proposals::write(&state.proposals) });
        Saved { file, state }
    }

    /// The working copy of the app, in which both parts are written at once.
    pub fn into_copy(self) -> Value {
        let mut copy = self.file;
        copy["commonplace"][STATE] = self.state;
        copy
    }

    /// A working copy from before has its state between the content.
    pub fn from_copy(mut copy: Value) -> Saved {
        let state = copy.get_mut("commonplace").and_then(Value::as_object_mut).and_then(|meta| meta.shift_remove(STATE));
        let state = state.unwrap_or_else(|| take_old_state(&mut copy));
        Saved { file: copy, state }
    }

    /// A file for the person. One from before still has words that were not sent. Everything else it says about the app is not taken over,
    /// because anybody can have written it.
    pub fn from_file(mut file: Value) -> Saved {
        let state = words_of(take_old_state(&mut file));
        for_each_node(&mut file, |node| {
            if let Some(pdf) = extensions_of(node).and_then(|extensions| extensions.get_mut("pdf")?.as_object_mut()) {
                pdf.shift_remove("convert_request");
                if pdf.get("converting") != Some(&Value::Bool(true)) {
                    pdf.shift_remove("converting");
                    pdf.shift_remove("original_markdown");
                }
            }
        });
        Saved { file, state }
    }

    /// Adds what the app knows about this file. If somebody has changed the file since, only the words of the person still fit.
    pub fn with_state(self, state: Value, is_changed: bool) -> Saved {
        Saved { state: if is_changed { words_of(state) } else { state }, ..self }
    }

    /// Whether the file was written when files still had the state in them.
    pub fn is_old(&self) -> bool {
        self.state.get("view_state").is_some()
    }

    /// The id that the file has in it.
    pub fn file_id(&self) -> Option<&str> {
        self.file["commonplace"]["id"].as_str()
    }

    pub fn open(self) -> Result<Canvas> {
        let Saved { mut file, state } = self;
        let nodes = state["nodes"].as_array().cloned().unwrap_or_default();
        let root = state["root"].as_str().filter(|root| nodes.iter().any(|node| node["id"] == *root));
        if let (Some(root), Some(meta)) = (root, file.get_mut("commonplace").and_then(Value::as_object_mut)) {
            meta.insert("root".into(), root.into());
        }
        put_back(&mut file, &state, nodes.len());
        let (mut canvas, documents) = json_canvas::read_with(file, nodes)?;

        let waiting = placed(&state["waiting"]).filter_map(|(at, place)| Some((at, documents.get(place)?.clone()))).filter(|(_, document)| !canvas.documents.contains_key(&document.id));
        canvas.put_back(waiting.collect());
        if let Some(root) = root.filter(|root| canvas.documents.contains_key(*root)) {
            canvas.root_id = root.to_string();
            if let Some(title) = state["title"].as_str() {
                canvas.title = title.into();
            }
        }
        let ids: HashSet<String> = canvas.documents.keys().cloned().collect();
        // The card that a question is about can be gone from a file that somebody has changed.
        let is_gone = |document: &&mut Arc<Document>| document.parent_id.as_ref().is_some_and(|parent| !ids.contains(parent));
        canvas.documents.values_mut().filter(is_gone).for_each(|document| Arc::make_mut(document).parent_id = None);
        canvas.edges_mut().extend(state["edges"].as_array().into_iter().flatten().cloned());

        let can_go_back = |id: &str| canvas.document(id).is_some_and(|document| !document.history.others.is_empty());
        let asking = entries(&state["asking"]).filter_map(|(id, asking)| Some((id.clone(), versions::read_asking(asking)?)));
        let asking = asking.filter(|(id, asking)| ids.contains(id) && (asking.state != versions::State::Running || can_go_back(id))).collect();
        canvas.state = State {
            attachments: state["attachments"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect(),
            view_state: json_canvas::view_state(&state["view_state"]),
            asking,
            drafts: versions::read_words(&state["drafts"]),
            unsent: versions::read_words(&state["unsent"]),
            unsettled: entries(&state["unsettled"]).map(|(id, unsettled)| (id.clone(), versions::read_unsettled(unsettled))).collect(),
            log: Log::read(&state["changes"], &documents),
            proposals: proposals::read(&state["proposals"]),
        };
        if state["unsettled"].is_null() {
            ids.iter().for_each(|id| canvas.look_by_words(id));
        }
        let transcribing = canvas.rest();
        for id in transcribing.iter().map(String::as_str).chain(state["transcribing"].as_array().into_iter().flatten().filter_map(Value::as_str)) {
            canvas.begin_transcription(id, true);
        }
        Ok(canvas)
    }
}

/// Whether the person has written something that only the state has.
pub fn has_words(state: &Value) -> bool {
    let has_some = |name: &str| state[name].as_array().is_some_and(|items| !items.is_empty()) || entries(&state[name]).next().is_some();
    ["waiting", "versions", "drafts", "unsent"].into_iter().any(has_some) || entries(&state["proposals"]).any(|(_, proposal)| proposal["edited"].is_string())
}

/// Leaves only what the person wrote and did. Changes of agents and questions that go out by themselves rest on the exact text.
fn words_of(mut state: Value) -> Value {
    let Some(parts) = state.as_object_mut() else { return Value::Null };
    for name in ["asking", "unsettled", "changes", "proposals", "transcribing"] {
        parts.shift_remove(name);
    }
    for mark in parts.get_mut("marks").and_then(Value::as_object_mut).into_iter().flat_map(Map::values_mut) {
        mark.as_object_mut().map(|mark| mark.shift_remove(WROTE));
    }
    state
}

fn entries(value: &Value) -> impl Iterator<Item = (&String, &Value)> {
    value.as_object().into_iter().flatten()
}

/// Pairs of a place among other documents and a place among the documents of the state.
fn placed(value: &Value) -> impl Iterator<Item = (usize, usize)> {
    value.as_array().into_iter().flatten().filter_map(|pair| Some((pair[0].as_u64()? as usize, pair[1].as_u64()? as usize)))
}

/// Names a document with the text it has. Versions have the same id, and what a person did with a text says nothing about another one.
fn key(id: &str, markdown: &str) -> String {
    format!("{id} {}", short_digest([markdown]))
}

fn key_of(node: &Value) -> String {
    key(node["id"].as_str().unwrap_or_default(), node["text"].as_str().unwrap_or_default())
}

fn nodes_of(file: &mut Value) -> impl Iterator<Item = &mut Value> {
    file.get_mut("nodes").and_then(Value::as_array_mut).into_iter().flatten()
}

fn extensions_of(node: &mut Value) -> Option<&mut Map<String, Value>> {
    node.get_mut("commonplace")?.get_mut("extensions")?.as_object_mut()
}

/// What a file keeps about the versions of all its documents.
fn archive_of(file: &mut Value) -> Option<&mut Map<String, Value>> {
    nodes_of(file).find_map(|node| extensions_of(node)?.get_mut(ARCHIVE)?.as_object_mut())
}

/// Does the same with every document of a file, also with those in versions.
fn for_each_node(file: &mut Value, mut change: impl FnMut(&mut Value)) {
    nodes_of(file).for_each(&mut change);
    archive_of(file).and_then(|archive| archive.get_mut("nodes")?.as_array_mut()).into_iter().flatten().for_each(change);
}

fn take_marks(file: &mut Value) -> Map<String, Value> {
    let mut marks = Map::new();
    for_each_node(file, |node| {
        let key = key_of(node);
        for name in MARKS {
            if let Some(mark) = extensions_of(node).and_then(|extensions| extensions.shift_remove(name)) {
                marks.entry(key.clone()).or_insert_with(|| json!({}))[name] = mark;
            }
        }
    });
    marks
}

/// Gives the documents of a file their marks, and their versions what is unfinished in them. `count` documents of the state come before
/// those of the file, so the versions name theirs by later places.
fn put_back(file: &mut Value, state: &Value, count: usize) {
    let keys: Vec<String> = archive_of(file).and_then(|archive| archive.get("nodes")?.as_array()).into_iter().flatten().map(key_of).collect();
    let later = |place: &mut Value| {
        if let Some(known) = place.as_u64() {
            *place = (known.saturating_add(count as u64)).into();
        }
    };
    for_each_node(file, |node| {
        let marks = entries(&state["marks"][key_of(node)]).map(|(name, mark)| (name.clone(), mark.clone())).collect::<Vec<_>>();
        if !marks.is_empty() && let Some(meta) = node.get_mut("commonplace").and_then(Value::as_object_mut) {
            let extensions = meta.entry("extensions").or_insert_with(|| json!({}));
            extensions.as_object_mut().into_iter().for_each(|extensions| extensions.extend(marks.clone()));
        }
        let versions = extensions_of(node).and_then(|extensions| extensions.get_mut(VERSIONS)?.get_mut("others")?.as_array_mut());
        for version in versions.into_iter().flatten().filter(|version| version.is_object()) {
            let kept = version["node"].as_u64().and_then(|place| keys.get(place as usize)).map(|key| &state["versions"][key]);
            later(&mut version["node"]);
            let Some(branch) = version.get_mut("branch").and_then(Value::as_array_mut) else { continue };
            branch.iter_mut().for_each(later);
            let Some(kept) = kept.filter(|kept| kept.is_object()) else { continue };
            placed(&kept["waiting"]).for_each(|(at, place)| branch.insert(at.min(branch.len()), place.into()));
            version["drafts"] = kept["drafts"].clone();
        }
    });
}

/// Files had the state in them before it belonged to the app.
fn take_old_state(file: &mut Value) -> Value {
    let mut state = Map::new();
    if let Some(view) = file.get_mut("commonplace").and_then(Value::as_object_mut).and_then(|meta| meta.shift_remove("view_state")) {
        state.insert("view_state".into(), view);
    }
    state.insert("marks".into(), take_marks(file).into());
    if let Some(archive) = archive_of(file) {
        state.extend(IN_OLD_FILES.into_iter().filter_map(|name| Some((name.to_string(), archive.shift_remove(name)?))));
        // The changes name their documents by the places in this list.
        if state.get("changes").and_then(Value::as_array).is_some_and(|changes| !changes.is_empty()) {
            state.insert("nodes".into(), archive.get("nodes").cloned().unwrap_or_default());
        }
    }
    state.into()
}

impl Canvas {
    /// Ends everything that only goes on while the app runs, as if it had ended now. A new answer that is not complete gives way to the one
    /// before it, and a PDF gets its own text back. Returns the PDFs that still wait for an agent to write their text.
    pub(super) fn rest(&mut self) -> Vec<String> {
        let running: Vec<_> = self.state.asking.iter().filter(|(_, asking)| asking.state == versions::State::Running).map(|(id, _)| id.clone()).collect();
        for id in running {
            self.give_up_version(&id);
        }
        let transcribing: Vec<(String, bool)> = self.documents.values().filter(|document| document.is_transcribing()).map(|document| (document.id.clone(), document.extension("pdf")["convert_request"] == true)).collect();
        transcribing.iter().for_each(|(id, _)| self.end_transcription(id, false));
        transcribing.into_iter().filter(|(_, is_wanted)| *is_wanted).map(|(id, _)| id).collect()
    }

    /// Takes out the questions without an answer, with everything below them.
    fn take_waiting(&mut self) -> Vec<(usize, Arc<Document>)> {
        let ids = unfinished_in(self.documents.values());
        let waiting = self.documents.values().cloned().enumerate().filter(|(_, document)| ids.contains(&document.id)).collect();
        self.documents.retain(|id, _| !ids.contains(id));
        waiting
    }

    /// Notes that a model or an agent starts to write the text of a PDF. The text of the PDF waits there in case it fails.
    pub fn begin_transcription(&mut self, id: &str, is_for_agent: bool) {
        let Some(document) = self.document_mut(id) else { return };
        let original = document.markdown.clone();
        let Some(pdf) = document.extensions.get_mut("pdf").and_then(Value::as_object_mut) else { return };
        for (name, value) in [("converting", true.into()), ("converted", false.into()), ("original_markdown", original.into())] {
            pdf.insert(name.into(), value);
        }
        if is_for_agent {
            pdf.insert("convert_request".into(), true.into());
        }
    }

    /// The text is complete, or the PDF gets its own text back.
    pub fn end_transcription(&mut self, id: &str, is_complete: bool) {
        let Some(document) = self.document_mut(id) else { return };
        let Some(pdf) = document.extensions.get_mut("pdf").and_then(Value::as_object_mut) else { return };
        pdf.insert("converted".into(), is_complete.into());
        pdf.shift_remove("converting");
        pdf.shift_remove("convert_request");
        if let Some(Value::String(original)) = pdf.shift_remove("original_markdown").filter(|_| !is_complete) {
            document.markdown = original;
        }
        if is_complete {
            self.answer(id, None, None, None);
        }
    }
}

impl Document {
    pub fn is_transcribing(&self) -> bool {
        let pdf = self.extension("pdf");
        pdf["version"] == 2 && pdf["converting"] == true
    }
}

/// A canvas as the app keeps it, and back.
#[cfg(test)]
pub(crate) fn write(canvas: &Canvas, updated_at: &Value) -> Value {
    Saved::of(canvas, updated_at).into_copy()
}

#[cfg(test)]
pub(crate) fn read(copy: Value) -> Result<Canvas> {
    Saved::from_copy(copy).open()
}

#[cfg(test)]
mod tests;
