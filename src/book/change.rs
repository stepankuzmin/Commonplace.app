//! Changes that an agent makes to a book. It sends several actions at once, and either all of them happen or none.

use super::{
    Book, CHILD_SIZE, New, Node, Update, fold,
    layout::{NOTE_SIZE, Rect, arrange},
    loads,
    log::Change,
    read::{short_digest, state},
    tools::{Refusal, clean_id},
};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, sync::Arc};

/// The name under which a card keeps which agent wrote its words.
pub(super) const WROTE: &str = "wrote";
/// The most cards on top of each other that a result names.
const MOST_OVERLAPS: usize = 8;

/// Remembers that an agent wrote the words that a card has now. Other words later are not from the agent any more.
fn mark(node: &mut Node, by: &str) {
    node.extensions.insert(WROTE.into(), json!({ "by": by, "title": loads::digest(&node.title), "text": loads::digest(&node.markdown) }));
}

/// Whether this agent wrote the title or the text that a card has now. In doubt, a person did.
fn wrote(node: &Node, by: &str, part: &str) -> bool {
    let words = if part == "title" { &node.title } else { &node.markdown };
    let mark = node.extension(WROTE);
    mark["by"] == by && mark[part] == loads::digest(words)
}

fn invalid(message: impl Into<String>) -> Refusal {
    Refusal::new("invalid_action", message)
}

/// The changed copy of a book, and what the actions of one call share.
struct Work<'a> {
    book: Book,
    by: &'a str,
    now: &'a str,
    /// Makes the ids of new cards, so that a repeated call would make the same ones.
    seed: String,
    /// The cards that this call added, by the names that the agent gave them.
    aliases: HashMap<String, String>,
    added: Vec<String>,
}

fn text<'a>(action: &'a Value, name: &str) -> Option<&'a str> {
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
        if self.book.node(&id).is_none() {
            return Err(Refusal::new("missing_source", format!("The book has no card {id}.")));
        }
        Ok(id)
    }

    fn node(&self, id: &str) -> &Node {
        &self.book.nodes[id]
    }

    /// The cards that a scope means, without docked notes, which have no place.
    fn scope(&self, id: &str, scope: &str) -> Vec<String> {
        match scope {
            "card" => vec![id.to_string()],
            _ => self.book.subtree(id).into_iter().filter(|below| (scope == "branch" || below != id) && !self.node(below).is_docked()).collect(),
        }
    }

    fn check_own(&self, id: &str, part: &str) -> Result<(), Refusal> {
        if wrote(self.node(id), self.by, part) {
            return Ok(());
        }
        Err(Refusal::new("forbidden", format!("You did not write the {part} of card {id}.")))
    }

    fn apply(&mut self, action: &Value) -> Result<(), Refusal> {
        match text(action, "op").unwrap_or_default() {
            "add" => self.add(action),
            "react" => self.react(action),
            "rename" => {
                let id = self.id(action, "id")?;
                self.check_own(&id, "title")?;
                self.book.update(&id, Update { title: text(action, "title").map(str::to_string), ..Default::default() });
                self.mark(&id, "title");
                Ok(())
            }
            "edit" => self.edit(action),
            "move" => {
                let id = self.id(action, "id")?;
                let by = (number(action, "dx"), number(action, "dy"));
                for id in self.scope(&id, text(action, "scope").unwrap_or("card")) {
                    let (x, y) = self.node(&id).position;
                    self.book.update(&id, Update { position: Some((x + by.0, y + by.1)), ..Default::default() });
                    fold::translate(&mut self.book, &id, by);
                }
                Ok(())
            }
            "resize" => {
                let id = self.id(action, "id")?;
                let size = (number(action, "width"), number(action, "height"));
                self.book.live.heights.remove(&id);
                self.book.update(&id, Update { size: Some(size), ..Default::default() });
                Ok(())
            }
            "fold" => {
                let id = self.id(action, "id")?;
                let scope = match text(action, "scope").unwrap_or("card") {
                    "branch" => fold::Scope::Branch,
                    "children" => fold::Scope::Children,
                    _ => fold::Scope::Card,
                };
                fold::set_folded(&mut self.book, &id, scope, action["closed"] == true);
                Ok(())
            }
            "tidy" => {
                let id = self.id(action, "id")?;
                self.book.tidy_branch(&id);
                Ok(())
            }
            "link" => {
                let (from, to) = (self.id(action, "source")?, self.id(action, "target")?);
                let id = format!("link-{}", short_digest([self.seed.as_str(), &self.book.edges().count().to_string()]));
                let mut link = json!({ "id": id, "fromNode": from, "toNode": to, "commonplace": { "role": "reference", "by": self.by } });
                if let Some(label) = text(action, "label") {
                    link["label"] = label.into();
                }
                self.book.edges_mut().push(link);
                Ok(())
            }
            "scale" => {
                let id = self.id(action, "id")?;
                self.book.update(&id, Update { font_scale: Some(number(action, "factor")), ..Default::default() });
                Ok(())
            }
            "attention" => {
                let id = self.id(action, "id")?;
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_millis() as u64);
                self.book.set_extension(&id, "attention", json!({ "seen_at": if action["seen"] == true { now } else { 0 } }));
                Ok(())
            }
            "pin" => self.pin(action),
            op => Err(invalid(format!("There is no action {op}."))),
        }
    }

    fn mark(&mut self, id: &str, part: &str) {
        let by = self.by;
        let Some(node) = self.book.node_mut(id) else { return };
        // The agent may have written only one of the two.
        let other = if part == "title" { "text" } else { "title" };
        let is_other_own = wrote(node, by, other);
        mark(node, by);
        if !is_other_own {
            node.extensions[WROTE].as_object_mut().expect("it was just written").shift_remove(other);
        }
    }

    fn insert(&mut self, new: New, action: &Value) -> Result<String, Refusal> {
        let id = format!("agent-{}", short_digest([self.seed.as_str(), &self.added.len().to_string()]));
        self.book.create(New { id: id.clone(), is_by_agent: true, ..new }, self.now).map_err(|error| invalid(error.to_string()))?;
        mark(self.book.node_mut(&id).expect("it was just added"), self.by);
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
        if !self.node(parent).markdown.contains(quote.trim()) {
            return Err(Refusal::new("missing_source", format!("Card {parent} does not have these words: {quote}")));
        }
        let node = self.book.node_mut(id).expect("it was just added");
        let origin = node.origin.as_object_mut().expect("a note has an origin");
        origin.extend([("selected_text".to_string(), quote.trim().into()), ("anchor".into(), Value::Null), ("branch_type".into(), "selection".into())]);
        self.book.look_by_words(id);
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
        let place = || parent.as_ref().and_then(|parent| self.book.place_below(parent)).unwrap_or_else(|| self.book.place_beside_all());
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
        self.book.set_extension(&id, "note", json!({ "docked": true, "reaction": true }));
        self.set_passage(&id, &parent, text(action, "quote").unwrap_or_default())
    }

    fn edit(&mut self, action: &Value) -> Result<(), Refusal> {
        let id = self.id(action, "id")?;
        self.check_own(&id, "text")?;
        let words = text(action, "text").unwrap_or_default().trim();
        if self.node(&id).is_pending {
            return Err(Refusal::new("busy", format!("Card {id} waits for its answer.")));
        }
        if self.node(&id).is_ask() {
            self.book.edit_answer(&id, words, self.now);
        } else {
            self.book.node_mut(&id).expect("it was just found").markdown = super::blocks::with_ids(words);
            self.book.unsettle_by_words(&id);
        }
        self.mark(&id, "text");
        Ok(())
    }

    fn pin(&mut self, action: &Value) -> Result<(), Refusal> {
        let id = self.id(action, "id")?;
        let node = self.node(&id);
        if node.is_docked() {
            return Err(invalid("A docked note cannot be pinned."));
        }
        let mut view: Map<String, Value> = node.extension("canvas").as_object().cloned().unwrap_or_default();
        view.shift_remove("pin");
        if action["pinned"] == true {
            let own = self.book.frame(node);
            let area = frame_of(&action["box"]).unwrap_or(Rect { x: 80., y: 80., w: own.w, h: own.h });
            view.insert("pin".into(), json!({ "x": area.x, "y": area.y, "scale": 1, "w": area.w, "h": area.h }));
        }
        self.book.set_extension(&id, "canvas", view.into());
        Ok(())
    }
}

impl Book {
    /// Puts everything below a card in order. The card itself stays where it is.
    pub fn tidy_branch(&mut self, root: &str) {
        let ids: Vec<String> = self.subtree(root).into_iter().filter(|id| !self.nodes[id].is_docked()).collect();
        // A stack that opens later must not take the cards back to where they were before.
        fold::forget_stacks_of(self, &ids);
        let mut frames: Vec<Rect> = ids.iter().map(|id| self.frame(&self.nodes[id])).collect();
        let place = |id: Option<&String>| ids.iter().position(|known| Some(known) == id);
        let mut children: Vec<Vec<usize>> = vec![vec![]; ids.len()];
        for (at, id) in ids.iter().enumerate().skip(1) {
            if let Some(parent) = place(self.nodes[id].parent_id.as_ref()) {
                children[parent].push(at);
            }
        }
        let is_followup: Vec<bool> = ids.iter().map(|id| self.nodes[id].is_followup()).collect();
        let start = (f64::from(frames[0].x), f64::from(frames[0].y));
        for card in arrange(0, &mut frames, &children, &is_followup) {
            let place = (start.0 + f64::from(frames[card].x), start.1 + f64::from(frames[card].y));
            self.update(&ids[card], Update { position: Some(place), ..Default::default() });
        }
    }

    /// The cards that these ones lie on.
    fn overlaps(&self, ids: &[String]) -> Vec<Value> {
        let changed: Vec<&Node> = ids.iter().filter_map(|id| self.node(id)).filter(|node| !node.is_docked()).collect();
        let mut found = vec![];
        for card in changed {
            let frame = self.frame(card);
            let is_new = |other: &&Node| other.id != card.id && !(ids.contains(&other.id) && other.id < card.id);
            found.extend(self.placed().filter(is_new).filter(|other| self.json_type(&other.id) != "group" && self.frame(other).intersects(&frame)).map(|other| json!([card.id, other.id])));
        }
        found.truncate(MOST_OVERLAPS);
        found
    }

    /// The cards that are not as they were in an earlier state of the book. None if nobody remembers that state.
    pub(super) fn changed_since(&self, revision: &str) -> Option<Vec<String>> {
        let (_, before) = self.live.seen.iter().find(|(known, _)| known == revision)?;
        let is_same = |a: &Arc<Node>, b: &Arc<Node>| Arc::ptr_eq(a, b) || state(a) == state(b);
        let changed = self.nodes.iter().filter(|(id, node)| before.get(*id).is_none_or(|before| !is_same(node, before))).map(|(id, _)| id.clone());
        let gone = before.keys().filter(|id| !self.nodes.contains_key(*id)).cloned();
        Some(changed.chain(gone).collect())
    }

    /// Remembers the state that an agent was told about, to know later what has changed since.
    pub fn remember(&mut self, revision: &str) {
        const MOST: usize = 16;
        if self.live.seen.iter().any(|(known, _)| known == revision) {
            return;
        }
        self.live.seen.push((revision.to_string(), self.nodes.clone()));
        let extra = self.live.seen.len().saturating_sub(MOST);
        self.live.seen.drain(..extra);
    }
}

/// The ids that an action names.
fn named(action: &Value) -> impl Iterator<Item = String> {
    ["id", "parent", "source", "target"].into_iter().filter_map(|name| text(action, name)).map(clean_id)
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
            "fold" => ("folded", "card"),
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

/// Runs the actions of a call on a book, or none of them. `by` is the agent. The arguments fit the schema of the tool.
pub fn change(book: &mut Book, args: &Value, by: &str, now: &str) -> Result<Value, Refusal> {
    let operation = text(args, "operation_id").unwrap_or_default();
    if let Some(result) = book.repeated(operation, args)? {
        return Ok(result);
    }
    let actions = args["actions"].as_array().map_or(&[][..], Vec::as_slice);
    let revision = book.revision();
    let undoes = actions.iter().find(|action| action["op"] == "undo");
    if undoes.is_some() && actions.len() > 1 {
        return Err(invalid("undo must be the only action."));
    }
    let named: Vec<String> = actions.iter().flat_map(named).collect();
    let is_wide = |action: &&Value| action["op"] == "tidy" || matches!(text(action, "scope"), Some("children" | "branch"));
    let wide: Vec<String> = actions.iter().filter(is_wide).flat_map(self::named).collect();
    let is_touched = |id: &String| named.contains(id) || !wide.is_empty() && book.lineage(id).iter().any(|above| wide.contains(&above.id));
    if text(args, "revision") != Some(&revision) && undoes.is_none() {
        // A change somewhere else in the book does not matter.
        let changed = book.changed_since(&clean_id(text(args, "revision").unwrap_or_default()));
        let changed = changed.map(|changed| changed.into_iter().filter(is_touched).collect::<Vec<_>>());
        if changed.as_ref().is_none_or(|changed| !changed.is_empty()) {
            let cards = changed.filter(|changed| !changed.is_empty()).map_or("The book has".into(), |changed| format!("These cards have: {}. The book has", changed.join(", ")));
            return Err(Refusal::new("conflict", format!("{cards} changed since you read it. Its revision is {revision} now. Read again before you change it.")));
        }
    }
    if let Some(id) = book.live.busy.iter().find(|id| is_touched(id)) {
        return Err(Refusal::new("busy", format!("The person works on card {id} now, or its answer is arriving.")));
    }
    let seed = format!("{} {operation}", book.id);
    let mut work = Work { book: book.clone(), by, now, seed, aliases: HashMap::new(), added: vec![] };
    let mut words = describe(actions);
    if let Some(undo) = undoes {
        let wanted = clean_id(text(undo, "operation").unwrap_or_default());
        if book.log.find(&wanted).is_some_and(|entry| entry.by != by) {
            return Err(Refusal::new("forbidden", "Only the person can undo what another agent did."));
        }
        work.book.put_back_change(&wanted)?;
        words = "undid a change".into();
    } else {
        for (at, action) in actions.iter().enumerate() {
            work.apply(action).map_err(|refusal| Refusal::new(refusal.code, format!("actions[{at}]: {} Nothing was changed.", refusal.message)))?;
        }
    }
    let Work { book: changed, aliases, added, .. } = work;
    let change = Change { operation, args, by, at: now, words };
    let result = book.take_over(changed, change, |book, ids| {
        let mut result = json!({ "status": "saved", "operation_id": operation, "revision": book.revision(), "changed": ids });
        if !added.is_empty() {
            result["added"] = added.into();
        }
        if !aliases.is_empty() {
            result["aliases"] = aliases.into_iter().map(|(name, id)| (name, Value::from(id))).collect::<Map<_, _>>().into();
        }
        let overlaps = book.overlaps(ids);
        if !overlaps.is_empty() {
            result["overlaps"] = overlaps.into();
        }
        result
    });
    book.remember(result["revision"].as_str().unwrap_or_default());
    Ok(result)
}

#[cfg(test)]
mod tests;
