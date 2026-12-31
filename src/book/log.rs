//! The last changes that agents made to a canvas, each with what was there before. They are saved together with the change, so a
//! call that is repeated after a crash changes nothing, and undo works after the app has quit.

use super::{
    Canvas, Document,
    read::{arrangement, short_digest, state},
    tools::Refusal,
    versions::{Field, hidden_in},
};
use serde_json::{Value, json};
use std::{collections::HashSet, sync::Arc};

/// Names a card as a change left it. The words of an answer that is still arriving come later and do not belong to the change.
fn left(document: &Document) -> String {
    if document.is_pending { format!("arranged {}", arrangement(document)) } else { state(document) }
}

/// Whether a card is still as a change left it.
fn is_as_left(document: &Document, left: &str) -> bool {
    left.strip_prefix("arranged ").map_or_else(|| state(document) == left, |known| arrangement(document) == known)
}

/// How many changes a canvas remembers.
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
    /// Whether undo may still take it back. Not after the person has deleted a card that undo needs.
    can_undo: bool,
    /// The title of the canvas before and after, if the change renamed it.
    title: Option<String>,
    title_after: Option<String>,
    /// The cards that were changed or removed, with their places in the canvas.
    before: Vec<(usize, Arc<Document>)>,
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

/// The cards at both ends of a connection.
fn ends(link: &Value) -> impl Iterator<Item = &str> {
    ["fromNode", "toNode"].into_iter().filter_map(|end| link[end].as_str())
}

impl Entry {
    /// The cards that the change took off the canvas.
    fn removed(&self) -> impl Iterator<Item = &String> {
        self.before.iter().map(|(_, document)| &document.id).filter(|id| !self.after.iter().any(|(after, _)| after == *id))
    }

    /// Whether undo needs one of these cards: to put it back, to put something below or beside it, or to see that nobody has changed it.
    fn needs(&self, cards: &HashSet<String>) -> bool {
        let documents = self.before.iter().map(|(_, document)| document);
        let above = documents.clone().filter_map(|document| document.parent_id.as_ref());
        let named = documents.clone().chain(hidden_in(documents)).map(|document| &document.id).chain(above);
        let mut named = named.chain(self.after.iter().map(|(id, _)| id)).chain(self.drafts.iter().map(|(_, id, _)| id));
        named.any(|id| cards.contains(id)) || self.links_before.iter().flat_map(ends).any(|id| cards.contains(id))
    }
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
            let cards = entry.before.iter().map(|(_, document)| &document.id).chain(entry.after.iter().map(|(id, _)| id));
            cards.chain(entry.fields.iter().map(|(id, ..)| id)).chain(entry.drafts.iter().map(|(_, id, _)| id))
        })
    }

    /// The documents that are only here.
    pub(super) fn documents(&self) -> impl Iterator<Item = &Arc<Document>> {
        self.0.iter().flat_map(|entry| entry.before.iter().map(|(_, document)| document))
    }

    /// Writes the changes. `place` puts a document among the hidden ones of the file and says where.
    pub(super) fn write(&self, mut place: impl FnMut(&Arc<Document>) -> usize) -> Vec<Value> {
        let write = |entry: &Entry| {
            let before: Vec<Value> = entry.before.iter().map(|(at, document)| json!([at, place(document)])).collect();
            json!({ "operation": entry.operation, "request": entry.request, "by": entry.by, "at": entry.at, "words": entry.words, "result": entry.result, "is_approved": entry.is_approved, "can_undo": entry.can_undo, "title": entry.title, "title_after": entry.title_after,
                "before": before, "after": entry.after, "links_before": entry.links_before, "links_after": entry.links_after,
                "fields": entry.fields, "drafts": entry.drafts })
        };
        self.0.iter().map(write).collect()
    }

    /// Reads the changes. One that is broken is left out, because the canvas is whole without it.
    pub(super) fn read(value: &Value, documents: &[Arc<Document>]) -> Log {
        let read = |raw: &Value| {
            let text = |name: &str| raw[name].as_str().map(str::to_string);
            let before = raw["before"].as_array()?.iter().map(|pair| Some((pair[0].as_u64()? as usize, documents.get(pair[1].as_u64()? as usize)?.clone())));
            let after = raw["after"].as_array()?.iter().map(|pair| Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string())));
            Some(Entry {
                operation: text("operation")?,
                request: text("request")?,
                by: text("by")?,
                at: text("at")?,
                words: text("words")?,
                result: raw["result"].clone(),
                is_approved: raw["is_approved"] != false,
                can_undo: raw["can_undo"] != false,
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

impl Canvas {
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

    /// Takes over a changed copy of this canvas and writes down what is different. Returns the ids of the cards that are.
    pub(super) fn take_over(&mut self, changed: Canvas, change: Change, result: impl FnOnce(&Canvas, &[String]) -> Value) -> Value {
        let is_same = |document: &Arc<Document>, other: Option<&Arc<Document>>| other.is_some_and(|other| Arc::ptr_eq(document, other) || document == other);
        let before: Vec<(usize, Arc<Document>)> = self.documents.values().enumerate().filter(|(_, document)| !is_same(document, changed.documents.get(&document.id))).map(|(at, document)| (at, document.clone())).collect();
        let after: Vec<(String, String)> = changed.documents.values().filter(|document| !is_same(document, self.documents.get(&document.id))).map(|document| (document.id.clone(), left(document))).collect();
        let only_in = |these: &Canvas, those: &Canvas| {
            let known: HashSet<String> = those.edges().map(Value::to_string).collect();
            these.edges().filter(|edge| !known.contains(&edge.to_string())).cloned().collect::<Vec<Value>>()
        };
        let fields_of = |canvas: &Canvas, id: &str| canvas.json_fields().get(id).cloned().unwrap_or_default();
        let fields: Vec<(String, Value, Value)> = changed.documents.keys().map(|id| (id.clone(), fields_of(self, id), fields_of(&changed, id))).filter(|(_, before, after)| before != after).collect();
        let is_new = |(is_question, id): &(bool, String)| changed.written(*is_question, id) != self.written(*is_question, id);
        let drafts = changed.documents.keys().flat_map(|id| [(true, id.clone()), (false, id.clone())]).filter(is_new).filter_map(|(is_question, id)| Some((is_question, changed.written(is_question, &id)?.to_string(), id))).map(|(is_question, words, id)| (is_question, id, words)).collect();
        let mut ids: Vec<String> = before.iter().map(|(_, document)| document.id.clone()).collect();
        ids.extend(after.iter().map(|(id, _)| id).chain(fields.iter().map(|(id, ..)| id)).filter(|id| !ids.contains(id)).cloned().collect::<std::collections::BTreeSet<_>>());
        let entry = Entry {
            operation: change.operation.to_string(),
            request: digest(change.args),
            by: change.by.to_string(),
            at: change.at.to_string(),
            words: change.words,
            result: result(&changed, &ids),
            is_approved: change.is_approved,
            can_undo: true,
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
            let gone: Vec<String> = oldest.before.iter().map(|(_, document)| document.id.clone()).filter(|id| !self.knows(id) && !self.log.documents().any(|document| document.id == *id)).collect();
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
            can_undo: true,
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
        if !entry.can_undo {
            return Err(Refusal::new("conflict", "A card of this change was deleted since, so it cannot be undone."));
        }
        if let Some((id, _)) = entry.after.iter().find(|(id, after)| self.document(id).is_none_or(|document| !is_as_left(document, after))) {
            return conflict(format!("Card {id}"));
        }
        let added: Vec<&String> = entry.after.iter().map(|(id, _)| id).filter(|id| !entry.before.iter().any(|(_, document)| document.id == **id)).collect();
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
        let will_be_here = |id: &str| entry.before.iter().any(|(_, document)| document.id == id) || self.document(id).is_some() && !added.iter().any(|added| *added == id);
        if let Some((_, document)) = entry.before.iter().find(|(_, document)| document.parent_id.as_ref().is_some_and(|parent| !will_be_here(parent))) {
            return conflict(format!("What is above card {}", document.id));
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
        self.documents.retain(|id, _| !added.contains(&id));
        for (at, document) in &entry.before {
            match self.documents.get_mut(&document.id) {
                // The answer that arrived in the meantime stays, and only its card goes back.
                Some(now) if document.is_pending && !now.is_pending => Arc::make_mut(now).arrange_as(document),
                Some(now) => *now = document.clone(),
                None => drop(self.documents.shift_insert((*at).min(self.documents.len()), document.id.clone(), document.clone())),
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

    /// Takes everything that cards said out of the changes of agents, because the person has deleted these cards for good. Returns what
    /// they were before the changes. A card that an older version still has is not gone. A change whose undo needs a deleted card keeps
    /// only what tells a repeated call, and undo refuses it, also for its other cards.
    pub fn forget_deleted(&mut self, removed: &[(usize, Arc<Document>)], now: &str) -> Vec<(usize, Arc<Document>)> {
        let documents = removed.iter().map(|(_, document)| document);
        let mut gone: HashSet<String> = documents.clone().chain(hidden_in(documents)).map(|document| document.id.clone()).filter(|id| !self.knows(id)).collect();
        let mut forgotten = vec![];
        while let Some(at) = self.log.0.iter().position(|entry| entry.can_undo && entry.needs(&gone)) {
            let entry = &mut self.log.0[at];
            let removed: Vec<String> = entry.removed().cloned().collect();
            forgotten.append(&mut entry.before);
            *entry = Entry { can_undo: false, title: None, title_after: None, after: vec![], links_before: vec![], links_after: vec![], fields: vec![], drafts: vec![], ..entry.clone() };
            // Nothing else brings back what an agent had removed below a deleted card.
            gone.extend(removed.into_iter().filter(|id| !self.knows(id) && !self.log.0.iter().any(|entry| entry.removed().any(|removed| removed == id))));
        }
        let is_gone = |link: &Value| ends(link).any(|id| gone.contains(id));
        for entry in &mut self.log.0 {
            let is_named = entry.fields.iter().any(|(id, ..)| gone.contains(id)) || entry.links_after.iter().any(is_gone);
            // Undo still gives the other cards their colors back, and takes away the connections that the agent made between them.
            entry.fields.retain(|(id, ..)| !gone.contains(id));
            entry.links_after.retain(|link| !is_gone(link));
            let is_empty = entry.before.is_empty() && entry.after.is_empty() && entry.fields.is_empty() && entry.links_before.is_empty() && entry.links_after.is_empty() && entry.drafts.is_empty() && entry.title.is_none();
            entry.can_undo &= !(is_named && is_empty);
        }
        self.edges_mut().retain(|link| !is_gone(link));
        self.forget_words(&gone.iter().cloned().collect::<Vec<_>>());
        self.drop_proposals_about(&gone, now);
        forgotten.retain(|(_, document)| gone.contains(&document.id));
        forgotten
    }

    /// Forgets everything that only this app can say about agents, because the file comes from elsewhere.
    pub fn forget_agents(&mut self) {
        self.log = Log::default();
        self.proposals.clear();
        for document in self.documents.values_mut().filter(|document| document.extensions.contains_key(super::change::WROTE)) {
            Arc::make_mut(document).extensions.shift_remove(super::change::WROTE);
        }
    }
}
