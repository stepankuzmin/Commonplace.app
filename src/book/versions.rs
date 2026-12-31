//! The versions of a question and its answer. The one in the canvas is a document like any other. The document keeps the other ones,
//! each with the cards that stood below it, so that a version comes back with everything that belongs to it.

use super::{Canvas, FIXED_HEIGHT, QUICK_QUESTIONS, Document, anchor, assets, blocks, json_canvas, shorten};
use anyhow::{Result, ensure};
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

/// A version that is not in the canvas.
#[derive(Clone, Debug, PartialEq)]
pub struct Version {
    /// The question and its answer. Its own history is empty.
    pub document: Arc<Document>,
    /// What stood below it, in the order of the canvas.
    pub branch: Vec<Arc<Document>>,
    /// Changed words of these questions that were not sent, by the id of each.
    pub(super) drafts: IndexMap<String, String>,
}

/// The other versions of a document, from the oldest to the newest.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    pub others: Vec<Arc<Version>>,
    /// The place of the document itself among all versions.
    pub at: usize,
    /// The version that the newest one was made from.
    pub from: usize,
}

impl History {
    pub fn count(&self) -> usize {
        self.others.len() + 1
    }
}

/// A field for something new.
#[derive(Clone, Copy)]
pub enum Field<'a> {
    /// Below this card.
    Below(&'a str),
    /// At words that are selected in this card.
    Passage(&'a str),
    /// At the end of a document in the reader.
    Reader,
}

impl Field<'_> {
    fn key(self) -> String {
        match self {
            Field::Below(id) => format!("below {id}"),
            Field::Passage(id) => format!("passage {id}"),
            Field::Reader => "reader".into(),
        }
    }
}

/// What happens with a question that is asked again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// It waits for the answer above it.
    Queued,
    /// The document has no complete answer. The version it was made from comes back if there will be none.
    Running,
    /// The passage it is about is not in the new text, or more than once.
    Lost,
    /// There was no new answer, so the version before it is there again.
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asking {
    pub state: State,
    /// Whether the questions below it are asked again too.
    pub branch: bool,
}

impl Asking {
    pub fn is_waiting(self) -> bool {
        matches!(self.state, State::Queued | State::Lost)
    }
}

/// Where a passage was in a text that is another one now. Until it is found again, its card has no passage, and nobody is asked about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Unsettled {
    /// Its place, or null if only its words are known.
    pub anchor: Value,
    /// The version of the document above in which it has this place.
    pub version: Option<usize>,
}

impl Document {
    /// Whether a model or an agent answers this. Notes and documents from elsewhere are sources.
    pub fn is_ask(&self) -> bool {
        let has_words = |name: &str| self.origin[name].as_str().is_some_and(|text| !text.trim().is_empty());
        !self.is_note() && self.extension("pdf").is_null() && (["question", "web_root_question", "lens", "selected_text"].into_iter().any(has_words) || !assets::attachments(&self.origin["attachment_assets"]).is_empty())
    }

    /// Everything the person asks for in words: what a quick question tells the model, and their own words.
    pub fn whole_question(&self) -> String {
        let text = |name: &str| self.origin[name].as_str().map(str::trim).filter(|text| !text.is_empty());
        let quick = text("lens").and_then(|key| text("instruction").or_else(|| QUICK_QUESTIONS.iter().find(|(known, ..)| *known == key).map(|(.., instruction)| *instruction)));
        quick.into_iter().chain(text("question").or_else(|| text("web_root_question"))).collect::<Vec<_>>().join("\n\n")
    }

    /// Whether there is something to ask without any words.
    pub fn asks_without_words(&self) -> bool {
        self.origin["selected_text"].as_str().is_some_and(|text| !text.trim().is_empty()) || !assets::attachments(&self.origin["attachment_assets"]).is_empty()
    }

    /// Whether it is about a passage and nobody knows where that is.
    fn lacks_passage(&self) -> bool {
        self.parent_id.is_some() && !self.is_followup() && self.origin["selected_text"].as_str().is_some_and(|text| !text.is_empty()) && self.origin["anchor"].is_null()
    }

    /// Whether the person wrote this version of the answer.
    pub fn is_edited(&self) -> bool {
        self.extension("answer")["edited"] == true
    }

    /// Asks something else. A quick question that was changed becomes the person's own.
    pub(super) fn set_question(&mut self, text: &str) {
        let text = text.trim();
        if text == self.whole_question() {
            return;
        }
        let Some(origin) = self.origin.as_object_mut() else { return };
        let starts_canvas = origin.contains_key("web_root_question");
        if starts_canvas {
            origin.insert("web_root_question".into(), text.into());
        }
        if !starts_canvas || origin.contains_key("question") {
            origin.insert("question".into(), text.into());
        }
        if origin.contains_key("lens") {
            origin.insert("lens".into(), Value::Null);
        }
        origin.shift_remove("instruction");
        if !text.is_empty() {
            self.title = shorten(text, 48);
        }
    }

    /// Is about the passage that the other version is about. The document above may have changed since this version was there, and
    /// only the other one knows where its words are now. With other words nobody knows it.
    fn take_passage_of(&mut self, other: &Document) {
        if let (Some(origin), Some(passage)) = (self.origin.as_object_mut(), other.origin.get("anchor"))
            && origin.get("anchor").is_some_and(|anchor| anchor["pdf"].is_null())
        {
            let is_same = origin.get("selected_text") == other.origin.get("selected_text");
            origin.insert("anchor".into(), if is_same { passage.clone() } else { Value::Null });
        }
    }

    /// Is where another state of this document is, below the same card, and shown in the same way.
    pub(super) fn arrange_as(&mut self, other: &Document) {
        (self.position, self.size, self.font_scale) = (other.position, other.size, other.font_scale);
        (self.collapsed, self.parent_id) = (other.collapsed, other.parent_id.clone());
        for name in ["canvas", "note"] {
            match other.extensions.get(name) {
                Some(view) => drop(self.extensions.insert(name.into(), view.clone())),
                None => drop(self.extensions.shift_remove(name)),
            }
        }
    }

    /// Stands where the other document stands, as large and pinned in the same place.
    fn take_place_of(&mut self, other: &Document) {
        self.shift((other.position.0 - self.position.0, other.position.1 - self.position.1));
        (self.size, self.font_scale) = (other.size, other.font_scale);
        let mut view = self.extension("canvas").as_object().cloned().unwrap_or_default();
        for name in ["pin", FIXED_HEIGHT] {
            match &other.extension("canvas")[name] {
                Value::Null => drop(view.shift_remove(name)),
                value => drop(view.insert(name.into(), value.clone())),
            }
        }
        self.extensions.shift_remove("canvas");
        if !view.is_empty() {
            self.extensions.insert("canvas".into(), view.into());
        }
    }

    /// Moves it, and with it the places that a collapsed branch keeps for its cards.
    fn shift(&mut self, (dx, dy): (f64, f64)) {
        (self.position.0, self.position.1) = (self.position.0 + dx, self.position.1 + dy);
        let places = self.extensions.get_mut("canvas").and_then(|view| view.get_mut("collapse_stack")).and_then(|stack| stack.get_mut("positions")).and_then(Value::as_object_mut);
        for place in places.into_iter().flat_map(Map::values_mut) {
            if let Some((x, y)) = place["x"].as_f64().zip(place["y"].as_f64()) {
                *place = json!({ "x": x + dx, "y": y + dy });
            }
        }
    }
}

fn shifted(branch: &[Arc<Document>], by: (f64, f64)) -> Vec<Arc<Document>> {
    let mut branch = branch.to_vec();
    if by != (0., 0.) {
        branch.iter_mut().for_each(|document| Arc::make_mut(document).shift(by));
    }
    branch
}

/// Every version of these documents, and of the documents in the versions.
pub(super) fn versions_in<'a>(documents: impl IntoIterator<Item = &'a Arc<Document>>) -> Vec<&'a Arc<Version>> {
    let (mut found, mut seen) = (vec![], HashSet::new());
    let mut next: Vec<&Arc<Version>> = documents.into_iter().flat_map(|document| &document.history.others).collect();
    while let Some(version) = next.pop() {
        if seen.insert(Arc::as_ptr(version)) {
            next.extend(version.branch.iter().chain([&version.document]).flat_map(|document| &document.history.others));
            found.push(version);
        }
    }
    found
}

/// Every document in the versions of these documents. Versions share the documents they have in common, and each comes once.
pub(super) fn hidden_in<'a>(documents: impl IntoIterator<Item = &'a Arc<Document>>) -> Vec<&'a Arc<Document>> {
    let mut seen = HashSet::new();
    versions_in(documents).into_iter().flat_map(|version| version.branch.iter().chain([&version.document])).filter(|document| seen.insert(Arc::as_ptr(document))).collect()
}

/// The questions without an answer among these documents, and everything below them.
pub(super) fn unfinished_in<'a>(documents: impl IntoIterator<Item = &'a Arc<Document>>) -> HashSet<String> {
    let documents: Vec<&Arc<Document>> = documents.into_iter().collect();
    let mut found: HashSet<String> = documents.iter().filter(|document| document.is_pending).map(|document| document.id.clone()).collect();
    let mut count = 0;
    while count < found.len() {
        count = found.len();
        let below: Vec<String> = documents.iter().filter(|document| document.parent_id.as_ref().is_some_and(|parent| found.contains(parent))).map(|document| document.id.clone()).collect();
        found.extend(below);
    }
    found
}

impl Canvas {
    /// Every document whose text was written after this one and may rest on it, without the document itself.
    /// Questions in empty space are about the whole canvas, so they rest on the starting document.
    pub fn below(&self, id: &str) -> Vec<String> {
        let mut found = self.branch(id).split_off(1);
        if id == self.root_id {
            let free: Vec<String> = self.documents.values().filter(|document| document.parent_id.is_none() && document.id != id && document.is_ask()).map(|document| document.id.clone()).collect();
            found.extend(free.iter().flat_map(|free| self.branch(free)));
        }
        found
    }

    /// The documents that the answer to this one rests on, from the nearest to the first.
    fn above(&self, id: &str) -> Vec<&Document> {
        let mut path = self.trail(id);
        path.pop();
        let is_free = path.is_empty() && id != self.root_id;
        path.reverse();
        path.extend(self.document(&self.root_id).filter(|_| is_free));
        path
    }

    /// All questions, those above before those below, as groups that do not rest on each other. Each group is named by its first question.
    pub fn first_asks(&self) -> Vec<String> {
        self.documents.values().filter(|document| document.is_ask() && !self.above(&document.id).iter().any(|above| above.is_ask())).map(|document| document.id.clone()).collect()
    }

    /// The questions about the same document, with this one.
    pub fn sibling_asks(&self, id: &str) -> Vec<String> {
        let Some(document) = self.document(id).filter(|_| id != self.root_id) else { return vec![] };
        self.documents.values().filter(|other| other.parent_id == document.parent_id && other.id != self.root_id && other.is_ask()).map(|other| other.id.clone()).collect()
    }

    /// All versions of a document, from the oldest to the newest.
    pub fn versions(&self, id: &str) -> Vec<&Document> {
        let Some(document) = self.document(id) else { return vec![] };
        let mut versions: Vec<&Document> = document.history.others.iter().map(|version| &*version.document).collect();
        versions.insert(document.history.at.min(versions.len()), document);
        versions
    }


    /// A version of a document that is not in the canvas, by its place among those.
    pub fn hidden_version(&self, id: &str, version: usize) -> Option<&Arc<Document>> {
        self.document(id)?.history.others.get(version).map(|version| &version.document)
    }

    /// Whether the canvas has this document, in the canvas or in a version.
    pub fn knows(&self, id: &str) -> bool {
        self.documents.contains_key(id) || hidden_in(self.documents.values()).iter().any(|document| document.id == id)
    }

    /// Every file that a version needs, or a change of an agent that can still be undone.
    pub(super) fn hidden_assets(&self) -> BTreeSet<String> {
        hidden_in(self.documents.values().chain(self.state.log.documents())).into_iter().chain(self.state.log.documents()).flat_map(|document| assets::references(document)).collect()
    }

    pub fn asking(&self, id: &str) -> Option<Asking> {
        self.state.asking.get(id).copied()
    }

    /// The words of a question that was not answered yet.
    pub fn draft(&self, id: &str) -> Option<&str> {
        self.state.drafts.get(id).map(String::as_str)
    }

    pub fn set_draft(&mut self, id: &str, draft: Option<&str>) {
        match draft {
            Some(draft) => drop(self.state.drafts.insert(id.to_string(), draft.to_string())),
            None => drop(self.state.drafts.shift_remove(id)),
        }
    }

    /// The words in a field that were not sent yet.
    pub fn unsent(&self, field: Field) -> &str {
        self.state.unsent.get(&field.key()).map_or("", String::as_str)
    }

    /// Keeps the words in a field until they are sent. Returns whether they are other ones.
    pub fn set_unsent(&mut self, field: Field, words: &str) -> bool {
        if self.unsent(field) == words {
            return false;
        }
        match words {
            "" => drop(self.state.unsent.shift_remove(&field.key())),
            words => drop(self.state.unsent.insert(field.key(), words.to_string())),
        }
        true
    }

    /// Forgets what was written for cards that the person deleted.
    pub fn forget_words(&mut self, ids: &[String]) {
        for id in ids {
            self.set_draft(id, None);
            self.set_unsent(Field::Below(id), "");
            self.set_unsent(Field::Passage(id), "");
        }
    }

    /// Forgets everything about cards that are gone.
    pub fn forget_gone(&mut self, ids: &[String]) {
        self.forget_asking(ids);
        self.state.unsettled.retain(|id, _| !ids.contains(id));
    }

    /// Forgets what was to happen with these questions.
    pub fn forget_asking<'a>(&mut self, ids: impl IntoIterator<Item = &'a String>) {
        for id in ids {
            self.state.asking.shift_remove(id);
        }
    }

    /// Asks a question again as soon as the answers above it are there. With `branch`, the questions below it follow.
    pub fn ask_again(&mut self, id: &str, branch: bool) {
        self.look_by_words(id);
        self.state.asking.insert(id.to_string(), Asking { state: State::Queued, branch });
        for below in self.below(id) {
            self.state.asking.shift_remove(&below);
            if branch && self.documents[&below].is_ask() {
                self.state.asking.insert(below, Asking { state: State::Queued, branch: true });
            }
        }
    }

    /// Whether a card is about a passage and nobody knows now where that is. A question like that must not go out.
    pub fn lacks_passage(&self, id: &str) -> bool {
        self.state.unsettled.contains_key(id) || self.document(id).is_some_and(Document::lacks_passage)
    }

    /// The passages that have to be found again, by the cards that are about them.
    pub fn unsettled(&self) -> impl Iterator<Item = (&str, &Unsettled)> {
        self.state.unsettled.iter().map(|(id, unsettled)| (id.as_str(), unsettled))
    }

    /// Takes away every passage of a text that has just changed, in the same step as the change. A place that was not found yet stays the one to look for.
    pub(super) fn unsettle(&mut self, id: &str) {
        let Some(version) = self.document(id).filter(|document| document.is_ask() && !document.history.others.is_empty()).map(|document| document.history.from) else { return };
        // A place in a PDF never changes.
        let is_about_text = |document: &&Document| document.origin["anchor"]["pdf"].is_null() && document.origin["selected_text"].as_str().is_some_and(|text| !text.is_empty());
        let cards: Vec<String> = self.children(id).filter(is_about_text).map(|document| document.id.clone()).collect();
        for card in cards {
            match self.document_mut(&card).and_then(|document| document.origin.get_mut("anchor")).map(Value::take).filter(|anchor| !anchor.is_null()) {
                Some(anchor) => drop(self.state.unsettled.entry(card).or_insert(Unsettled { anchor, version: Some(version) })),
                // It was gone from the text before, and may be in this one.
                None => self.look_by_words(&card),
            }
        }
    }

    /// The same for a text that has no version from before. The passages are looked for by their words.
    pub(super) fn unsettle_by_words(&mut self, id: &str) {
        let is_about_text = |document: &&Document| document.origin["anchor"]["pdf"].is_null() && document.origin["selected_text"].as_str().is_some_and(|text| !text.is_empty());
        let cards: Vec<String> = self.children(id).filter(is_about_text).map(|document| document.id.clone()).collect();
        for card in cards {
            if let Some(anchor) = self.document_mut(&card).and_then(|document| document.origin.get_mut("anchor")) {
                *anchor = Value::Null;
            }
            self.look_by_words(&card);
        }
    }

    /// The same for cards that are not in the canvas for a moment while the text above them changes.
    pub fn unsettle_again(&mut self, id: &str) {
        if self.document(id).is_some_and(|document| !document.is_pending) {
            self.unsettle(id);
        }
    }

    /// Looks for a passage by its words when nobody knows its place.
    pub(super) fn look_by_words(&mut self, id: &str) {
        if self.document(id).is_some_and(Document::lacks_passage) {
            self.state.unsettled.entry(id.to_string()).or_insert(Unsettled { anchor: Value::Null, version: None });
        }
    }

    /// Writes where a passage is now, or that it is gone. Something may have changed since the search began, and then the search says nothing.
    pub fn settle(&mut self, id: &str, searched: &Unsettled, anchor: Option<&Value>) {
        if self.state.unsettled.get(id) != Some(searched) {
            return;
        }
        self.set_passage(id, anchor, None);
        // A change by hand can bring a lost passage back, and its question goes on.
        if !self.lacks_passage(id)
            && let Some(asking) = self.state.asking.get_mut(id).filter(|asking| asking.state == State::Lost)
        {
            asking.state = State::Queued;
        }
    }

    /// Keeps a question back until its passage is found. An unfinished version goes away, because it was to be about the old one.
    pub fn wait_for_passage(&mut self, id: &str) {
        self.give_up_version(id);
        let branch = self.asking(id).is_some_and(|asking| asking.branch);
        self.ask_again(id, branch);
    }

    /// Gives a question or a note the passage that it is about now, or none.
    pub fn set_passage(&mut self, id: &str, anchor: Option<&Value>, selected_text: Option<&str>) {
        self.state.unsettled.shift_remove(id);
        let Some(origin) = self.document_mut(id).and_then(|document| document.origin.as_object_mut()) else { return };
        origin.insert("anchor".into(), anchor.and_then(anchor::normalize).unwrap_or_default());
        if let Some(text) = selected_text {
            origin.insert("selected_text".into(), text.trim().into());
        }
    }

    /// Makes a new version of every question that waits for nothing any more, and returns these questions.
    pub fn begin_ready(&mut self, now: &str) -> Vec<String> {
        let is_open = |id: &str| self.documents.contains_key(id) && !self.state.unsettled.contains_key(id) && !self.above(id).iter().any(|above| above.is_ask() && (above.is_pending || self.asking(&above.id).is_some_and(|asking| asking.state != State::Failed)));
        let ready: Vec<(String, bool)> = self.state.asking.iter().filter(|(id, asking)| asking.state == State::Queued && is_open(id)).map(|(id, asking)| (id.clone(), asking.branch)).collect();
        let mut begun = vec![];
        for (id, branch) in ready {
            if self.lacks_passage(&id) {
                self.state.asking.insert(id, Asking { state: State::Lost, branch });
            } else {
                self.begin_version(&id, branch, now);
                begun.push(id);
            }
        }
        begun
    }

    /// Takes the drafts of these questions away, to keep them with a version.
    fn take_drafts(&mut self, ids: &[String]) -> IndexMap<String, String> {
        ids.iter().filter_map(|id| self.state.drafts.shift_remove_entry(id)).collect()
    }

    /// Puts the document as it is now among its versions. The copy in the canvas becomes the newest one, with or without the cards below it.
    fn keep_version(&mut self, id: &str, keeps_branch: bool, drafts: IndexMap<String, String>) {
        let below = self.below(id);
        let branch: Vec<Arc<Document>> = self.documents.values().filter(|document| below.contains(&document.id)).cloned().collect();
        if !keeps_branch {
            self.forget_gone(&below);
            self.documents.retain(|other, _| !below.contains(other));
        }
        let Some(document) = self.document_mut(id) else { return };
        let mut history = std::mem::take(&mut document.history);
        let from = history.at.min(history.others.len());
        history.others.insert(from, Arc::new(Version { document: Arc::new(document.clone()), branch, drafts }));
        document.history = History { at: history.others.len(), from, others: history.others };
    }

    /// Empties a document for a new answer.
    fn begin_version(&mut self, id: &str, branch: bool, now: &str) {
        let question = self.draft(id).map(str::to_string);
        if self.documents[id].is_pending {
            // Nothing is lost when a question without an answer is asked again.
            self.state.asking.shift_remove(id);
        } else {
            // Its own draft goes with the request until the answer arrives.
            let drafts = if branch { IndexMap::new() } else { self.take_drafts(&self.below(id)) };
            self.keep_version(id, branch, drafts);
            self.state.asking.insert(id.to_string(), Asking { state: State::Running, branch });
        }
        let parent = self.documents[id].parent_id.clone();
        let base_url = parent.and_then(|parent| self.document(&parent)?.base_url.clone()).and_then(|address| anchor::web_address(&address));
        let document = self.document_mut(id).expect("it was just there");
        if let Some(question) = question {
            document.set_question(&question);
        }
        document.is_pending = true;
        document.markdown.clear();
        document.base_url_source = base_url.is_some().then(|| "inherited".to_string());
        document.base_url = base_url;
        document.created_at = Some(now.to_string());
        for name in ["answer", "attention", "learn", "generated_images"] {
            document.extensions.shift_remove(name);
        }
        self.runs.remove(id);
    }

    /// Drops a version that will not be finished, and brings back the one it was made from. The new words of the question stay as a draft.
    pub fn give_up_version(&mut self, id: &str) {
        let Some(Asking { state: State::Running, branch }) = self.asking(id) else { return };
        self.runs.remove(id);
        let Some(document) = self.document_mut(id) else { return };
        let mut history = std::mem::take(&mut document.history);
        let version = history.others.remove(history.from);
        let mut before = Document::clone(&version.document);
        let by = (document.position.0 - before.position.0, document.position.1 - before.position.1);
        before.take_place_of(document);
        // The person may have selected the passage again just before, and does not have to do it twice.
        for name in ["anchor", "selected_text"] {
            if let (Some(origin), Some(value)) = (before.origin.as_object_mut(), document.origin.get(name)) {
                origin.insert(name.into(), value.clone());
            }
        }
        before.history = History { at: history.from, from: 0, others: history.others };
        *document = before;
        for below in self.below(id) {
            if self.asking(&below).is_some_and(Asking::is_waiting) {
                self.state.asking.shift_remove(&below);
            }
        }
        if !branch {
            self.add_branch(shifted(&version.branch, by));
            self.state.drafts.extend(version.drafts.clone());
        }
        self.state.asking.insert(id.to_string(), Asking { state: State::Failed, branch });
    }

    fn add_branch(&mut self, branch: Vec<Arc<Document>>) {
        for document in branch {
            self.documents.entry(document.id.clone()).or_insert(document);
        }
    }

    /// Brings back every version that nobody finishes any more, because the app has ended or the file comes from elsewhere. Returns whether anything has changed.
    /// Questions below a lost passage still wait for the person. No other question waits, so that nothing is asked at the next start.
    pub fn give_up_unfinished(&mut self) -> bool {
        let in_state = |canvas: &Canvas, state| canvas.state.asking.iter().filter(|(_, asking)| asking.state == state).map(|(id, _)| id.clone()).collect::<Vec<_>>();
        let unfinished = in_state(self, State::Running);
        unfinished.iter().for_each(|id| self.give_up_version(id));
        // The search for this passage goes on when the canvas opens, and must not ask the question.
        let searched: Vec<String> = in_state(self, State::Lost).into_iter().filter(|id| self.state.unsettled.contains_key(id)).collect();
        self.forget_asking(&searched);
        let is_below_lost = |id: &String| self.above(id).iter().any(|above| self.asking(&above.id).is_some_and(|asking| asking.state == State::Lost));
        let idle: Vec<String> = in_state(self, State::Queued).into_iter().filter(|id| !is_below_lost(id)).collect();
        self.forget_asking(&idle);
        !unfinished.is_empty() || !searched.is_empty() || !idle.is_empty()
    }

    /// Puts another version in the canvas, with what stood below it. The one that was there is kept in the same way.
    pub fn show_version(&mut self, id: &str, version: usize) -> Result<()> {
        self.give_up_version(id);
        let Some(document) = self.document(id) else { return Ok(()) };
        let at = document.history.at.min(document.history.others.len());
        ensure!(version < document.history.count(), "There is no such version.");
        if version == at {
            return Ok(());
        }
        let below = self.below(id);
        let chosen = document.history.others[if version > at { version - 1 } else { version }].clone();
        ensure!(chosen.branch.iter().all(|document| below.contains(&document.id) || !self.documents.contains_key(&document.id)), "A card of this version is already elsewhere on the canvas.");
        let has_name_of_canvas = id == self.root_id && self.title == document.title;
        self.forget_asking(below.iter().chain([&id.to_string()]));
        let drafts = self.take_drafts(&[&[id.to_string()], below.as_slice()].concat());
        self.keep_version(id, false, drafts);
        self.state.drafts.extend(chosen.drafts.clone());
        let document = self.document_mut(id).expect("it was just there");
        let mut history = std::mem::take(&mut document.history);
        history.others.remove(version);
        let mut shown = Document::clone(&chosen.document);
        let by = (document.position.0 - shown.position.0, document.position.1 - shown.position.1);
        shown.take_place_of(document);
        shown.take_passage_of(document);
        shown.history = History { others: history.others, at: version, from: 0 };
        let title = shown.title.clone();
        let is_about_other_words = shown.origin["selected_text"] != document.origin["selected_text"];
        *document = shown;
        self.add_branch(shifted(&chosen.branch, by));
        if is_about_other_words {
            self.state.unsettled.shift_remove(id);
        }
        // A card that was put away before its passage was found again has only the words.
        let children: Vec<String> = self.children(id).map(|child| child.id.clone()).collect();
        children.iter().map(String::as_str).chain([id]).for_each(|id| self.look_by_words(id));
        if has_name_of_canvas {
            self.title = title;
        }
        Ok(())
    }

    /// Makes a version with the text that the person wrote. The cards below it stay, and the version before keeps its own. Returns whether the text is new.
    pub fn edit_answer(&mut self, id: &str, markdown: &str, now: &str) -> bool {
        let is_new = self.document(id).is_some_and(|document| document.is_ask() && !document.is_pending && !markdown.trim().is_empty() && document.markdown.trim() != markdown.trim());
        if !is_new {
            return false;
        }
        let drafts = self.take_drafts(&[id.to_string()]);
        self.keep_version(id, true, drafts);
        self.state.asking.shift_remove(id);
        let document = self.document_mut(id).expect("it was just there");
        document.markdown = blocks::with_ids(markdown.trim());
        document.created_at = Some(now.to_string());
        let mut answer = document.extension("answer").as_object().cloned().unwrap_or_default();
        answer.insert("edited".into(), true.into());
        document.extensions.insert("answer".into(), answer.into());
        self.unsettle(id);
        true
    }
}

/// The name under which a document keeps its versions in the file, and the one under which the starting document keeps the documents in them.
pub(super) const VERSIONS: &str = "ask_versions";
pub(super) const ARCHIVE: &str = "ask_archive";

pub(super) fn write_words(words: &IndexMap<String, String>) -> Map<String, Value> {
    words.iter().map(|(key, words)| (key.clone(), words.clone().into())).collect()
}

pub(super) fn read_words(value: &Value) -> IndexMap<String, String> {
    value.as_object().into_iter().flatten().filter_map(|(key, words)| Some((key.clone(), words.as_str()?.to_owned()))).collect()
}

/// Documents that are not in the canvas, each written once. A version names them by their place.
#[derive(Default)]
pub(super) struct Archive {
    places: HashMap<*const Document, usize>,
    documents: Vec<Value>,
    /// Whether it also takes what is unfinished, which the file must not have.
    has_state: bool,
}

impl Archive {
    pub fn with_state() -> Archive {
        Archive { has_state: true, ..Default::default() }
    }

    /// The versions of a document as they are saved.
    pub fn write(&mut self, canvas: &Canvas, history: &History) -> Option<Value> {
        if history.others.is_empty() {
            return None;
        }
        let others: Vec<Value> = history.others.iter().map(|version| {
            let left_out = if self.has_state { HashSet::new() } else { unfinished_in(&version.branch) };
            let branch: Vec<usize> = version.branch.iter().filter(|document| !left_out.contains(&document.id)).map(|document| self.place(canvas, document)).collect();
            let mut raw = json!({ "node": self.place(canvas, &version.document), "branch": branch });
            if self.has_state {
                raw["drafts"] = write_words(&version.drafts).into();
            }
            raw
        }).collect();
        Some(json!({ "at": history.at, "from": history.from, "others": others }))
    }

    pub fn place(&mut self, canvas: &Canvas, document: &Arc<Document>) -> usize {
        if let Some(place) = self.places.get(&Arc::as_ptr(document)) {
            return *place;
        }
        let versions = self.write(canvas, &document.history);
        let mut raw = json_canvas::write_node(canvas, document, document.position, versions);
        raw["parent"] = document.parent_id.clone().into();
        self.documents.push(raw);
        self.places.insert(Arc::as_ptr(document), self.documents.len() - 1);
        self.documents.len() - 1
    }

    pub fn nodes(self) -> Vec<Value> {
        self.documents
    }
}

/// Reads the versions of a document. `documents` are those of the archive before it.
pub(super) fn read_history(value: &Value, documents: &[Arc<Document>]) -> Result<History> {
    let document = |place: &Value| place.as_u64().and_then(|place| documents.get(place as usize)).cloned();
    let others = value["others"].as_array().into_iter().flatten().map(|version| {
        let branch = version["branch"].as_array()?.iter().map(document).collect::<Option<Vec<_>>>()?;
        Some(Arc::new(Version { document: document(&version["node"])?, branch, drafts: read_words(&version["drafts"]) }))
    });
    let others = others.collect::<Option<Vec<_>>>();
    let place = |name: &str| value[name].as_u64().map(|place| place as usize);
    let history = others.zip(place("at")).zip(place("from")).map(|((others, at), from)| History { others, at, from });
    let history = history.filter(|history| history.at <= history.others.len() && history.from < history.others.len());
    history.ok_or_else(|| anyhow::anyhow!("Persisted versions are invalid"))
}

pub(super) fn read_unsettled(value: &Value) -> Unsettled {
    Unsettled { anchor: anchor::normalize(&value["anchor"]).unwrap_or_default(), version: value["version"].as_u64().map(|version| version as usize) }
}

pub(super) fn write_unsettled(unsettled: &IndexMap<String, Unsettled>) -> Map<String, Value> {
    unsettled.iter().map(|(id, unsettled)| (id.clone(), json!({ "anchor": unsettled.anchor, "version": unsettled.version }))).collect()
}

pub(super) fn write_asking(asking: &IndexMap<String, Asking>) -> Map<String, Value> {
    let name = |state| match state {
        State::Queued => "queued",
        State::Running => "running",
        State::Lost => "lost",
        State::Failed => "failed",
    };
    asking.iter().map(|(id, asking)| (id.clone(), json!({ "state": name(asking.state), "branch": asking.branch }))).collect()
}

pub(super) fn read_asking(value: &Value) -> Option<Asking> {
    let state = match value["state"].as_str()? {
        "queued" => State::Queued,
        "running" => State::Running,
        "lost" => State::Lost,
        "failed" => State::Failed,
        _ => return None,
    };
    Some(Asking { state, branch: value["branch"] == true })
}

#[cfg(test)]
mod tests;
