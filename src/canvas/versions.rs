//! Asks questions again and shows their versions. A new answer comes on top, and the ones before it stay below with their cards.

use super::{CanvasView, agent, asking::Passage, library::ago, reader::BAR};
use crate::{
    ai::{Failure, Kind, Part},
    book::{Canvas, Document, ids, shorten, versions::{State, Unsettled}},
    controls::{icon, popover, press, with_menu_keys},
    text::{passages::find_again, source},
    theme::{MEDIUM, Theme},
};
use gpui::{
    Anchor, AnyElement, AppContext, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Task, Window, anchored, div, point,
    prelude::FluentBuilder, px,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashSet},
    sync::Arc,
    time::Instant,
};

/// How wide the list of versions is.
const LIST: f32 = 340.;

/// The open list of versions.
struct List {
    card: String,
    /// What it belongs to.
    place: Bounds<Pixels>,
    opened_at: Instant,
    focus: FocusHandle,
}

#[derive(Default)]
pub(super) struct Again {
    list: Option<List>,
    /// The question whose passage the person selects now.
    selecting: Option<String>,
    /// The questions that go out without their pictures the next time.
    text_only: HashSet<String>,
    /// The question in the reader that was clicked last, until the next click.
    clicked: Option<String>,
}

impl Again {
    /// Whether a question goes out without its pictures now.
    pub fn takes_text_only(&mut self, id: &str) -> bool {
        self.text_only.remove(id)
    }
}

/// Looks for passages of one text in the text that has taken its place. It belongs on another thread.
pub(super) struct Search {
    document: Arc<Document>,
    before: Option<Arc<Document>>,
    /// The version of `before`.
    version: Option<usize>,
    /// The cards that are about the passages, with what is known about each and its words.
    cards: Vec<(String, Unsettled, Value)>,
}

/// Where the passages are now, or none for each that is gone.
pub(super) struct Found {
    document: Arc<Document>,
    places: Vec<(String, Unsettled, Option<Value>)>,
}

impl Search {
    /// Everything that has to be found in a canvas. A text that is still being written has nothing to find yet.
    pub fn all(canvas: &Canvas) -> Vec<Search> {
        let mut searches: Vec<Search> = vec![];
        for (id, unsettled) in canvas.unsettled() {
            let Some(card) = canvas.document(id) else { continue };
            let Some(document) = card.parent_id.as_ref().and_then(|parent| canvas.documents.get(parent)).filter(|document| !document.is_pending) else { continue };
            let entry = (id.to_string(), unsettled.clone(), card.origin["selected_text"].clone());
            match searches.iter_mut().find(|search| search.document.id == document.id && search.version == unsettled.version) {
                Some(search) => search.cards.push(entry),
                None => {
                    let before = unsettled.version.and_then(|version| canvas.hidden_version(&document.id, version)).cloned();
                    searches.push(Search { document: document.clone(), before, version: unsettled.version, cards: vec![entry] });
                }
            }
        }
        searches
    }

    pub fn run(self) -> Found {
        let origins: Vec<Value> = self.cards.iter().map(|(_, unsettled, words)| json!({ "anchor": unsettled.anchor, "selected_text": words })).collect();
        let anchors = find_again(self.before.as_deref(), &self.document, &origins.iter().collect::<Vec<_>>());
        Found { document: self.document, places: self.cards.into_iter().zip(anchors).map(|((id, unsettled, _), anchor)| (id, unsettled, anchor)).collect() }
    }
}

impl Found {
    /// Writes the places into the document, if its text is still the one that was searched. Otherwise a later search does it.
    pub fn apply(&self, canvas: &mut Canvas) {
        if canvas.document(&self.document.id).is_some_and(|document| !document.is_pending && document.markdown == self.document.markdown) {
            self.places.iter().for_each(|(id, unsettled, anchor)| canvas.settle(id, unsettled, anchor.as_ref()));
        }
    }
}

/// Which questions are asked again.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    One,
    /// The question and every question below it.
    Branch,
    /// The questions about the same document.
    Siblings,
    /// All questions of the canvas.
    Tree,
}

impl CanvasView {
    /// The questions that start with this scope. The ones below them follow, unless each is asked alone.
    pub(super) fn starts(&self, id: &str, scope: Scope) -> Vec<String> {
        let Some(canvas) = &self.canvas else { return vec![] };
        match scope {
            Scope::One | Scope::Branch => vec![id.to_string()],
            Scope::Siblings => canvas.sibling_asks(id),
            Scope::Tree => canvas.first_asks(),
        }
    }

    /// Why a question and what is below it cannot change now.
    fn obstacle(&self, id: &str, cx: &Context<Self>) -> Option<&'static str> {
        let canvas = self.canvas.as_ref()?;
        let is_written = |id: &String| self.running.contains_key(id) || self.is_with_agent(id, cx);
        if canvas.asking(id).is_some_and(|asking| asking.is_waiting()) {
            return Some("This question is waiting. Stop it first.");
        }
        let below = canvas.below(id);
        if below.iter().chain([&id.to_string()]).any(is_written) {
            return Some("An answer here is still being written.");
        }
        // The version that is put away would not know where these passages were.
        canvas.unsettled().any(|(card, _)| below.iter().any(|below| below == card)).then_some("Still looking for the passages in this text. Try again in a moment.")
    }

    /// Asks questions again. Each new answer becomes a version of its own.
    pub(super) fn rewrite(&mut self, id: &str, scope: Scope, cx: &mut Context<Self>) {
        let starts = self.starts(id, scope);
        if let Some(reason) = starts.iter().find_map(|id| self.obstacle(id, cx)) {
            return self.show_toast(reason, cx);
        }
        self.ask_again(&starts, matches!(scope, Scope::Branch | Scope::Tree), cx);
    }

    fn ask_again(&mut self, starts: &[String], branch: bool, cx: &mut Context<Self>) {
        // A branch that comes back later would not know its place in the new version.
        self.drop_toast(true);
        self.finish_removal(cx);
        let Some(canvas) = &mut self.canvas else { return };
        starts.iter().for_each(|id| canvas.ask_again(id, branch));
        self.go_on(cx);
    }

    /// Follows the passages after a text has changed, and asks what waited for it.
    pub(super) fn text_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        // A branch that can still come back was not there when the text changed.
        self.with_removed(|canvas| canvas.unsettle_again(id));
        self.go_on(cx);
    }

    /// Asks every question that is ready, and looks for the passages of the others. Each of those goes out when its own is found.
    pub(super) fn go_on(&mut self, cx: &mut Context<Self>) {
        self.ask_ready(cx);
        let mut searches = vec![];
        self.with_removed(|canvas| searches = Search::all(canvas));
        let Some(canvas) = self.canvas.as_ref().map(|canvas| canvas.id.clone()).filter(|_| !searches.is_empty()) else { return };
        let work = cx.background_spawn(async move { searches.into_iter().map(Search::run).collect::<Vec<Found>>() });
        cx.spawn(async move |canvas_view, cx| {
            let found = work.await;
            if !canvas_view.update(cx, |canvas_view, cx| canvas_view.take_found(&canvas, &found, cx)).unwrap_or(false) {
                // The person has gone to another canvas in the meantime, or has closed the window.
                cx.update(|cx| agent::go_on_behind(&canvas, &found, cx));
            }
        })
        .detach();
    }

    /// Takes over where the passages are now. Returns whether they are in the open canvas.
    pub(super) fn take_found(&mut self, canvas: &str, found: &[Found], cx: &mut Context<Self>) -> bool {
        if self.canvas.as_ref().is_none_or(|open| open.id != canvas) {
            return false;
        }
        self.with_removed(|canvas| found.iter().for_each(|found| found.apply(canvas)));
        for found in found {
            if let Some(card) = self.index_of(&found.document.id).filter(|_| !self.layouts.contains_key(&found.document.id)) {
                self.find_anchors_in(card);
            }
        }
        self.ask_ready(cx);
        true
    }

    /// Asks every question that waits for nothing any more.
    pub(super) fn ask_ready(&mut self, cx: &mut Context<Self>) {
        let Some(ready) = self.change_cards(|canvas| canvas.begin_ready(&ids::now()), cx) else { return };
        self.sync_cards(&ready, cx);
        ready.iter().for_each(|id| self.start_answer(id, cx));
        self.save_soon(false, cx);
    }

    /// Shows the answer from before again, because there is no new one.
    pub(super) fn bring_back(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(canvas) = &mut self.canvas {
            canvas.give_up_version(id);
            self.sync_cards(&[id.to_string()], cx);
            self.save_soon(false, cx);
        }
    }

    /// Whether the question is asked again now, so that the answer from before comes back if there is no new one.
    pub(super) fn has_answer_before(&self, id: &str) -> bool {
        self.canvas.as_ref().and_then(|canvas| canvas.asking(id)).is_some_and(|asking| asking.state == State::Running)
    }

    /// Versions that nobody will finish go away before the canvas is saved for the last time. An agent goes on with its own.
    pub(super) fn give_up_unfinished(&mut self, cx: &mut Context<Self>) {
        if !self.has_agent(cx) && self.canvas.as_mut().is_some_and(Canvas::give_up_unfinished) {
            self.is_canvas_changed = true;
            self.saving = Some(Task::ready(()));
        }
    }

    /// Stops an answer, or keeps a question from being asked again.
    pub(super) fn stop(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(running) = self.running.get(id) {
            running.stop();
            // Its thread goes on until a tool returns, which can take minutes. Nothing that it says after this arrives.
            return self.receive(id, Part::End(Err(Failure::new(Kind::Stopped, "Stopped."))), cx);
        }
        if self.has_answer_before(id) {
            self.tell_agent_removed(&[id.to_string()], cx);
            return self.bring_back(id, cx);
        }
        let Some(canvas) = &mut self.canvas else { return };
        let below = canvas.below(id);
        canvas.forget_asking(below.iter().chain([&id.to_string()]));
        if self.again.selecting.as_deref() == Some(id) {
            self.again.selecting = None;
        }
        self.sync_cards(&[], cx);
        self.save_soon(false, cx);
    }

    pub(super) fn can_stop(&self, id: &str) -> bool {
        self.index_of(id).is_some_and(|card| self.cards[card].can_stop())
    }

    /// Does what the button below an answer says.
    pub(super) fn retry(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.canvas.as_ref().and_then(|canvas| canvas.asking(id)).map(|asking| asking.state) {
            Some(State::Lost) => self.select_again(id, window, cx),
            _ => self.try_once_more(id, cx),
        }
    }

    pub(super) fn try_once_more(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.canvas.as_ref().and_then(|canvas| canvas.asking(id)).filter(|asking| asking.state == State::Failed) {
            Some(asking) => self.rewrite(id, if asking.branch { Scope::Branch } else { Scope::One }, cx),
            None if self.canvas.as_ref().and_then(|canvas| canvas.draft(id)).is_some() => self.rewrite(id, Scope::One, cx),
            None => self.start_answer(id, cx),
        }
    }

    pub(super) fn try_text_only(&mut self, id: &str, cx: &mut Context<Self>) {
        self.again.text_only.insert(id.to_string());
        self.try_once_more(id, cx);
    }

    /// Whether a question has no answer, or no new one, and can be asked again as it is.
    pub(super) fn can_try(&self, id: &str) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| canvas.document(id).is_some_and(|document| document.is_pending) || canvas.asking(id).is_some_and(|asking| asking.state == State::Failed))
    }

    // The passage that a question is about.

    /// Leads to the text in which the person selects the passage again.
    fn select_again(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(source) = self.index_of(id).and_then(|card| self.parents[card]) else { return };
        let source_id = self.cards[source].id.clone();
        self.again.selecting = Some(id.to_string());
        if self.reader.is_shown {
            self.open_in_reader(&source_id, window, cx);
        } else {
            self.selected_card = Some(source_id);
            self.dive_to(source, false, cx);
        }
        self.show_toast("Select the passage for this question. Press Escape to cancel.", cx);
    }

    /// Whether the person was about to select a passage, and does not any more.
    pub(super) fn stop_selecting(&mut self, cx: &mut Context<Self>) -> bool {
        cx.notify();
        self.again.selecting.take().is_some()
    }

    /// Takes selected words as the passage of the question that waits for them. Returns whether there is one.
    pub(super) fn take_passage(&mut self, card: usize, passage: &Passage, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_source = |id: &String| self.index_of(id).is_some_and(|child| self.parents[child] == Some(card));
        let Some(id) = self.again.selecting.clone().filter(is_source) else { return false };
        // The question may have stopped waiting in the meantime, for example with another version of the text above it.
        if self.canvas.as_ref().and_then(|canvas| canvas.asking(&id)).is_none_or(|asking| asking.state != State::Lost) {
            self.again.selecting = None;
            return false;
        }
        let (anchor, words) = self.anchor_for(card, passage);
        self.again.selecting = None;
        (self.selection, self.content.picked) = (None, None);
        self.close_lightbox(window, cx);
        let Some(canvas) = &mut self.canvas else { return false };
        let branch = canvas.asking(&id).is_none_or(|asking| asking.branch);
        canvas.set_passage(&id, Some(&anchor), Some(&words));
        self.ask_again(&[id], branch, cx);
        true
    }

    // Changing a question and an answer where they stand.

    /// Opens the words of a question. Returns whether the card is a question.
    pub(super) fn edit_question(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let id = self.cards[card].id.clone();
        let Some((canvas, document)) = self.canvas.as_ref().and_then(|canvas| Some((canvas, canvas.document(&id).filter(|document| document.is_ask())?))) else { return false };
        let text = canvas.draft(&id).map_or_else(|| document.whole_question(), str::to_string);
        match self.obstacle(&id, cx) {
            Some(reason) => self.show_toast(reason, cx),
            None => self.write_question(id, &text, window, cx),
        }
        true
    }

    pub(super) fn can_edit_text(&self, card: usize) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| canvas.can_edit_text(&self.cards[card].id))
    }

    /// Opens the text at a point of the window. A link and a marked passage do what they do with one click. In the document that
    /// a canvas is about, which came from elsewhere, a double-click selects a word to ask about.
    pub(super) fn edit_answer_at(&mut self, card: usize, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let is_source = self.cards[card].is_root && !self.is_ask(card);
        if is_source || !self.can_edit_text(card) || self.passage_at(card, at).is_some() || self.text_view(card).link_at(at).is_some() {
            return false;
        }
        let place = self.place_in_source(card, at);
        self.edit_answer(card, window, cx);
        self.put_caret(card, place, cx);
        true
    }

    /// Where a point of the window is in the Markdown text of a card.
    pub(super) fn place_in_source(&self, card: usize, at: Point<Pixels>) -> usize {
        let view = self.text_view(card);
        let (x, y) = view.to_text(at);
        let source = self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id)).map_or("", |document| &document.markdown);
        source::place_of(source, &view.layout.parsed.text, view.layout.index_at(x, y, view.shifts))
    }

    /// Goes on writing at a place in the words of a card that were just opened. They are not open when a message said why.
    pub(super) fn put_caret(&mut self, card: usize, place: usize, cx: &mut Context<Self>) {
        if let Some(field) = self.writing_in().filter(|_| self.is_writing_on(&self.cards[card].id)) {
            field.update(cx, |field, cx| field.set_caret(place, cx));
        }
    }

    /// Opens the question at a point of the canvas view, which is on it.
    pub(super) fn edit_question_at(&mut self, card: usize, (x, y): (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> bool {
        let live = self.cards[card].live();
        let (left, top) = live.question_origin();
        let shown = live.question.clone();
        if !self.edit_question(card, window, cx) {
            return false;
        }
        if let (Some(field), Some(shown)) = (self.writing_in(), shown) {
            let words = field.read(cx).draft(cx);
            self.put_caret(card, source::place_of(&words, &shown.parsed.text, shown.index_at(x - left, y - top, &[])), cx);
        }
        true
    }

    /// Opens the words of an answer or a document. Returns whether the card has some.
    pub(super) fn edit_answer(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.can_edit_text(card) {
            return false;
        }
        let id = self.cards[card].id.clone();
        let Some(text) = self.canvas.as_ref().and_then(|canvas| canvas.document(&id)).map(|document| document.markdown.clone()) else { return false };
        match self.obstacle(&id, cx) {
            Some(reason) => self.show_toast(reason, cx),
            None => self.write_answer(id, &text, window, cx),
        }
        true
    }

    /// Keeps the changed words of a question until it is asked. Words that are the same are no change.
    pub(super) fn keep_draft(&mut self, id: &str, text: Option<&str>, cx: &mut Context<Self>) {
        let Some(canvas) = &mut self.canvas else { return };
        let before = canvas.draft(id).map(str::to_string);
        let words = canvas.document(id).map(Document::whole_question).unwrap_or_default();
        let draft = text.map(str::trim).filter(|text| *text != words);
        if before.as_deref() != draft {
            canvas.set_draft(id, draft);
            self.save_soon(false, cx);
        }
    }

    /// Whether a question with these words asks for anything.
    pub(super) fn is_question(&self, id: &str, text: &str) -> bool {
        !text.trim().is_empty() || self.canvas.as_ref().and_then(|canvas| canvas.document(id)).is_some_and(Document::asks_without_words)
    }

    /// Saves what the person wrote, for an answer as a new version. The cards below it stay.
    pub(super) fn keep_answer(&mut self, id: &str, text: &str, cx: &mut Context<Self>) {
        self.drop_toast(true);
        self.finish_removal(cx);
        let Some(canvas) = &mut self.canvas else { return };
        let before = canvas.documents.get(id).cloned();
        if canvas.edit_text(id, text, &ids::now()) {
            self.delete_unused(&before.expect("it was changed"), cx);
            self.tell_agent_changed(&[id.to_string()], cx);
            self.sync_cards(&[id.to_string()], cx);
            self.text_changed(id, cx);
        }
    }

    /// Puts another version in the canvas view.
    pub(super) fn show_version(&mut self, id: &str, version: usize, cx: &mut Context<Self>) {
        if let Some(reason) = self.obstacle(id, cx) {
            return self.show_toast(reason, cx);
        }
        self.drop_toast(true);
        self.finish_removal(cx);
        let Some(before) = self.canvas.as_ref().map(|canvas| canvas.documents.clone()) else { return };
        if let Some(Err(error)) = self.change_cards(|canvas| canvas.show_version(id, version), cx) {
            return self.show_toast(error.to_string(), cx);
        }
        let Some(canvas) = &self.canvas else { return };
        // Both versions can have the same card, with another text in each.
        let is_same = |document: &Arc<Document>| before.get(&document.id).is_some_and(|before| Arc::ptr_eq(before, document));
        let changed: Vec<String> = canvas.documents.values().filter(|document| !is_same(document)).map(|document| document.id.clone()).collect();
        self.tell_agent_changed(&changed, cx);
        self.sync_cards(&changed, cx);
        self.go_on(cx);
    }

    // Cards.

    /// Makes the canvas view show what is in the canvas. Cards that are not in it any more go away, and new ones come.
    /// `remade` are the ones whose text is another one now.
    pub(super) fn sync_cards(&mut self, remade: &[String], cx: &mut Context<Self>) {
        let Some(canvas) = &self.canvas else { return };
        let gone: Vec<usize> = (0..self.cards.len()).filter(|card| canvas.document(&self.cards[*card].id).is_none()).collect();
        let known: HashSet<&str> = self.cards.iter().map(|card| card.id.as_str()).collect();
        let fresh: Vec<String> = canvas.documents.keys().filter(|id| !known.contains(id.as_str())).cloned().collect();
        if !gone.is_empty() {
            self.glows.clear();
            self.take_cards(&gone);
        }
        remade.iter().filter(|id| !fresh.contains(id)).for_each(|id| self.remake(id, cx));
        for id in &fresh {
            self.insert_card(id, cx);
        }
        self.link_cards();
        let changed: Vec<usize> = remade.iter().chain(&fresh).filter_map(|id| self.index_of(id)).collect();
        let around: BTreeSet<usize> = changed.iter().flat_map(|card| self.parents[*card].into_iter().chain([*card])).collect();
        around.into_iter().for_each(|card| self.find_anchors_in(card));
        let system = self.system(cx);
        let Some(canvas) = &self.canvas else { return };
        for card in &mut self.cards {
            let asking = canvas.asking(&card.id);
            if let Some(document) = canvas.document(&card.id).filter(|_| card.asking != asking) {
                card.change(|card| {
                    card.show_asking(asking, &system);
                    card.set_title(&document.title, &system);
                });
            }
        }
        if self.index_of(&self.current).is_none() {
            self.current = remade.iter().find(|id| canvas.document(id).is_some()).unwrap_or(&canvas.root_id).clone();
        }
        self.prune_trail(cx);
        cx.notify();
    }

    /// Makes a card anew in its place, because its document has another text.
    fn remake(&mut self, id: &str, cx: &mut Context<Self>) {
        let system = self.system(cx);
        let (Some(index), Some((canvas, document))) = (self.index_of(id), self.canvas.as_ref().and_then(|canvas| Some((canvas, canvas.document(id)?)))) else { return };
        let mut card = super::card::Card::new(canvas, document, &self.loads, &system);
        card.share_sizes(&self.content.pictures.sizes);
        let before = &self.cards[index];
        (card.has_letters, card.settled) = (before.has_letters, before.settled);
        // An answer goes on in the new card.
        if self.running.contains_key(id) {
            card.tail = before.tail.clone();
        }
        // A note that was docked gets a card of its own, and the other way round.
        let is_new_place = before.is_docked != card.is_docked;
        card.scroll_by(before.scroll);
        if let (Some(pin), Some(before)) = (&mut card.pin, &before.pin) {
            pin.card.scroll_by(before.card.scroll);
        }
        let needs_layout = self.running.get(id).is_some_and(|running| running.waits.is_some()) || card.parsed.is_rough || !card.parsed.figures.is_empty();
        self.cards[index] = card;
        self.order.retain(|other| *other != index || !self.cards[index].is_docked);
        if is_new_place && !self.cards[index].is_docked {
            self.order.push(index);
        }
        self.pins.retain(|other| *other != index);
        self.pins.extend(self.cards[index].pin.is_some().then_some(index));
        self.layouts.remove(id);
        self.selection.take_if(|selection| selection.card == index);
        self.popup.take_if(|popup| popup.is_on(id));
        self.content.forget_places();
        self.refresh_pane(id, &system);
        if needs_layout {
            self.lay_out_soon(id, cx);
        }
    }

    // The reader.

    /// Leads from the question at the top of a document to its source, and remembers it for a second click.
    pub(super) fn click_question(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_to_source(id, false, window, cx);
        self.again.clicked = Some(id.to_string());
    }

    /// Takes a press in the reader that may be the second click on a question. The first one has already led to the source, so this
    /// goes back and opens the question. Returns whether it was one.
    pub(super) fn click_question_twice(&mut self, clicks: usize, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let clicked = self.again.clicked.take().filter(|_| clicks == 2);
        let Some((id, card)) = clicked.and_then(|id| self.index_of(&id).map(|card| (id, card))) else { return false };
        if self.canvas.as_ref().and_then(|canvas| canvas.document(&id)).is_none_or(|document| !document.is_ask()) {
            return false;
        }
        self.open_in_reader(&id, window, cx);
        self.edit_question(card, window, cx)
    }

    // The list.

    /// Opens the list of versions at the edges of the card, or below the bar of its pane in the reader.
    pub(super) fn toggle_versions(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.reader.index_of(&self.cards[card].id).filter(|_| self.reader.is_shown) {
            let pane = self.pane_view(pane).clip;
            return self.toggle_versions_at(card, Bounds { origin: point(pane.right() - px(LIST), pane.top() + px(BAR)), size: Default::default() }, window, cx);
        }
        let (shown, camera) = (self.cards[card].live(), self.camera_of(card));
        self.toggle_versions_at(card, camera.place_rect(shown.stack().unwrap_or(shown.frame())), window, cx);
    }

    /// Opens the list of versions, or closes it when it is open.
    pub(super) fn toggle_versions_at(&mut self, card: usize, place: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.glide = None;
        let id = self.cards[card].id.clone();
        cx.notify();
        if self.again.list.take().is_some_and(|list| list.card == id) {
            return window.focus(&self.focus, cx);
        }
        // It would cover the list.
        self.close_note(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.again.list = Some(List { card: id, place, opened_at: Instant::now(), focus });
    }

    /// Whether the list is open and has the keyboard.
    #[cfg(test)]
    pub(super) fn is_choosing_version(&self, window: &Window, cx: &gpui::App) -> bool {
        self.again.list.as_ref().is_some_and(|list| list.focus.contains_focused(window, cx))
    }

    pub(super) fn close_versions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(list) = self.again.list.take() {
            if list.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn versions_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let list = self.again.list.as_ref()?;
        let canvas = self.canvas.as_ref()?;
        let theme = *cx.global::<Theme>();
        let (shown, opened_at, now) = (canvas.document(&list.card)?.history.at, list.opened_at, Timestamp::now());
        let rows = canvas.versions(&list.card).into_iter().enumerate().rev().map(|(version, document)| {
            let is_shown = version == shown;
            let (id, wash, bold) = (list.card.clone(), theme.highlight, theme.heading);
            let first_line = document.markdown.lines().map(|line| line.trim_start_matches('#').trim()).find(|line| !line.is_empty()).unwrap_or("No answer yet");
            let cut = |text: String| div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text);
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().text_size(px(11.)).text_color(theme.dim).child(cut(origin_of(document, version, now))))
                .child(div().font_weight(MEDIUM).text_color(theme.heading).child(cut(shorten(&document.whole_question().replace('\n', " "), 120))))
                .child(div().text_size(px(12.)).child(cut(shorten(first_line, 120))));
            press(("version", version), format!("Version {}{}", version + 1, if is_shown { ", shown" } else { "" }), &theme)
                .role(gpui::Role::MenuItem)
                .gap(px(9.))
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .hover(move |row| row.bg(wash).text_color(bold))
                .child(div().w(px(16.)).flex_none().when(is_shown, |mark| mark.child(icon("check", 14., theme.accent))))
                .child(words)
                .on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.show_version(&id, version, cx)))
        });
        let panel = with_menu_keys(popover(&theme).id("versions"), &list.focus)
            .role(gpui::Role::Menu)
            .aria_label("Versions")
            .on_key_down(cx.listener(|canvas_view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    canvas_view.close_versions(window, cx);
                    cx.stop_propagation();
                }
            }))
            // The press may be on what opened this list, which closes it too.
            .on_mouse_down_out(cx.listener(move |_, _, window, cx| {
                cx.defer_in(window, move |canvas_view, window, cx| {
                    if canvas_view.again.list.as_ref().is_some_and(|list| list.opened_at == opened_at) {
                        canvas_view.close_versions(window, cx);
                    }
                })
            }))
            .w(px(LIST))
            .max_h(px(420.))
            .overflow_y_scroll()
            .p(px(6.))
            .text_size(px(13.))
            .children(rows);
        let place = anchored().attach(list.place, Anchor::BottomLeft).anchor(Anchor::TopLeft).offset(point(px(0.), px(8.))).snap_to_window_with_margin(px(12.));
        Some(place.child(panel).into_any_element())
    }
}

/// Which version it is, who wrote it and when.
fn origin_of(document: &Document, version: usize, now: Timestamp) -> String {
    let answer = document.extension("answer");
    let model = answer["model"].as_str().filter(|model| !model.is_empty()).map(str::to_string);
    let edited = document.is_edited().then(|| "edited".to_string());
    let when = document.created_at.as_ref().map(|at| ago(at, now).trim_start_matches("Updated ").to_string());
    [Some(format!("Version {}", version + 1)), model, edited, when].into_iter().flatten().collect::<Vec<_>>().join(" · ")
}
