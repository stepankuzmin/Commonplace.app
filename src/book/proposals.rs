//! Changes that wait for the person. Only the app can apply one, and no tool can. They are saved in the state, so they are still
//! there after the app has quit.

use super::{
    Canvas, Document,
    change::{Work, finish, in_the_way, names_any, prepare, text, touched},
    fold,
    log::digest,
    read::state,
    tools::{Refusal, clean_id},
};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{collections::{BTreeMap, HashSet}, sync::Arc};

/// The most changes that may wait in one canvas.
const MOST: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Proposal {
    /// What the agent sent.
    pub args: Value,
    pub by: String,
    /// The cards that the change is about, with the names of the states that the person is shown.
    base: BTreeMap<String, String>,
    /// The questions that had no answer when the agent suggested this.
    waiting: Vec<String>,
    /// The words that the person gave a finding before applying it.
    edited: Option<String>,
}

impl Proposal {
    /// What happens if the person agrees: what the agent sent, with the person's own words for a finding.
    fn wanted(&self) -> Value {
        let mut args = self.args.clone();
        if let (Some(words), Some(action)) = (&self.edited, args["actions"].as_array_mut().and_then(|actions| actions.iter_mut().find(|action| action["op"] == "compact"))) {
            action["text"] = words.clone().into();
        }
        args
    }
}

/// One thing that a change does, for the person: what it is about, and the words before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub title: String,
    pub before: String,
    pub after: String,
}

fn named(document: &Document) -> String {
    format!("“{}”", if document.title.is_empty() { "Untitled" } else { &document.title })
}

/// What was chosen in each quiz of a card. Options count from 1.
fn quiz_words(state: &Value) -> String {
    let chosen = |quiz: &Value| quiz["last"]["option"].as_u64().filter(|_| quiz["revealed"] == true).map(|option| option + 1);
    let words = state.as_object().into_iter().flatten().map(|(id, quiz)| format!("{id}: {}", chosen(quiz).map_or("no answer".into(), |option| format!("option {option}"))));
    words.collect::<Vec<_>>().join(", ")
}

impl Canvas {
    pub fn proposals(&self) -> &IndexMap<String, Proposal> {
        &self.state.proposals
    }

    /// The states of the cards that a change is about.
    fn states_for(&self, args: &Value, waiting: &[String]) -> BTreeMap<String, String> {
        // The question that asked for a finding gets its answer while the finding waits. For every other change an answer matters.
        let is_finding = args["actions"].as_array().into_iter().flatten().all(|action| action["op"] == "compact");
        self.documents.values().filter(|document| touched(self, args, &document.id) && !(is_finding && waiting.contains(&document.id))).map(|document| (document.id.clone(), state(document))).collect()
    }

    /// Keeps a change until the person decides.
    pub(super) fn propose(&mut self, operation: &str, args: &Value, by: &str) -> Result<Value, Refusal> {
        if self.state.proposals.len() >= MOST {
            return Err(Refusal::new("busy", format!("{MOST} changes already wait for the person in this canvas.")));
        }
        let waiting: Vec<String> = self.documents.values().filter(|document| document.is_pending).map(|document| document.id.clone()).collect();
        let base = self.states_for(args, &waiting);
        self.state.proposals.insert(operation.to_string(), Proposal { args: args.clone(), by: by.to_string(), base, waiting, edited: None });
        Ok(told(operation))
    }

    /// What an agent gets for a call that already waits.
    pub(super) fn waits(&self, operation: &str, args: &Value) -> Result<Option<Value>, Refusal> {
        match self.state.proposals.get(operation) {
            Some(proposal) if digest(&proposal.args) == digest(args) => Ok(Some(told(operation))),
            Some(_) => Err(Refusal::new("invalid_action", format!("Another change already has the operation_id {operation}. Use a new one."))),
            None => Ok(None),
        }
    }

    /// Suggests something that only the open app can do.
    pub fn propose_for_app(&mut self, args: &Value, by: &str) -> Result<Value, Refusal> {
        let operation = text(args, "operation_id").unwrap_or_default();
        if let Some(result) = self.repeated(operation, args)?.map_or_else(|| self.waits(operation, args), |result| Ok(Some(result)))? {
            return Ok(result);
        }
        let action = &args["action"];
        for name in ["id", "parent"] {
            if let Some(id) = text(action, name).map(clean_id).filter(|id| self.document(id).is_none()) {
                return Err(Refusal::new("missing_source", format!("The canvas has no card {id}.")));
            }
        }
        if let (Some(parent), Some(quote)) = (text(action, "parent"), text(action, "quote"))
            && !self.documents[&clean_id(parent)].markdown.contains(quote.trim())
        {
            return Err(Refusal::new("missing_source", format!("Card {parent} does not have these words: {quote}")));
        }
        self.propose(operation, args, by)
    }

    /// Takes the waiting thing for the app that the person has agreed to. The app does it then.
    pub fn take_for_app(&mut self, operation: &str, now: &str) -> Option<Value> {
        let proposal = self.state.proposals.get(operation).filter(|proposal| proposal.args["action"].is_object())?.clone();
        self.state.proposals.shift_remove(operation);
        self.note_decided(operation, &proposal.args, &proposal.by, now, json!({ "status": "agreed", "operation_id": operation, "message": "The person agreed, and the app does it." }));
        Some(proposal.args["action"].clone())
    }

    /// Says to the person what the app would do.
    fn describe_for_app(&self, action: &Value) -> Step {
        let card = |name: &str| text(action, name).and_then(|id| self.document(&clean_id(id)));
        let name = card("id").or(card("parent")).map(named).unwrap_or_default();
        let (title, after) = match text(action, "op").unwrap_or_default() {
            "ask" => (format!("Ask the model about {name}"), [text(action, "quote").map(|quote| format!("“{quote}”")), text(action, "question").map(str::to_string)].into_iter().flatten().collect::<Vec<_>>().join("\n")),
            "rewrite" => match text(action, "scope").unwrap_or("one") {
                "one" => (format!("Rewrite the answer {name}"), String::new()),
                "siblings" => (format!("Rewrite the answer {name} and every other one about the same document"), String::new()),
                "branch" => (format!("Rewrite the answer {name} and every one below it"), String::new()),
                _ => ("Rewrite every answer of this canvas".into(), String::new()),
            },
            "stop" => (format!("Stop the answer to {name}"), String::new()),
            "retry" if action["text_only"] == true => (format!("Retry {name} without its pictures"), String::new()),
            "retry" => (format!("Retry {name}"), String::new()),
            "convert_note" => (format!("Ask the note {name}"), text(action, "question").or(card("id").map(|note| note.markdown.as_str())).unwrap_or_default().to_string()),
            "pdf" if action["do"] == "stop" => (format!("Stop the transcription of {name}"), String::new()),
            "pdf" => (format!("Write the transcription of {name} with a model"), String::new()),
            "allow_pictures" => (format!("Load web images in {name}"), String::new()),
            "reload" => ("Read the file of this canvas again".into(), String::new()),
            _ => ("Save this canvas to another file".into(), text(action, "path").unwrap_or_default().to_string()),
        };
        Step { title, before: String::new(), after }
    }

    /// What a waiting change would do now, or why it cannot happen any more.
    pub fn preview(&self, operation: &str) -> Result<Vec<Step>, Refusal> {
        let proposal = self.state.proposals.get(operation).ok_or_else(|| Refusal::new("missing_source", "This change does not wait any more."))?;
        if proposal.args["action"].is_object() {
            return Ok(vec![self.describe_for_app(&proposal.args["action"])]);
        }
        let Work { canvas: after, .. } = prepare(self, &proposal.wanted(), &proposal.by, "", proposal.waiting.clone())?;
        let mut steps = vec![];
        if self.title != after.title {
            steps.push(Step { title: "Rename the canvas".into(), before: self.title.clone(), after: after.title.clone() });
        }
        let mut arranged = 0;
        for (id, document) in &self.documents {
            let Some(now) = after.documents.get(id) else {
                steps.push(Step { title: format!("Remove {}", named(document)), before: document.markdown.clone(), after: String::new() });
                continue;
            };
            let count = steps.len();
            let (fields, new_fields) = (self.json_fields().get(id), after.json_fields().get(id));
            if fields != new_fields {
                // The text of these cards is one of the fields.
                let names = ["background", "backgroundStyle", "color"];
                let value = |fields: Option<&Value>, name: &str| fields.and_then(|fields| text(fields, name)).unwrap_or_default().to_string();
                let changed = names.into_iter().filter(|name| value(fields, name) != value(new_fields, name));
                steps.extend(changed.map(|name| Step { title: format!("Change the {} of {}", if name == "color" { name } else { "background" }, named(now)), before: value(fields, name), after: value(new_fields, name) }));
            }
            if Arc::ptr_eq(document, now) {
                continue;
            }
            if document.title != now.title {
                steps.push(Step { title: format!("Rename {}", named(document)), before: document.title.clone(), after: now.title.clone() });
            }
            if document.markdown != now.markdown {
                steps.push(Step { title: format!("Rewrite {}", named(now)), before: document.markdown.clone(), after: now.markdown.clone() });
            }
            let part = |document: &Document, name: &str| match name {
                "base address" => document.base_url.clone().unwrap_or_default(),
                "quiz" => Some(document.extension("learn")).filter(|state| !state.is_null()).map(quiz_words).unwrap_or_default(),
                name => document.origin[if name == "passage" { "selected_text" } else { name }].as_str().unwrap_or_default().to_string(),
            };
            let parts = ["question", "instruction", "passage", "base address", "quiz"].into_iter().filter(|name| part(document, name) != part(now, name));
            steps.extend(parts.map(|name| Step { title: format!("Change the {name} of {}", named(now)), before: part(document, name), after: part(now, name) }));
            if document.parent_id != now.parent_id {
                let parent = |canvas: &Canvas, document: &Document| document.parent_id.as_deref().and_then(|parent| canvas.document(parent)).map(named).unwrap_or_default();
                steps.push(Step { title: format!("Put {} below another card", named(now)), before: parent(self, document), after: parent(&after, now) });
            }
            arranged += usize::from(steps.len() == count);
        }
        for document in after.documents.values().filter(|document| !self.documents.contains_key(&document.id)) {
            let step = |title: String, after: String| Step { title, before: String::new(), after };
            let Some(target) = document.parent_id.as_ref().and_then(|parent| after.document(parent)).filter(|_| document.is_finding()) else {
                steps.push(step(format!("Add {}", named(document)), document.markdown.clone()));
                continue;
            };
            let sources: Vec<String> = after.sources(&document.id).into_iter().map(|source| source.id).collect();
            let names = |ids: &[String]| ids.iter().filter_map(|id| after.document(id)).map(named).collect::<Vec<_>>().join(", ");
            steps.push(step(format!("Bring back into {}", named(target)), document.markdown.clone()));
            steps.push(step("Made from".into(), names(&sources)));
            // Whoever confirms this should know what it leaves out.
            let left: Vec<String> = sources.iter().flat_map(|id| after.branch(id)).filter(|id| !sources.contains(id) && !after.was_waiting(&document.id, id)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
            if !left.is_empty() {
                steps.push(step("Not included".into(), names(&left)));
            }
        }
        let ends = |canvas: &Canvas, edge: &Value| ["fromNode", "toNode"].map(|end| edge[end].as_str().and_then(|id| canvas.document(id)).map(named).unwrap_or_default()).join(" to ");
        let only_in = |these: &Canvas, those: &Canvas, verb: &str| {
            let edges = these.references().filter(|edge| !those.references().any(|other| other["id"] == edge["id"]));
            // A connection of a card that goes away goes with it.
            let stay = edges.filter(|edge| ["fromNode", "toNode"].iter().all(|end| edge[end].as_str().is_some_and(|id| those.document(id).is_some())));
            stay.map(|edge| Step { title: format!("{verb} the connection from {}", ends(these, edge)), before: String::new(), after: edge["label"].as_str().unwrap_or_default().to_string() }).collect::<Vec<_>>()
        };
        let describe = |canvas: &Canvas, edge: &Value| {
            let style = ["color", "fromSide", "toSide", "fromEnd", "toEnd"].into_iter().filter_map(|name| Some(format!("{name} {}", text(edge, name)?)));
            [Some(ends(canvas, edge)), text(edge, "label").map(str::to_string)].into_iter().flatten().chain(style).collect::<Vec<_>>().join(", ")
        };
        for edge in self.references() {
            if let Some(now) = after.references().find(|now| now["id"] == edge["id"]).filter(|now| describe(&after, now) != describe(self, edge)) {
                steps.push(Step { title: "Change a connection".into(), before: describe(self, edge), after: describe(&after, now) });
            }
        }
        steps.extend(only_in(self, &after, "Remove"));
        steps.extend(only_in(&after, self, "Add"));
        if arranged > 0 {
            steps.push(Step { title: if arranged == 1 { "Arrange a card".into() } else { format!("Arrange {arranged} cards") }, before: String::new(), after: String::new() });
        }
        Ok(steps)
    }

    /// Does what the person has agreed to. Returns the ids of the cards that are different now. If a card that this is about has
    /// changed since the person was shown the change, nothing happens, and the next preview is about the card as it is now.
    pub fn approve(&mut self, operation: &str, now: &str) -> Result<Vec<String>, Refusal> {
        self.approve_with(operation, now, |_| {})
    }

    /// The same, and collapses the branches that a finding was made from.
    pub fn approve_and_collapse(&mut self, operation: &str, now: &str) -> Result<Vec<String>, Refusal> {
        let branches = self.compacted(operation);
        self.approve_with(operation, now, |canvas| branches.iter().for_each(|id| fold::set_collapsed(canvas, id, fold::Scope::Branch, true)))
    }

    /// The words of a finding that waits. None for every other change.
    pub fn proposed_finding(&self, operation: &str) -> Option<String> {
        let wanted = self.state.proposals.get(operation)?.wanted();
        wanted["actions"].as_array()?.iter().find(|action| action["op"] == "compact").and_then(|action| text(action, "text")).map(str::to_string)
    }

    /// Takes the person's own words for a finding that waits. Without any words, the ones before stay.
    pub fn edit_proposed_finding(&mut self, operation: &str, words: &str) {
        if let Some(proposal) = self.state.proposals.get_mut(operation).filter(|_| !words.trim().is_empty()) {
            proposal.edited = Some(words.trim().to_string());
        }
    }

    /// The first cards of the branches that a waiting change brings back into a card above them.
    pub fn compacted(&self, operation: &str) -> Vec<String> {
        let actions = self.state.proposals.get(operation).and_then(|proposal| proposal.args["actions"].as_array());
        let compact = actions.into_iter().flatten().filter(|action| action["op"] == "compact");
        let sources = compact.flat_map(|action| action["sources"].as_array().into_iter().flatten().filter_map(Value::as_str).map(move |id| (clean_id(id), clean_id(text(action, "target").unwrap_or_default()))));
        sources.filter(|(id, target)| self.document(id).is_some_and(|document| document.parent_id.as_ref() == Some(target))).map(|(id, _)| id).collect()
    }

    fn approve_with(&mut self, operation: &str, now: &str, more: impl FnOnce(&mut Canvas)) -> Result<Vec<String>, Refusal> {
        let proposal = self.state.proposals.get(operation).cloned().ok_or_else(|| Refusal::new("missing_source", "This change does not wait any more."))?;
        let states = self.states_for(&proposal.args, &proposal.waiting);
        if states != proposal.base {
            self.state.proposals[operation].base = states;
            return Err(Refusal::new("conflict", "The canvas has changed since. Look at the change again."));
        }
        if let Some(id) = in_the_way(self, &proposal.args) {
            return Err(Refusal::new("busy", format!("Wait for the answer of {}, or finish what you do with it.", self.document(id).map(named).unwrap_or_default())));
        }
        let mut work = prepare(self, &proposal.wanted(), &proposal.by, now, proposal.waiting.clone())?;
        work.canvas.state.proposals.shift_remove(operation);
        more(&mut work.canvas);
        let result = finish(self, work, &proposal.args, now, true);
        Ok(result["changed"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect())
    }

    /// Drops a change that the person does not want. The agent hears it if it asks again.
    pub fn discard(&mut self, operation: &str, now: &str) {
        if let Some(proposal) = self.state.proposals.shift_remove(operation) {
            self.note_decided(operation, &proposal.args, &proposal.by, now, json!({ "status": "discarded", "operation_id": operation, "message": "The person did not want this change." }));
        }
    }

    /// Drops the changes that name a card that is gone for good, because they cannot happen any more. The agent hears it if it asks again.
    /// Words that the person wrote for a finding are only the person's to throw away.
    pub(super) fn drop_proposals_about(&mut self, gone: &HashSet<String>, now: &str) {
        let is_about = |proposal: &Proposal| proposal.edited.is_none() && names_any(&proposal.args, gone);
        for operation in self.state.proposals.iter().filter(|(_, proposal)| is_about(proposal)).map(|(operation, _)| operation.clone()).collect::<Vec<_>>() {
            self.discard(&operation, now);
        }
    }
}

pub(super) fn write(proposals: &IndexMap<String, Proposal>) -> Map<String, Value> {
    proposals.iter().map(|(operation, proposal)| (operation.clone(), json!({ "args": proposal.args, "by": proposal.by, "base": proposal.base, "waiting": proposal.waiting, "edited": proposal.edited }))).collect()
}

/// What an agent sent, in the names that the tools have now. Files from before still have the old ones.
fn renamed(args: &Value) -> Value {
    let mut args = Value::from_iter(args.as_object().into_iter().flatten().map(|(name, value)| (if name == "book" { "canvas" } else { name }.to_string(), value.clone())));
    let rename = |action: &mut Value| match action["op"].as_str() {
        Some("rename_book") => action["op"] = "rename_canvas".into(),
        Some("regenerate") => action["op"] = "rewrite".into(),
        Some("fold") => action["op"] = "collapse".into(),
        Some("pdf") if action["do"] == "convert" => action["do"] = "transcribe".into(),
        _ => (),
    };
    args.get_mut("actions").and_then(Value::as_array_mut).into_iter().flatten().for_each(rename);
    args.get_mut("action").into_iter().for_each(rename);
    args
}

pub(super) fn read(value: &Value) -> IndexMap<String, Proposal> {
    let read = |raw: &Value| {
        let base = raw["base"].as_object()?.iter().map(|(id, state)| Some((id.clone(), state.as_str()?.to_string()))).collect::<Option<_>>()?;
        let edited = text(raw, "edited").map(str::to_string);
        Some(Proposal { edited, args: Some(&raw["args"]).filter(|args| args["actions"].is_array() || args["action"].is_object()).map(renamed)?, by: text(raw, "by")?.to_string(), base, waiting: raw["waiting"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() })
    };
    value.as_object().into_iter().flatten().filter_map(|(operation, raw)| Some((operation.clone(), read(raw)?))).collect()
}

fn told(operation: &str) -> Value {
    json!({ "status": "needs_confirmation", "operation_id": operation, "message": "The person decides in the app. Nothing has changed yet. Send the same call again to hear what they decided." })
}

#[cfg(test)]
mod tests;
