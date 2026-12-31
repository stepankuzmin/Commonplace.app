//! Changes that an agent makes to a canvas. It sends several actions at once, and either all of them happen or none.

use super::{
    Canvas, CHILD_SIZE, New, Document, Update, anchor, assets, fold, json_canvas,
    layout::{NOTE_SIZE, Rect, arrange},
    loads,
    log::Change,
    read::{self, short_digest, state},
    tools::{Refusal, clean_id},
    versions::Field,
};
use serde_json::{Map, Value, json};
use std::{collections::{HashMap, HashSet}, sync::Arc};

/// The name under which a card keeps which agent wrote its words.
pub(super) const WROTE: &str = "wrote";
/// The most cards on top of each other that a result names.
const MOST_OVERLAPS: usize = 8;

/// Remembers that an agent wrote the words that a card has now. Other words later are not from the agent any more.
fn mark(document: &mut Document, by: &str) {
    document.extensions.insert(WROTE.into(), json!({ "by": by, "title": loads::digest(&document.title), "text": loads::digest(&document.markdown) }));
}

/// Whether this agent wrote the title or the text that a card has now. In doubt, a person did.
fn wrote(document: &Document, by: &str, part: &str) -> bool {
    let words = if part == "title" { &document.title } else { &document.markdown };
    let mark = document.extension(WROTE);
    mark["by"] == by && mark[part] == loads::digest(words)
}

fn invalid(message: impl Into<String>) -> Refusal {
    Refusal::new("invalid_action", message)
}

/// The changed copy of a canvas, and what the actions of one call share.
pub(super) struct Work<'a> {
    pub canvas: Canvas,
    by: &'a str,
    now: &'a str,
    /// Whether an action changes what a person wrote, or takes something away.
    needs_approval: bool,
    /// The questions that had no answer when the agent sent this. The one that asked for the change is among them, so no finding is made from them.
    waiting: Vec<String>,
    /// Makes the ids of new cards, so that a repeated call would make the same ones.
    seed: String,
    /// The cards that this call added, by the names that the agent gave them.
    aliases: HashMap<String, String>,
    added: Vec<String>,
}

pub(super) fn text<'a>(action: &'a Value, name: &str) -> Option<&'a str> {
    action[name].as_str()
}

fn number(action: &Value, name: &str) -> f64 {
    action[name].as_f64().unwrap_or_default()
}

fn frame_of(area: &Value) -> Option<Rect> {
    area.is_object().then(|| Rect { x: number(area, "x") as f32, y: number(area, "y") as f32, w: number(area, "width") as f32, h: number(area, "height") as f32 })
}

impl Work<'_> {
    /// The id of a card that an action names, by its own name or by the one that this call gave it.
    fn id(&self, action: &Value, name: &str) -> Result<String, Refusal> {
        let wanted = clean_id(text(action, name).unwrap_or_default());
        let id = self.aliases.get(&wanted).cloned().unwrap_or(wanted);
        if self.canvas.document(&id).is_none() {
            return Err(Refusal::new("missing_source", format!("The canvas has no card {id}.")));
        }
        Ok(id)
    }

    fn document(&self, id: &str) -> &Document {
        &self.canvas.documents[id]
    }

    /// The cards that a scope means, without docked notes, which have no place.
    fn scope(&self, id: &str, scope: &str) -> Vec<String> {
        match scope {
            "card" => vec![id.to_string()],
            _ => self.canvas.branch(id).into_iter().filter(|below| (scope == "branch" || below != id) && !self.document(below).is_docked()).collect(),
        }
    }

    /// Whether the agent changes its own words. Those of anybody else wait for the person.
    fn is_own(&mut self, id: &str, part: &str) -> bool {
        let is_own = wrote(self.document(id), self.by, part);
        self.needs_approval |= !is_own;
        is_own
    }

    fn apply(&mut self, action: &Value) -> Result<(), Refusal> {
        match text(action, "op").unwrap_or_default() {
            "add" => self.add(action),
            "react" => self.react(action),
            "rename" => {
                let id = self.id(action, "id")?;
                let is_own = self.is_own(&id, "title");
                self.canvas.update(&id, Update { title: text(action, "title").map(str::to_string), ..Default::default() });
                if is_own {
                    self.mark(&id, "title");
                }
                Ok(())
            }
            "edit" => self.edit(action),
            "move" => {
                let id = self.id(action, "id")?;
                let by = (number(action, "dx"), number(action, "dy"));
                for id in self.scope(&id, text(action, "scope").unwrap_or("card")) {
                    let (x, y) = self.document(&id).position;
                    self.canvas.update(&id, Update { position: Some((x + by.0, y + by.1)), ..Default::default() });
                    fold::translate(&mut self.canvas, &id, by);
                }
                Ok(())
            }
            "resize" => {
                let id = self.id(action, "id")?;
                let size = (number(action, "width"), number(action, "height"));
                self.canvas.live.heights.remove(&id);
                self.canvas.resize(&id, size);
                Ok(())
            }
            "collapse" => {
                let id = self.id(action, "id")?;
                let scope = match text(action, "scope").unwrap_or("card") {
                    "branch" => fold::Scope::Branch,
                    "children" => fold::Scope::Children,
                    _ => fold::Scope::Card,
                };
                fold::set_collapsed(&mut self.canvas, &id, scope, action["closed"] == true);
                Ok(())
            }
            "tidy" => {
                let id = self.id(action, "id")?;
                self.canvas.tidy_branch(&id);
                Ok(())
            }
            "link" => {
                let (from, to) = (self.id(action, "source")?, self.id(action, "target")?);
                let id = format!("link-{}", short_digest([self.seed.as_str(), &self.canvas.edges().count().to_string()]));
                let mut link = json!({ "id": id, "fromNode": from, "toNode": to, "commonplace": { "role": "reference", "by": self.by } });
                if let Some(label) = text(action, "label") {
                    link["label"] = label.into();
                }
                self.canvas.edges_mut().push(link);
                Ok(())
            }
            "scale" => {
                let id = self.id(action, "id")?;
                self.canvas.update(&id, Update { font_scale: Some(number(action, "factor")), ..Default::default() });
                Ok(())
            }
            "attention" => {
                let id = self.id(action, "id")?;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_millis() as u64);
                self.canvas.set_extension(&id, "attention", json!({ "seen_at": if action["seen"] == true { now } else { 0 } }));
                Ok(())
            }
            "pin" => self.pin(action),
            "remove" => self.remove(action),
            "compact" => self.compact(action),
            "unlink" => {
                self.needs_approval = true;
                let id = clean_id(text(action, "edge").unwrap_or_default());
                if !self.canvas.references().any(|edge| edge["id"] == id) {
                    return Err(Refusal::new("missing_source", format!("The canvas has no connection {id}.")));
                }
                self.canvas.edges_mut().retain(|edge| edge["id"] != id);
                Ok(())
            }
            "reparent" => self.reparent(action),
            "revise" => self.revise(action),
            "fork" => self.fork(action),
            "undock" => {
                let id = self.id(action, "id")?;
                if !self.document(&id).is_docked() {
                    return Err(invalid(format!("Card {id} is no margin note.")));
                }
                self.canvas.set_extension(&id, "note", json!({}));
                self.canvas.update(&id, Update { position: Some((number(action, "x"), number(action, "y"))), ..Default::default() });
                Ok(())
            }
            "reanchor" => {
                let id = self.id(action, "id")?;
                let parent = self.document(&id).parent_id.clone().filter(|_| self.document(&id).origin.is_object()).ok_or_else(|| invalid(format!("Card {id} is about no other card.")))?;
                // The passage of a question is the person's, also when the agent wrote the answer.
                self.needs_approval |= self.document(&id).is_ask();
                self.is_own(&id, "text");
                self.set_passage(&id, &parent, text(action, "quote").unwrap_or_default())
            }
            "version" => {
                self.needs_approval = true;
                let id = self.id(action, "id")?;
                let wanted = clean_id(text(action, "version").unwrap_or_default());
                let place = self.canvas.versions(&id).iter().position(|document| read::version(document) == wanted);
                let place = place.ok_or_else(|| Refusal::new("missing_source", format!("Card {id} has no version {wanted}.")))?;
                self.canvas.show_version(&id, place).map_err(|error| Refusal::new("conflict", error.to_string()))
            }
            "quiz" => {
                self.needs_approval = true;
                let id = self.id(action, "id")?;
                let option = action["option"].as_u64().map(|option| option as usize);
                self.canvas.answer_quiz(&id, text(action, "block").unwrap_or_default(), option).ok_or_else(|| Refusal::new("missing_source", "The card has no such quiz or option."))
            }
            "draft" => {
                let id = self.id(action, "id")?;
                let words = text(action, "text").unwrap_or_default();
                let is_question = text(action, "field") == Some("question");
                if is_question && !self.document(&id).is_ask() {
                    return Err(invalid(format!("Card {id} is no question.")));
                }
                // Words that the person has begun to write stay.
                if if is_question { self.canvas.draft(&id).is_some() } else { !self.canvas.unsent(Field::Below(&id)).is_empty() } {
                    return Err(Refusal::new("busy", format!("The person has written something at card {id} that is not sent yet.")));
                }
                if is_question {
                    self.canvas.set_draft(&id, Some(words));
                } else {
                    self.canvas.set_unsent(Field::Below(&id), words);
                }
                Ok(())
            }
            "attach" => {
                let id = self.id(action, "id")?;
                let name = text(action, "name").unwrap_or_default();
                let mut names = assets::attachments(&self.document(&id).origin["attachment_assets"]);
                if !self.document(&id).is_ask() || !assets::is_image(name) || names.len() == assets::MOST_ATTACHMENTS {
                    return Err(invalid(format!("Only a question takes images, and at most {}.", assets::MOST_ATTACHMENTS)));
                }
                self.needs_approval = true;
                names.push(name.to_string());
                self.canvas.document_mut(&id).and_then(|document| document.origin.as_object_mut()).ok_or_else(|| invalid("This card has no question."))?.insert("attachment_assets".into(), names.into());
                Ok(())
            }
            "rename_canvas" => {
                self.needs_approval = true;
                self.canvas.title = text(action, "title").unwrap_or_default().trim().to_string();
                Ok(())
            }
            op => Err(invalid(format!("There is no action {op}."))),
        }
    }

    fn mark(&mut self, id: &str, part: &str) {
        let by = self.by;
        let Some(document) = self.canvas.document_mut(id) else { return };
        // The agent may have written only one of the two.
        let other = if part == "title" { "text" } else { "title" };
        let is_other_own = wrote(document, by, other);
        mark(document, by);
        if !is_other_own {
            document.extensions[WROTE].as_object_mut().expect("it was just written").shift_remove(other);
        }
    }

    fn insert(&mut self, new: New, action: &Value) -> Result<String, Refusal> {
        let id = format!("agent-{}", short_digest([self.seed.as_str(), &self.added.len().to_string()]));
        self.canvas.create(New { id: id.clone(), is_by_agent: true, ..new }, self.now).map_err(|error| invalid(error.to_string()))?;
        mark(self.canvas.document_mut(&id).expect("it was just added"), self.by);
        if let Some(alias) = text(action, "alias")
            && self.aliases.insert(alias.to_string(), id.clone()).is_some()
        {
            return Err(invalid(format!("Two cards have the alias {alias}.")));
        }
        self.added.push(id.clone());
        Ok(id)
    }

    /// Lets a new note be about words of its document. The window looks for their place, because only it knows the text as it is shown.
    fn set_passage(&mut self, id: &str, parent: &str, quote: &str) -> Result<(), Refusal> {
        if !self.document(parent).markdown.contains(quote.trim()) {
            return Err(Refusal::new("missing_source", format!("Card {parent} does not have these words: {quote}")));
        }
        let document = self.canvas.document_mut(id).expect("it was just added");
        let origin = document.origin.as_object_mut().expect("a note has an origin");
        origin.extend([("selected_text".to_string(), quote.trim().into()), ("anchor".into(), Value::Null), ("branch_type".into(), "selection".into())]);
        self.canvas.look_by_words(id);
        Ok(())
    }

    fn add(&mut self, action: &Value) -> Result<(), Refusal> {
        let parent = action.get("parent").map(|_| self.id(action, "parent")).transpose()?;
        let (is_note, is_docked) = (text(action, "kind") == Some("note"), action["dock"] == true);
        if is_docked && (parent.is_none() || !is_note) || action.get("quote").is_some() && (parent.is_none() || !is_note) {
            return Err(invalid("Only a note with a parent can be docked or have a quote."));
        }
        let area = frame_of(&action["box"]);
        let (w, h) = if is_note && parent.is_none() { NOTE_SIZE } else { (CHILD_SIZE.0.into(), CHILD_SIZE.1.into()) };
        let place = || parent.as_ref().and_then(|parent| self.canvas.place_below(parent)).unwrap_or_else(|| self.canvas.place_beside_all());
        let new = New {
            title: text(action, "title").map(str::to_string),
            markdown: text(action, "text").unwrap_or_default().trim().to_string(),
            is_note,
            is_docked,
            position: area.map_or_else(place, |area| (area.x.into(), area.y.into())),
            size: Some(area.map_or((w, h), |area| (area.w.into(), area.h.into()))),
            parent_id: parent.clone(),
            ..Default::default()
        };
        let id = self.insert(new, action)?;
        match (text(action, "quote"), parent) {
            (Some(quote), Some(parent)) => self.set_passage(&id, &parent, quote),
            _ => Ok(()),
        }
    }

    fn react(&mut self, action: &Value) -> Result<(), Refusal> {
        let parent = self.id(action, "parent")?;
        let new = New { parent_id: Some(parent.clone()), markdown: text(action, "glyph").unwrap_or_default().into(), is_note: true, is_docked: true, ..Default::default() };
        let id = self.insert(new, action)?;
        self.canvas.set_extension(&id, "note", json!({ "docked": true, "reaction": true }));
        self.set_passage(&id, &parent, text(action, "quote").unwrap_or_default())
    }

    fn edit(&mut self, action: &Value) -> Result<(), Refusal> {
        let id = self.id(action, "id")?;
        let is_own = self.is_own(&id, "text");
        let words = text(action, "text").unwrap_or_default().trim();
        if self.document(&id).is_pending {
            return Err(Refusal::new("busy", format!("Card {id} waits for its answer.")));
        }
        self.canvas.edit_text(&id, words, self.now);
        if is_own {
            self.mark(&id, "text");
        }
        Ok(())
    }

    /// Brings what a part of a branch says back into a card above it, as a note in the margin of that card.
    fn compact(&mut self, action: &Value) -> Result<(), Refusal> {
        self.needs_approval = true;
        let target = self.id(action, "target")?;
        let named: Vec<String> = action["sources"].as_array().into_iter().flatten().map(|id| self.id(&json!({ "id": id }), "id")).collect::<Result<_, _>>()?;
        let is_branch = text(action, "scope") == Some("branch");
        if is_branch && named.len() != 1 {
            return Err(invalid("Scope branch takes one source, the first card of the branch."));
        }
        let sources = if is_branch { self.canvas.branch(&named[0]).into_iter().filter(|id| !self.waiting.contains(id)).collect() } else { named.clone() };
        let is_double = sources.iter().enumerate().any(|(at, id)| sources[..at].contains(id));
        // Every source hangs on the target or on another source, so the finding skips nothing without a word.
        let hangs = |id: &String| self.document(id).parent_id.as_ref().is_some_and(|parent| *parent == target || sources.contains(parent));
        if is_double || sources.contains(&target) || !sources.iter().all(hangs) {
            return Err(invalid("The sources must be cards below the target, each directly below the target or below another source."));
        }
        let new = New { parent_id: Some(target), markdown: text(action, "text").unwrap_or_default().trim().into(), title: Some("Finding".into()), is_note: true, is_docked: true, ..Default::default() };
        let id = self.insert(new, action)?;
        // The person confirms these words, and then they are not the agent's alone.
        self.canvas.document_mut(&id).expect("it was just added").extensions.shift_remove(WROTE);
        let waiting = std::mem::take(&mut self.waiting);
        self.canvas.set_sources(&id, &sources, is_branch.then_some(&*named[0]), &waiting);
        self.waiting = waiting;
        Ok(())
    }

    /// Takes a card away with everything below it. Words that somebody began to write there stay in the canvas until the change cannot be undone any more.
    fn remove(&mut self, action: &Value) -> Result<(), Refusal> {
        self.needs_approval = true;
        let id = self.id(action, "id")?;
        let ids = self.canvas.branch(&id);
        self.canvas.remove_documents(&ids)
    }

    /// Makes a card from an older version, with other words. The version stays.
    fn fork(&mut self, action: &Value) -> Result<(), Refusal> {
        let id = self.id(action, "id")?;
        let wanted = clean_id(text(action, "version").unwrap_or_default());
        let version = self.canvas.versions(&id).into_iter().find(|document| read::version(document) == wanted).cloned();
        let version = version.ok_or_else(|| Refusal::new("missing_source", format!("Card {id} has no version {wanted}.")))?;
        let place = version.parent_id.as_ref().and_then(|parent| self.canvas.place_below(parent)).unwrap_or_else(|| self.canvas.place_beside_all());
        let title = text(action, "title").unwrap_or(&version.title).to_string();
        let new = New { title: Some(title), markdown: text(action, "text").unwrap_or_default().into(), parent_id: version.parent_id.clone(), position: place, size: version.size, ..Default::default() };
        let new = self.insert(new, action)?;
        self.canvas.set_extension(&new, "derived_from", json!({ "id": id, "version": wanted }));
        Ok(())
    }

    /// Changes one field of a card or a connection that is not its text or its title.
    fn revise(&mut self, action: &Value) -> Result<(), Refusal> {
        let (field, value) = (text(action, "field").unwrap_or_default(), text(action, "value").unwrap_or_default().trim());
        let target = clean_id(text(action, "target").unwrap_or_default());
        let target = self.aliases.get(&target).cloned().unwrap_or(target);
        let is_right = match field {
            "color" => value.len() == 1 && ('1'..='6').contains(&value.chars().next().unwrap_or_default()) || value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|byte| byte.is_ascii_hexdigit()),
            "fromSide" | "toSide" => ["left", "right", "top", "bottom"].contains(&value),
            "fromEnd" | "toEnd" => ["arrow", "none"].contains(&value),
            "backgroundStyle" => ["cover", "ratio", "repeat"].contains(&value),
            "url" | "base_url" => anchor::web_address(value).is_some(),
            "file" | "background" => assets::check_name(value, "The file").is_ok(),
            "subpath" => value.starts_with('#'),
            "fromNode" | "toNode" => self.canvas.document(value).is_some(),
            _ => true,
        };
        if !is_right {
            return Err(invalid(format!("{value} is no value for {field}.")));
        }
        if self.canvas.document(&target).is_some() { self.revise_card(&target, field, value) } else { self.revise_link(&target, field, value) }
    }

    fn revise_card(&mut self, id: &str, field: &str, value: &str) -> Result<(), Refusal> {
        let wrong = || invalid(format!("Card {id} has no field {field}."));
        let fields: &[&str] = match self.canvas.json_type(id) {
            "link" => &["url", "color"],
            "file" => &["file", "subpath", "color"],
            "group" => &["label", "background", "backgroundStyle", "color"],
            _ if self.document(id).is_ask() => &["question", "instruction", "base_url", "color"],
            _ => &["base_url", "color"],
        };
        if !fields.contains(&field) {
            return Err(wrong());
        }
        match field {
            // A color arranges cards and says nothing.
            "color" => {}
            // The question is the person's, also when the agent wrote the answer.
            "question" | "instruction" => self.needs_approval = true,
            _ => {
                self.is_own(id, "text");
            }
        }
        match field {
            "question" => self.canvas.document_mut(id).ok_or_else(wrong)?.set_question(value),
            "instruction" => drop(self.canvas.document_mut(id).and_then(|document| document.origin.as_object_mut()).ok_or_else(wrong)?.insert("instruction".into(), value.into())),
            "base_url" => self.canvas.set_base(id, value),
            _ => self.canvas.set_json_field(id, field, value),
        }
        Ok(())
    }

    fn revise_link(&mut self, id: &str, field: &str, value: &str) -> Result<(), Refusal> {
        if !["label", "color", "fromNode", "toNode", "fromSide", "toSide", "fromEnd", "toEnd"].contains(&field) {
            return Err(invalid(format!("A connection has no field {field}.")));
        }
        if !self.canvas.references().any(|edge| edge["id"] == id) {
            return Err(Refusal::new("missing_source", format!("The canvas has no card or connection {id}.")));
        }
        let by = self.by;
        let edge = self.canvas.edges_mut().iter_mut().find(|edge| edge["id"] == id).expect("it was just found");
        let is_own = edge["commonplace"]["by"] == by;
        edge[field] = value.into();
        if !edge["commonplace"].is_object() {
            edge["commonplace"] = json!({});
        }
        // With other ends, it must not begin to say which card is the parent.
        edge["commonplace"]["role"] = "reference".into();
        self.needs_approval |= !is_own && field != "color";
        Ok(())
    }

    fn reparent(&mut self, action: &Value) -> Result<(), Refusal> {
        self.needs_approval = true;
        let (id, parent) = (self.id(action, "id")?, self.id(action, "parent")?);
        if id == self.canvas.root_id || self.canvas.branch(&id).contains(&parent) {
            return Err(invalid(format!("Card {id} cannot be below card {parent}.")));
        }
        let before = self.document(&id).parent_id.clone();
        let mut has_connection = false;
        for edge in self.canvas.edges_mut().iter_mut().filter(|edge| edge["toNode"] == id && !json_canvas::is_reference(edge)) {
            // The first connection says which card is the parent, also when another app reads the file. The others only refer to this card.
            if !has_connection && before.as_ref().is_some_and(|before| edge["fromNode"] == **before) {
                (edge["fromNode"], has_connection) = (parent.clone().into(), true);
            } else {
                if !edge["commonplace"].is_object() {
                    edge["commonplace"] = json!({});
                }
                edge["commonplace"]["role"] = "reference".into();
            }
        }
        self.canvas.document_mut(&id).expect("it was just found").parent_id = Some(parent);
        Ok(())
    }

    fn pin(&mut self, action: &Value) -> Result<(), Refusal> {
        let id = self.id(action, "id")?;
        let document = self.document(&id);
        if document.is_docked() {
            return Err(invalid("A docked note cannot be pinned."));
        }
        let mut view: Map<String, Value> = document.extension("canvas").as_object().cloned().unwrap_or_default();
        view.shift_remove("pin");
        if action["pinned"] == true {
            let own = self.canvas.frame(document);
            let area = frame_of(&action["box"]).unwrap_or(Rect { x: 80., y: 80., w: own.w, h: own.h });
            view.insert("pin".into(), json!({ "x": area.x, "y": area.y, "scale": 1, "w": area.w, "h": area.h }));
        }
        self.canvas.set_extension(&id, "canvas", view.into());
        Ok(())
    }
}

impl Canvas {
    /// Remembers that an agent wrote the words of a card, so that it can change them later.
    pub fn wrote(&mut self, id: &str, by: &str) {
        if let Some(document) = self.document_mut(id) {
            mark(document, by);
        }
    }

    /// Puts everything below a card in order. The card itself stays where it is.
    pub fn tidy_branch(&mut self, root: &str) {
        let ids: Vec<String> = self.branch(root).into_iter().filter(|id| !self.documents[id].is_docked()).collect();
        // A stack that opens later must not take the cards back to where they were before.
        fold::forget_stacks_of(self, &ids);
        let mut frames: Vec<Rect> = ids.iter().map(|id| self.frame(&self.documents[id])).collect();
        let place = |id: Option<&String>| ids.iter().position(|known| Some(known) == id);
        let mut children: Vec<Vec<usize>> = vec![vec![]; ids.len()];
        for (at, id) in ids.iter().enumerate().skip(1) {
            if let Some(parent) = place(self.documents[id].parent_id.as_ref()) {
                children[parent].push(at);
            }
        }
        let is_followup: Vec<bool> = ids.iter().map(|id| self.documents[id].is_followup()).collect();
        let start = (f64::from(frames[0].x), f64::from(frames[0].y));
        for card in arrange(0, &mut frames, &children, &is_followup) {
            let place = (start.0 + f64::from(frames[card].x), start.1 + f64::from(frames[card].y));
            self.update(&ids[card], Update { position: Some(place), ..Default::default() });
        }
    }

    /// The cards that these ones lie on.
    fn overlaps(&self, ids: &[String]) -> Vec<Value> {
        let changed: Vec<&Document> = ids.iter().filter_map(|id| self.document(id)).filter(|document| !document.is_docked()).collect();
        let mut found = vec![];
        for card in changed {
            let frame = self.frame(card);
            let is_new = |other: &&Document| other.id != card.id && !(ids.contains(&other.id) && other.id < card.id);
            found.extend(self.placed().filter(is_new).filter(|other| self.json_type(&other.id) != "group" && self.frame(other).intersects(&frame)).map(|other| json!([card.id, other.id])));
        }
        found.truncate(MOST_OVERLAPS);
        found
    }

    /// The cards that are not as they were in an earlier state of the canvas. None if nobody remembers that state.
    pub(super) fn changed_since(&self, revision: &str) -> Option<Vec<String>> {
        let (_, before) = self.live.seen.iter().find(|(known, _)| known == revision)?;
        let is_same = |a: &Arc<Document>, b: &Arc<Document>| Arc::ptr_eq(a, b) || state(a) == state(b);
        let changed = self.documents.iter().filter(|(id, document)| before.get(*id).is_none_or(|before| !is_same(document, before))).map(|(id, _)| id.clone());
        let gone = before.keys().filter(|id| !self.documents.contains_key(*id)).cloned();
        Some(changed.chain(gone).collect())
    }

    /// Remembers the state that an agent was told about, to know later what has changed since.
    pub fn remember(&mut self, revision: &str) {
        const MOST: usize = 16;
        if self.live.seen.iter().any(|(known, _)| known == revision) {
            return;
        }
        self.live.seen.push((revision.to_string(), self.documents.clone()));
        let extra = self.live.seen.len().saturating_sub(MOST);
        self.live.seen.drain(..extra);
    }
}

/// The ids that an action names.
fn named(action: &Value) -> impl Iterator<Item = String> {
    let sources = action["sources"].as_array().into_iter().flatten().filter_map(Value::as_str);
    ["id", "parent", "source", "target"].into_iter().filter_map(|name| text(action, name)).chain(sources).map(clean_id)
}

/// Whether a call names one of these cards. What only the app can do comes as one action.
pub(super) fn names_any(args: &Value, cards: &HashSet<String>) -> bool {
    actions_of(args).iter().chain(args.get("action")).flat_map(named).any(|id| cards.contains(&id))
}

/// Says to the person what an agent did.
fn describe(actions: &[Value]) -> String {
    let mut counts: Vec<(&str, &str, usize)> = vec![];
    for action in actions {
        let (verb, thing) = match text(action, "op").unwrap_or_default() {
            "add" if text(action, "kind") == Some("note") => ("added", "note"),
            "add" => ("added", "card"),
            "react" => ("added", "reaction"),
            "edit" => ("rewrote", "card"),
            "rename" => ("renamed", "card"),
            "link" => ("added", "connection"),
            "pin" => ("pinned", "card"),
            "collapse" => (if action["closed"] == true { "collapsed" } else { "expanded" }, "card"),
            "remove" => ("removed", "card"),
            "unlink" => ("removed", "connection"),
            "reparent" => ("moved", "card"),
            "rename_canvas" => ("renamed", "canvas"),
            "revise" | "reanchor" | "version" | "quiz" | "attach" => ("changed", "card"),
            "fork" => ("added", "card"),
            "compact" => ("brought back", "finding"),
            "draft" => ("drafted", "question"),
            _ => ("arranged", "card"),
        };
        match counts.iter_mut().find(|(known, what, _)| *known == verb && *what == thing) {
            Some((.., count)) => *count += 1,
            None => counts.push((verb, thing, 1)),
        }
    }
    let parts: Vec<String> = counts.into_iter().map(|(verb, thing, count)| if count == 1 { format!("{verb} a {thing}") } else { format!("{verb} {count} {thing}s") }).collect();
    parts.join(", ")
}

fn actions_of(args: &Value) -> &[Value] {
    args["actions"].as_array().map_or(&[], Vec::as_slice)
}

/// Whether the actions of a call are about this card, by its name or because it is in a branch that they change.
pub(super) fn touched(canvas: &Canvas, args: &Value, id: &str) -> bool {
    touch(canvas, &actions_of(args).iter().collect::<Vec<_>>(), id)
}

fn touch(canvas: &Canvas, actions: &[&Value], id: &str) -> bool {
    let is_wide = |action: &&Value| matches!(text(action, "op"), Some("tidy" | "remove" | "reparent" | "version")) || matches!(text(action, "scope"), Some("children" | "branch"));
    let is_named = |action: &&Value| named(action).any(|named| named == id);
    // A finding is about the branch of its sources, and not about everything below the card that gets it.
    let is_target = |action: &Value, id: &str| action["op"] == "compact" && text(action, "target").map(clean_id).as_deref() == Some(id);
    let is_below = |action: &Value| named(action).filter(|named| !is_target(action, named)).any(|named| canvas.trail(id).iter().any(|above| above.id == named));
    actions.iter().any(is_named) || actions.iter().copied().filter(is_wide).any(is_below)
}

/// The card that keeps a call from happening now. The person's own work keeps everything away. An answer that is arriving can move with
/// its branch, but its words and its card must stay. A finding only adds a note, so nothing at its sources is in its way.
pub(super) fn in_the_way<'a>(canvas: &'a Canvas, args: &Value) -> Option<&'a str> {
    let changing: Vec<&Value> = actions_of(args).iter().filter(|action| action["op"] != "compact").collect();
    let only_arranges = |action: &&&Value| matches!(text(action, "op"), Some("add" | "react" | "link" | "move" | "resize" | "collapse" | "tidy" | "pin" | "scale" | "attention" | "undock"));
    let rewriting: Vec<&Value> = changing.iter().filter(|action| !only_arranges(action)).copied().collect();
    // An undo names no card. The change that it takes back does.
    let undone: Vec<&String> = changing.iter().filter(|action| action["op"] == "undo").flat_map(|action| canvas.state.log.cards_of(&clean_id(text(action, "operation").unwrap_or_default()))).collect();
    let busy = canvas.live.busy.iter().find(|id| undone.contains(id) || touch(canvas, &changing, id));
    busy.or_else(|| canvas.live.answering.iter().find(|id| touch(canvas, &rewriting, id))).map(String::as_str)
}

/// Runs the actions of a call on a copy of a canvas.
pub(super) fn prepare<'a>(canvas: &Canvas, args: &Value, by: &'a str, now: &'a str, waiting: Vec<String>) -> Result<Work<'a>, Refusal> {
    let actions = actions_of(args);
    let seed = format!("{} {}", canvas.id, text(args, "operation_id").unwrap_or_default());
    let mut work = Work { canvas: canvas.clone(), by, now, needs_approval: false, waiting, seed, aliases: HashMap::new(), added: vec![] };
    if let Some(undo) = actions.iter().find(|action| action["op"] == "undo") {
        if actions.len() > 1 {
            return Err(invalid("undo must be the only action."));
        }
        let wanted = clean_id(text(undo, "operation").unwrap_or_default());
        if let Some(entry) = canvas.state.log.find(&wanted) {
            if entry.by != by {
                return Err(Refusal::new("forbidden", "Only the person can undo what another agent did."));
            }
            // What the person agreed to is theirs now.
            work.needs_approval = entry.is_approved;
        }
        work.canvas.put_back_change(&wanted)?;
        return Ok(work);
    }
    for (at, action) in actions.iter().enumerate() {
        work.apply(action).map_err(|refusal| Refusal::new(refusal.code, format!("actions[{at}]: {} Nothing was changed.", refusal.message)))?;
    }
    Ok(work)
}

/// Puts the changed copy in the place of the canvas, and returns what the agent gets.
pub(super) fn finish(canvas: &mut Canvas, work: Work, args: &Value, now: &str, is_approved: bool) -> Value {
    let actions = actions_of(args);
    let operation = text(args, "operation_id").unwrap_or_default();
    let words = if actions.iter().any(|action| action["op"] == "undo") { "undid a change".into() } else { describe(actions) };
    let Work { canvas: changed, by, aliases, added, .. } = work;
    let result = canvas.take_over(changed, Change { operation, args, by, at: now, words, is_approved }, |canvas, ids| {
        let mut result = json!({ "status": "saved", "operation_id": operation, "revision": canvas.revision(), "changed": ids });
        if !added.is_empty() {
            result["added"] = added.into();
        }
        if !aliases.is_empty() {
            result["aliases"] = aliases.into_iter().map(|(name, id)| (name, Value::from(id))).collect::<Map<_, _>>().into();
        }
        let overlaps = canvas.overlaps(ids);
        if !overlaps.is_empty() {
            result["overlaps"] = overlaps.into();
        }
        result
    });
    canvas.remember(text(&result, "revision").unwrap_or_default());
    result
}

/// Runs the actions of a call on a canvas, or none of them. If one needs the person, the whole call waits. `by` is the agent. The
/// arguments fit the schema of the tool.
pub fn change(canvas: &mut Canvas, args: &Value, by: &str, now: &str) -> Result<Value, Refusal> {
    let operation = text(args, "operation_id").unwrap_or_default();
    if let Some(result) = canvas.repeated(operation, args)?.map_or_else(|| canvas.waits(operation, args), |result| Ok(Some(result)))? {
        return Ok(result);
    }
    let revision = canvas.revision();
    let is_undo = actions_of(args).iter().any(|action| action["op"] == "undo");
    if text(args, "revision") != Some(&revision) && !is_undo {
        // A change somewhere else in the canvas does not matter.
        let changed = canvas.changed_since(&clean_id(text(args, "revision").unwrap_or_default()));
        let changed = changed.map(|changed| changed.into_iter().filter(|id| touched(canvas, args, id)).collect::<Vec<_>>());
        if changed.as_ref().is_none_or(|changed| !changed.is_empty()) {
            let cards = changed.filter(|changed| !changed.is_empty()).map_or("The canvas has".into(), |changed| format!("These cards have: {}. The canvas has", changed.join(", ")));
            return Err(Refusal::new("conflict", format!("{cards} changed since you read it. Its revision is {revision} now. Read again before you change it.")));
        }
    }
    if let Some(id) = in_the_way(canvas, args) {
        return Err(Refusal::new("busy", format!("The person works on card {id} now, or its answer is arriving.")));
    }
    let waiting = canvas.documents.values().filter(|document| document.is_pending).map(|document| document.id.clone()).collect();
    let work = prepare(canvas, args, by, now, waiting)?;
    if work.needs_approval {
        return canvas.propose(operation, args, by);
    }
    Ok(finish(canvas, work, args, now, false))
}

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq)]
pub enum Merge {
    Parent,
    Children,
}

#[derive(PartialEq)]
pub struct MergeRequest {
    canvas: String,
    selected: String,
    scope: Merge,
    target: String,
    pub sources: Vec<String>,
    pub content: Value,
}

impl Canvas {
    fn remove_documents(&mut self, ids: &[String]) -> Result<(), Refusal> {
        self.take(ids).map_err(|error| invalid(error.to_string()))?;
        self.edges_mut().retain(|edge| !["fromNode", "toNode"].iter().any(|end| ids.iter().any(|id| edge[end] == **id)));
        self.forget_gone(ids);
        Ok(())
    }

    pub fn merge_request(&self, id: &str, scope: Merge) -> Option<MergeRequest> {
        let mut sources = self.branch(id);
        let target = match scope {
            Merge::Parent => self.document(id)?.parent_id.clone()?,
            Merge::Children => sources.remove(0),
        };
        if sources.is_empty() || sources.contains(&target) || sources.contains(&self.root_id) {
            return None;
        }
        let mut content = vec![];
        for key in std::iter::once(&target).chain(&sources) {
            let doc = self.document(key)?;
            if doc.is_pending || self.live.busy.contains(key) || self.live.answering.contains(key) || self.draft(key).is_some()
                || !self.unsent(Field::Below(key)).is_empty() || !self.unsent(Field::Passage(key)).is_empty() {
                return None;
            }
            content.push(json!({"id": key, "parent": doc.parent_id, "title": doc.title, "question": doc.question(), "text": doc.markdown}));
        }
        Some(MergeRequest { canvas: self.id.clone(), selected: id.into(), scope, target, sources, content: content.into() })
    }

    pub fn finish_merge(&mut self, request: &MergeRequest, markdown: &str, operation: &str) -> Result<Vec<String>, Refusal> {
        if self.merge_request(&request.selected, request.scope).as_ref() != Some(request) {
            return Err(invalid("The cards changed. Try merging again."));
        }
        let now = super::ids::now();
        let mut changed = self.clone();
        if !changed.edit_text(&request.target, markdown, &now) {
            return Err(invalid("The model returned no changes. All cards were kept."));
        }
        changed.remove_documents(&request.sources)?;
        let change = Change { operation, args: &request.content, by: "Commonplace", at: &now, words: "merged the cards".into(), is_approved: true };
        let mut documents = vec![];
        self.take_over(changed, change, |_, ids| {
            documents.extend_from_slice(ids);
            json!({"changed": ids})
        });
        Ok(documents)
    }
}
