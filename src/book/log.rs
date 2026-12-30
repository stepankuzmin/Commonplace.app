//! The last changes that agents made to a book, each with what was there before. They are saved together with the change, so a
//! call that is repeated after a crash changes nothing, and undo works after the app has quit.

use super::{
    Book, Node,
    read::{arrangement, short_digest, state},
    tools::Refusal,
    versions::Field,
};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};

/// Names a card as a change left it. The words of an answer that is still arriving come later and do not belong to the change.
fn left(node: &Node) -> String {
    if node.is_pending { format!("arranged {}", arrangement(node)) } else { state(node) }
}

/// Whether a card is still as a change left it.
fn is_as_left(node: &Node, left: &str) -> bool {
    left.strip_prefix("arranged ").map_or_else(|| state(node) == left, |known| arrangement(node) == known)
}

/// How many changes a book remembers.
const MOST: usize = 20;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The name that the agent gave to the change.
    pub operation: String,
    /// What the agent sent, to know a repeated call from a second change with the same name.
    request: String,
    /// The agent, as the person knows it.
    pub by: String,
    pub at: String,
    /// What the agent did, for the person.
    pub words: String,
    /// What the agent got as the result.
    pub result: Value,
    /// Whether the person agreed to it before it happened.
    pub is_approved: bool,
    /// The title of the canvas before and after, if the change renamed it.
    title: Option<String>,
    title_after: Option<String>,
    /// The cards that were changed or removed, with their places in the book.
    before: Vec<(usize, Arc<Node>)>,
    /// The cards that were changed or added, with the names of their new states.
    after: Vec<(String, String)>,
    /// The connections that were changed or removed, and those that were changed or added.
    links_before: Vec<Value>,
    links_after: Vec<Value>,
    /// The fields of JSON Canvas that are different, by the ids of the cards: before and after.
    fields: Vec<(String, Value, Value)>,
    /// The words that the agent put into empty fields: whether it is a changed question, the card and the words.
    drafts: Vec<(bool, String, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log(Vec<Entry>);

impl Log {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn find(&self, operation: &str) -> Option<&Entry> {
        self.0.iter().find(|entry| entry.operation == operation)
    }

    /// The cards that undo of a change would touch. Some are named twice.
    pub(super) fn cards_of<'a>(&'a self, operation: &str) -> impl Iterator<Item = &'a String> + use<'a> {
        self.find(operation).into_iter().flat_map(|entry| {
            let cards = entry.before.iter().map(|(_, node)| &node.id).chain(entry.after.iter().map(|(id, _)| id));
            cards.chain(entry.fields.iter().map(|(id, ..)| id)).chain(entry.drafts.iter().map(|(_, id, _)| id))
        })
    }

    /// The nodes that are only here.
    pub(super) fn nodes(&self) -> impl Iterator<Item = &Arc<Node>> {
        self.0.iter().flat_map(|entry| entry.before.iter().map(|(_, node)| node))
    }

    /// Writes the changes. `place` puts a node among the hidden ones of the file and says where.
    pub(super) fn write(&self, mut place: impl FnMut(&Arc<Node>) -> usize) -> Vec<Value> {
        let write = |entry: &Entry| {
            let before: Vec<Value> = entry.before.iter().map(|(at, node)| json!([at, place(node)])).collect();
            json!({ "operation": entry.operation, "request": entry.request, "by": entry.by, "at": entry.at, "words": entry.words, "result": entry.result, "is_approved": entry.is_approved, "title": entry.title, "title_after": entry.title_after,
                "before": before, "after": entry.after, "links_before": entry.links_before, "links_after": entry.links_after,
                "fields": entry.fields, "drafts": entry.drafts })
        };
        self.0.iter().map(write).collect()
    }

    /// Reads the changes. One that is broken is left out, because the book is whole without it.
    pub(super) fn read(value: &Value, nodes: &[Arc<Node>]) -> Log {
        let read = |raw: &Value| {
            let text = |name: &str| raw[name].as_str().map(str::to_string);
            let before = raw["before"].as_array()?.iter().map(|pair| Some((pair[0].as_u64()? as usize, nodes.get(pair[1].as_u64()? as usize)?.clone())));
            let after = raw["after"].as_array()?.iter().map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string())));
            Some(Entry {
                operation: text("operation")?,
                request: text("request")?,
                by: text("by")?,
                at: text("at")?,
                words: text("words")?,
                result: raw["result"].clone(),
                is_approved: raw["is_approved"] != false,
                title: text("title"),
                title_after: text("title_after"),
                before: before.collect::<Option<_>>()?,
                after: after.collect::<Option<_>>()?,
                links_before: raw["links_before"].as_array()?.clone(),
                links_after: raw["links_after"].as_array()?.clone(),
                fields: raw["fields"].as_array().into_iter().flatten().map(|one| Some((one[0].as_str()?.to_string(), one[1].clone(), one[2].clone()))).collect::<Option<_>>()?,
                drafts: raw["drafts"].as_array().into_iter().flatten().map(|one| Some((one[0].as_bool()?, one[1].as_str()?.to_string(), one[2].as_str()?.to_string()))).collect::<Option<_>>()?,
            })
        };
        Log(value.as_array().into_iter().flatten().filter_map(read).collect())
    }
}

/// Names what an agent sent.
pub(super) fn digest(args: &Value) -> String {
    short_digest([args.to_string()])
}

/// A change that is about to be written down.
pub(super) struct Change<'a> {
    pub operation: &'a str,
    pub args: &'a Value,
    pub by: &'a str,
    pub at: &'a str,
    pub words: String,
    pub is_approved: bool,
}

impl Book {
    /// Words at a card that were not sent: its changed question, or a new question below it.
    fn written(&self, is_question: bool, id: &str) -> Option<&str> {
        if is_question { self.draft(id) } else { Some(self.unsent(Field::Below(id))).filter(|words| !words.is_empty()) }
    }

    /// What an agent got for this call before, if it is repeated.
    pub(super) fn repeated(&self, operation: &str, args: &Value) -> Result<Option<Value>, Refusal> {
        let Some(entry) = self.log.find(operation) else { return Ok(None) };
        if entry.request != digest(args) {
            return Err(Refusal::new("invalid_action", format!("Another change already has the operation_id {operation}. Use a new one.")));
        }
        let mut result = entry.result.clone();
        result["duplicate"] = true.into();
        Ok(Some(result))
    }

    /// Takes over a changed copy of this book and writes down what is different. Returns the ids of the cards that are.
    pub(super) fn take_over(&mut self, changed: Book, change: Change, result: impl FnOnce(&Book, &[String]) -> Value) -> Value {
        let is_same = |node: &Arc<Node>, other: Option<&Arc<Node>>| other.is_some_and(|other| Arc::ptr_eq(node, other) || node == other);
        let before: Vec<(usize, Arc<Node>)> = self.nodes.values().enumerate().filter(|(_, node)| !is_same(node, changed.nodes.get(&node.id))).map(|(at, node)| (at, node.clone())).collect();
        let after: Vec<(String, String)> = changed.nodes.values().filter(|node| !is_same(node, self.nodes.get(&node.id))).map(|node| (node.id.clone(), left(node))).collect();
        let only_in = |these: &Book, those: &Book| {
            let known: HashSet<String> = those.edges().map(Value::to_string).collect();
            these.edges().filter(|edge| !known.contains(&edge.to_string())).cloned().collect::<Vec<Value>>()
        };
        let fields_of = |book: &Book, id: &str| book.json_fields().get(id).cloned().unwrap_or_default();
        let fields: Vec<(String, Value, Value)> = changed.nodes.keys().map(|id| (id.clone(), fields_of(self, id), fields_of(&changed, id))).filter(|(_, before, after)| before != after).collect();
        let is_new = |(is_question, id): &(bool, String)| changed.written(*is_question, id) != self.written(*is_question, id);
        let drafts = changed.nodes.keys().flat_map(|id| [(true, id.clone()), (false, id.clone())]).filter(is_new).filter_map(|(is_question, id)| Some((is_question, changed.written(is_question, &id)?.to_string(), id))).map(|(is_question, words, id)| (is_question, id, words)).collect();
        let mut ids: Vec<String> = before.iter().map(|(_, node)| node.id.clone()).collect();
        ids.extend(after.iter().map(|(id, _)| id).chain(fields.iter().map(|(id, ..)| id)).filter(|id| !ids.contains(id)).cloned().collect::<std::collections::BTreeSet<_>>());
        let entry = Entry {
            operation: change.operation.to_string(),
            request: digest(change.args),
            by: change.by.to_string(),
            at: change.at.to_string(),
            words: change.words,
            result: result(&changed, &ids),
            is_approved: change.is_approved,
            title: (self.title != changed.title).then(|| self.title.clone()),
            title_after: (self.title != changed.title).then(|| changed.title.clone()),
            before,
            after,
            links_before: only_in(self, &changed),
            links_after: only_in(&changed, self),
            fields,
            drafts,
        };
        let result = entry.result.clone();
        *self = changed;
        self.write_down(entry);
        result
    }

    fn write_down(&mut self, entry: Entry) {
        self.log.0.push(entry);
        if self.log.0.len() > MOST {
            let oldest = self.log.0.remove(0);
            // Nothing brings these cards back any more.
            let gone: Vec<String> = oldest.before.iter().map(|(_, node)| node.id.clone()).filter(|id| !self.knows(id) && !self.log.nodes().any(|node| node.id == *id)).collect();
            self.forget_words(&gone);
        }
    }

    /// Remembers what the person decided, so that the agent hears it if it repeats the call.
    pub(super) fn note_decided(&mut self, operation: &str, args: &Value, by: &str, now: &str, result: Value) {
        self.write_down(Entry {
            operation: operation.to_string(),
            request: digest(args),
            by: by.to_string(),
            at: now.to_string(),
            words: "suggested a change".into(),
            result,
            is_approved: true,
            title: None,
            title_after: None,
            before: vec![],
            after: vec![],
            links_before: vec![],
            links_after: vec![],
            fields: vec![],
            drafts: vec![],
        });
    }

    /// Puts everything back that one change of an agent has changed. Refuses if somebody has gone on from there.
    pub(super) fn put_back_change(&mut self, operation: &str) -> Result<(), Refusal> {
        let entry = self.log.find(operation).cloned().ok_or_else(|| Refusal::new("missing_source", format!("There is no change {operation} that can be undone.")))?;
        let conflict = |what: String| Err(Refusal::new("conflict", format!("{what} has changed since. Undo would lose that.")));
        if let Some((id, _)) = entry.after.iter().find(|(id, after)| self.node(id).is_none_or(|node| !is_as_left(node, after))) {
            return conflict(format!("Card {id}"));
        }
        let added: Vec<&String> = entry.after.iter().map(|(id, _)| id).filter(|id| !entry.before.iter().any(|(_, node)| node.id == **id)).collect();
        for id in &added {
            let is_agents = |is_question: bool, words: &str| entry.drafts.iter().any(|(question, card, known)| *question == is_question && card == *id && known == words);
            let has_words = [true, false].into_iter().any(|is_question| self.written(is_question, id).is_some_and(|words| !is_agents(is_question, words)));
            if has_words || self.children(id).any(|child| !added.contains(&&child.id)) {
                return conflict(format!("What is below card {id}"));
            }
        }
        let is_here = |link: &Value| self.edges().any(|edge| edge == link);
        if !entry.links_after.iter().all(is_here) {
            return conflict("A connection".into());
        }
        if entry.title.is_some() && entry.title_after.as_ref() != Some(&self.title) {
            return conflict("The title of the canvas".into());
        }
        if let Some((id, ..)) = entry.fields.iter().find(|(id, _, after)| self.json_fields().get(id).unwrap_or(&Value::Null) != after) {
            return conflict(format!("Card {id}"));
        }
        if let Some((_, id, _)) = entry.drafts.iter().find(|(is_question, id, words)| self.written(*is_question, id) != Some(words)) {
            return conflict(format!("What is written at card {id}"));
        }
        // Later changes may have taken away what the old state leans on, or begun to lean on a card that would go.
        let will_be_here = |id: &str| entry.before.iter().any(|(_, node)| node.id == id) || self.node(id).is_some() && !added.iter().any(|added| *added == id);
        if let Some((_, node)) = entry.before.iter().find(|(_, node)| node.parent_id.as_ref().is_some_and(|parent| !will_be_here(parent))) {
            return conflict(format!("What is above card {}", node.id));
        }
        fn ends(link: &Value) -> impl Iterator<Item = &str> {
            ["fromNode", "toNode"].into_iter().filter_map(|end| link[end].as_str())
        }
        let is_dangling = entry.links_before.iter().any(|link| ends(link).any(|id| !will_be_here(id)));
        let is_later = self.references().any(|link| !entry.links_after.contains(link) && ends(link).any(|id| added.iter().any(|added| *added == id)));
        if is_dangling || is_later {
            return conflict("A connection".into());
        }
        for (is_question, id, _) in &entry.drafts {
            if *is_question {
                self.set_draft(id, None);
            } else {
                self.set_unsent(Field::Below(id), "");
            }
        }
        for (id, before, _) in &entry.fields {
            self.set_json_fields(id, Some(before.clone()).filter(|before| !before.is_null()));
        }
        self.nodes.retain(|id, _| !added.contains(&id));
        for (at, node) in &entry.before {
            match self.nodes.get_mut(&node.id) {
                // The answer that arrived in the meantime stays, and only its card goes back.
                Some(now) if node.is_pending && !now.is_pending => Arc::make_mut(now).arrange_as(node),
                Some(now) => *now = node.clone(),
                None => drop(self.nodes.shift_insert((*at).min(self.nodes.len()), node.id.clone(), node.clone())),
            }
        }
        if let Some(title) = entry.title {
            self.title = title;
        }
        let edges = self.edges_mut();
        edges.retain(|edge| !entry.links_after.contains(edge));
        edges.extend(entry.links_before);
        Ok(())
    }

    /// Takes back a change of an agent, because the person wants that. Returns the ids of the cards that are different now.
    pub fn undo_for_person(&mut self, operation: &str) -> Result<Vec<String>, Refusal> {
        let ids: Vec<String> = self.log.cards_of(operation).cloned().collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        if let Some(id) = ids.iter().find(|id| self.live.busy.contains(*id)) {
            return Err(Refusal::new("busy", format!("Finish what you do with card {id} before you undo this.")));
        }
        // The entry stays, so that the agent does not do the same again if it repeats the call.
        self.put_back_change(operation)?;
        Ok(ids)
    }

    /// Forgets everything that only this app can say about agents, because the file comes from elsewhere.
    pub fn forget_agents(&mut self) {
        self.log = Log::default();
        self.proposals.clear();
        for node in self.nodes.values_mut().filter(|node| node.extensions.contains_key(super::change::WROTE)) {
            Arc::make_mut(node).extensions.shift_remove(super::change::WROTE);
        }
    }
}
