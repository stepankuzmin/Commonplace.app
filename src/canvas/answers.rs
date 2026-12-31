//! Asks questions and shows the answers in their cards while they arrive.

use super::{
    Canvas,
    asking::Passage,
    camera::Rect,
    paint,
    card::{self, Card, CHILD_SIZE, EM, Tail, em_for, text_width},
    fold,
    place::{Block, make_room, place_child},
    Drag,
};
use crate::{
    ai::{self, Failure, Kind, Part, Stop, prompts, title::first_heading},
    book::{Ask, New, Node, Run, Update, assets, ids},
    pdf::Region,
    pictures,
    settings::{self, questions::Questions},
    text::{layout::{Room, lay_out}, markdown},
};
use futures::StreamExt;
use gpui::{AppContext, Context, Task, Window, WindowTextSystem};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Instant};

/// An answer that is arriving.
pub(super) struct Running {
    stop: Stop,
    provider: settings::Choice,
    run: Run,
    title: Option<String>,
    text: String,
    /// Whether the model got the pictures of the question.
    has_images: bool,
    /// Whether it is the second try, after the model did not take the pictures.
    lost_images: bool,
    _parts: Task<()>,
    /// Runs what the model does with its tools.
    _calls: Option<Task<()>>,
}

impl Running {
    pub fn stop(&self) {
        self.stop.stop();
    }

    #[cfg(test)]
    pub fn is_stopped(&self) -> bool {
        self.stop.is_stopped()
    }
}

impl Canvas {
    /// Keeps the space between cards when one of them has grown. Where the person has put cards, they are only moved out of the way.
    pub(super) fn keep_gaps(&mut self, cx: &mut Context<Self>) {
        let resized = if let Drag::Corner { card, .. } = &self.drag { Some(*card) } else { None };
        let (mut has_grown, mut are_new) = (false, 0);
        for (index, card) in self.cards.iter_mut().enumerate() {
            let height = card.open_height();
            let Some(settled) = card.settled else {
                are_new += 1;
                continue;
            };
            let is_as_opened = || {
                let node = self.book.as_ref().and_then(|book| book.node(&card.id));
                let is_same = |before: &Arc<Node>| node.is_some_and(|node| node.markdown == before.markdown && node.font_scale == before.font_scale);
                card.writing.is_none() && matches!(card.tail, Tail::None) && card.opened_with.as_ref().is_some_and(is_same)
            };
            if height < settled || resized == Some(index) || height > settled + 0.5 && is_as_opened() {
                card.settled = Some(height);
            } else if height > settled + 0.5 {
                has_grown = true;
            }
        }
        if has_grown || are_new > 0 && are_new < self.cards.len() {
            self.make_room(cx);
        }
        if has_grown || are_new > 0 {
            self.cards.iter_mut().for_each(|card| card.settled = Some(card.open_height()));
        }
    }

    fn make_room(&mut self, cx: &mut Context<Self>) {
        let shown: Vec<usize> = (0..self.cards.len()).filter(|card| !self.cards[*card].is_docked).collect();
        let place_of: HashMap<usize, usize> = shown.iter().enumerate().map(|(place, card)| (*card, place)).collect();
        let held: &[(usize, f32, f32)] = if let Drag::Cards { origins, .. } = &self.drag { origins } else { &[] };
        let block = |card: &usize| Block {
            frame: self.cards[*card].open_frame(),
            was: self.cards[*card].settled,
            parent: self.parents[*card].and_then(|parent| place_of.get(&parent)).copied(),
            is_held: held.iter().any(|(held, ..)| held == card),
        };
        let down = make_room(&shown.iter().map(block).collect::<Vec<_>>());
        let Some(book) = &mut self.book else { return };
        let mut has_moved = false;
        for (index, down) in shown.into_iter().zip(down).filter(|(_, down)| *down > 0.) {
            let card = &mut self.cards[index];
            card.y += down;
            book.update(&card.id, Update { position: Some((card.x.into(), card.y.into())), ..Default::default() });
            fold::translate(book, &card.id, (0., down.into()));
            has_moved = true;
        }
        if has_moved {
            self.save_soon(false, cx);
        }
    }

    pub(super) fn system(&self, cx: &Context<Self>) -> WindowTextSystem {
        WindowTextSystem::new(cx.text_system().clone())
    }

    pub(super) fn index_of(&self, id: &str) -> Option<usize> {
        self.cards.iter().position(|card| card.id == id)
    }

    /// A card with everything below it, as far as it takes up space.
    fn branch_bounds(&self, card: usize) -> Rect {
        // A folded card opens again, and needs its room then.
        let frame = self.cards[card].open_frame();
        if self.cards[card].is_collapsed {
            return frame;
        }
        self.children[card].iter().filter(|child| !self.cards[**child].is_docked).fold(frame, |all, child| all.union(&self.branch_bounds(*child)))
    }

    pub(super) fn place_child(&self, parent: usize, is_followup: bool) -> (f64, f64) {
        let children = self.children[parent].iter().filter(|child| !self.cards[**child].is_docked);
        let (same, others): (Vec<usize>, Vec<usize>) = children.partition(|child| self.cards[**child].is_followup == is_followup);
        let bounds = |cards: Vec<usize>| cards.into_iter().map(|card| self.branch_bounds(card)).collect::<Vec<_>>();
        let everything = self.cards.iter().enumerate().filter(|(card, shown)| *card != parent && !shown.is_docked).map(|(_, shown)| shown.open_frame());
        let others: Vec<Rect> = bounds(others).into_iter().chain(everything).collect();
        let (x, y) = place_child(self.cards[parent].frame(), is_followup, &bounds(same), &others, CHILD_SIZE);
        (x.into(), y.into())
    }

    /// Where a passage is, as files store it.
    pub(super) fn anchor_for(&self, card: usize, passage: &Passage) -> (Value, String) {
        let range = match passage {
            Passage::Text(range) => range,
            Passage::Block { block, text, .. } => return (json!({ "block": { "block_id": block, "selected_text": text } }), text.clone()),
            Passage::Page(passage) => return (json!({ "offset_start": 0, "offset_end": 0, "pdf": passage.anchor }), passage.text.clone()),
        };
        let document = &self.cards[card].document;
        (json!({ "offset_start": document.place_in_file(range.start), "offset_end": document.place_in_file(range.end) }), document.words(range).trim().to_string())
    }

    /// Asks about a passage of a card, or about all of it.
    pub(super) fn ask(&mut self, parent: usize, passage: Option<Passage>, question: &str, quick: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let selection = passage.as_ref().map(|p| self.anchor_for(parent, p));
        self.ask_with_anchor(parent, selection, question, quick, window, cx);
    }

    pub(super) fn ask_with_anchor(&mut self, parent: usize, selection: Option<(Value, String)>, question: &str, quick: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        if self.cards[parent].is_busy() {
            return;
        }
        let is_followup = selection.is_none();
        let (anchor, selected_text) = selection.unwrap_or_default();
        let ask = Ask {
            node_id: ids::uuid(),
            parent_id: Some(self.cards[parent].id.clone()),
            selected_text,
            question: question.to_string(),
            lens: quick.map(str::to_string),
            instruction: quick.and_then(|key| cx.global::<Questions>().find(!is_followup, key)).map(|preset| preset.instruction.clone()),
            anchor,
            is_followup,
            position: self.place_child(parent, is_followup),
            size: Some((CHILD_SIZE.0.into(), CHILD_SIZE.1.into())),
            ..Default::default()
        };
        let id = ask.node_id.clone();
        let Some(book) = &mut self.book else { return };
        book.ask(ask, &ids::now()).expect("the parent is in the document");
        if let Some(preset) = quick.and_then(|key| cx.global::<Questions>().find(!is_followup, key)) {
            book.update(&id, Update { title: Some(preset.label.clone()), ..Default::default() });
        }
        self.add_card(&id, cx);
        self.start_answer(&id, cx);
        self.open_beside(&id, window, cx);
    }

    pub(super) fn add_reaction(&mut self, parent: usize, anchor: Value, selected_text: String, key: &str, cx: &mut Context<Self>) {
        let Some(reaction) = cx.global::<Questions>().find(true, key).filter(|q| q.reaction()) else { return };
        let Some(book) = &mut self.book else { return };
        let id = ids::uuid();
        let new = New {
            id: id.clone(),
            parent_id: Some(self.cards[parent].id.clone()),
            markdown: reaction.label.clone(),
            instruction: Some(reaction.instruction.clone()),
            is_note: true,
            is_docked: true,
            selected_text,
            anchor,
            ..Default::default()
        };
        book.create(new, &ids::now()).expect("the parent is in the document and a reaction has a glyph");
        book.set_extension(&id, "note", json!({"docked":true,"reaction":true}));
        self.add_card(&id, cx);
    }

    /// Writes a note on a passage of a card or on all of it, or puts it beside the card.
    pub(super) fn add_note(&mut self, parent: usize, passage: Option<Passage>, text: &str, is_placed: bool, cx: &mut Context<Self>) {
        let (anchor, selected_text) = passage.as_ref().map(|p| self.anchor_for(parent, p)).unwrap_or_default();
        let new = New {
            id: ids::uuid(),
            parent_id: Some(self.cards[parent].id.clone()),
            markdown: text.to_string(),
            is_note: true,
            is_docked: !is_placed,
            selected_text,
            anchor,
            position: if is_placed { self.place_child(parent, passage.is_none()) } else { (0., 0.) },
            size: Some((CHILD_SIZE.0.into(), CHILD_SIZE.1.into())),
            ..Default::default()
        };
        let id = new.id.clone();
        let Some(book) = &mut self.book else { return };
        book.create(new, &ids::now()).expect("the parent is in the document and the note has text");
        self.add_card(&id, cx);
    }

    /// Shows a node that has just been added to the document. A new card rises into its place.
    pub(super) fn add_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.insert_card(id, cx) else { return };
        let card = &mut self.cards[index];
        // It got its place just now, so the other cards need not move.
        card.settled = Some(card.open_height());
        // A note on the empty canvas was written there and is in its place already.
        if !card.is_docked && card.parent.is_some() && !cx.reduce_motion() {
            card.entered_at = Some(Instant::now());
            self.cards_move_for(paint::ENTER);
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Makes the card of a node that has none, and returns its place among the cards.
    pub(super) fn insert_card(&mut self, id: &str, cx: &mut Context<Self>) -> Option<usize> {
        let system = self.system(cx);
        let book = self.book.as_ref()?;
        let node = book.node(id)?;
        let mut card = Card::new(book, node, &system);
        card.share_sizes(&self.content.pictures.sizes);
        let is_rough = card.document.is_rough;
        let parent = node.parent_id.as_deref().and_then(|parent| self.index_of(parent));
        card.find_anchor(node, parent.map(|parent| &*self.cards[parent].document));
        let index = self.cards.len();
        if !card.is_docked {
            self.order.push(index);
            self.pins.extend(card.pin.is_some().then_some(index));
        }
        self.cards.push(card);
        self.children.push(vec![]);
        self.parents.push(parent);
        if let Some(parent) = parent {
            self.children[parent].push(index);
        }
        if is_rough {
            self.lay_out_soon(id, cx);
        }
        Some(index)
    }

    /// Starts an answer, or starts it again from the beginning.
    pub(super) fn start_answer(&mut self, id: &str, cx: &mut Context<Self>) {
        let has_images = !self.again.takes_text_only(id);
        self.start_answer_with(id, has_images, false, cx);
    }

    fn start_answer_with(&mut self, id: &str, has_images: bool, lost_images: bool, cx: &mut Context<Self>) {
        self.stop_answer(id);
        // Every way to a model or an agent leads through here, so no question goes out with words that may be gone from the text above it.
        if let Some(book) = self.book.as_mut().filter(|book| book.lacks_passage(id)) {
            book.wait_for_passage(id);
            self.sync_cards(&[id.to_string()], cx);
            return self.go_on(cx);
        }
        if self.ask_agent(id, cx) {
            return;
        }
        let (Some(index), Some(book)) = (self.index_of(id), &mut self.book) else { return };
        // The model works from this state of the book.
        let revision = book.revision();
        book.remember(&revision);
        let Some(node) = book.node(id).filter(|node| node.is_pending) else { return };
        let pasted = assets::attachments(&node.origin["attachment_assets"]);
        let lost_images = lost_images && !pasted.is_empty();
        // Pasted pictures go instead of the picture of the place on a page that the question is about.
        let region = if has_images && pasted.is_empty() { Region::of(book, node) } else { None };
        let images = if has_images { pasted } else { vec![] };
        let has_images = !images.is_empty() || region.is_some();
        let book_id = book.id.clone();
        let store = self.store.clone();
        let place = [book_id.clone(), revision, id.to_string()];
        type Messages = Box<dyn FnOnce() -> Value + Send>;
        let (messages, temperature, fallback): (Messages, _, _) = match node.origin["web_root_question"].as_str().filter(|_| node.id == book.root_id) {
            Some(question) => {
                let messages = prompts::explain(question);
                (Box::new(|| messages), 0.35, None)
            }
            None => {
                let mut question = prompts::Question::new(book, node);
                question.place = Some(place);
                let fallback = question.fallback_title.clone();
                let messages = move || {
                    question.images = pictures::for_model(&store, &book_id, &images, region);
                    question.messages()
                };
                (Box::new(messages), 0.4, Some(fallback))
            }
        };
        let title = node.title.clone();
        book.progress(id, "", None);
        let system = self.system(cx);
        let now = Instant::now();
        self.cards[index].change(|card| {
            card.set_text(Arc::default(), Arc::default());
            card.tail = Tail::Writing(now);
            card.set_title(&title, &system);
        });
        let (sender, mut parts) = futures::channel::mpsc::unbounded();
        let store = self.store.clone();
        let provider = settings::chosen(&store);
        // The first document of a book has nothing around it to work with.
        let tools = fallback.as_ref().and_then(|_| self.tools_for_answer(provider.by(), provider.reads_web(), cx));
        let (tools, calls) = tools.unzip();
        // Tests of the canvas never ask anyone. They hand in the parts of the answer themselves.
        let stop = if cfg!(test) { Stop::default() } else { ai::ask(move || settings::provider(&store, provider), messages, temperature, fallback, tools, move |part| drop(sender.unbounded_send(part))) };
        let own_id = id.to_string();
        let receiving = cx.spawn(async move |canvas, cx| {
            while let Some(part) = parts.next().await {
                if canvas.update(cx, |canvas, cx| canvas.receive(&own_id, part, cx)).is_err() {
                    return;
                }
            }
        });
        self.running.insert(id.to_string(), Running { stop, provider, run: Run { id: ids::uuid(), step: 0 }, title: None, text: String::new(), has_images, lost_images, _parts: receiving, _calls: calls });
        cx.notify();
    }

    /// Stops an answer without showing why.
    fn stop_answer(&mut self, id: &str) {
        if let Some(running) = self.running.remove(id) {
            running.stop.stop();
        }
    }

    pub(super) fn stop_all_answers(&mut self) {
        self.stop_text_versions();
        self.running.drain().for_each(|(_, running)| running.stop.stop());
    }

    pub(super) fn receive(&mut self, id: &str, part: Part, cx: &mut Context<Self>) {
        if let Some(removal) = &mut self.removal
            && !self.running.contains_key(id)
        {
            return removal.keep(id, part);
        }
        let (Some(running), Some(book)) = (self.running.get_mut(id), &mut self.book) else { return };
        match part {
            Part::Title(title) => {
                let system = WindowTextSystem::new(cx.text_system().clone());
                if let Some(card) = self.cards.iter_mut().find(|card| card.id == id) {
                    card.change(|card| card.set_title(&title, &system));
                }
                running.title = Some(title);
                cx.notify();
            }
            Part::Text(text) => {
                running.text += &text;
                running.run.step += 1;
                book.progress(id, &running.text, Some(running.run.clone()));
                self.lay_out_soon(id, cx);
                // A pause for each part would put off saving until the end of a long answer.
                if self.saving.is_none() {
                    self.save_soon(false, cx);
                }
            }
            Part::End(Err(failure)) => {
                let has_images = self.running.remove(id).is_some_and(|running| running.has_images);
                if has_images && !matches!(failure.kind, Kind::Stopped | Kind::NoImages) {
                    return self.start_answer_with(id, false, true, cx);
                }
                match self.conversions.remove(id) {
                    Some(note) if failure.kind != Kind::Stopped => self.restore_note(id, note, cx),
                    _ => self.fail(id, &failure, cx),
                }
                if failure.kind == Kind::NoImages && self.can_try(id) {
                    let id = id.to_string();
                    return self.show_toast_with(failure.message, "Ask without images", move |canvas, _, cx| canvas.try_text_only(&id, cx), cx);
                }
                self.help_after(id, failure, cx);
            }
            Part::End(Ok(model)) => {
                let running = self.running.remove(id).expect("it is running");
                self.conversions.remove(id);
                let lost_images = running.lost_images;
                let is_root = id == book.root_id;
                if (is_root || book.asking(id).is_some()) && running.text.trim().is_empty() {
                    return self.fail(id, &Failure::new(Kind::Provider, "The provider sent a blank answer."), cx);
                }
                let title = if is_root { first_heading(&running.text).or(running.title) } else { running.title };
                book.answer(id, title.as_deref(), Some(&running.text), None);
                book.wrote(id, running.provider.by());
                let provider = running.provider.key();
                book.set_extension(id, "answer", json!({ "provider": provider, "model": model }));
                let title = book.node(id).map(|node| node.title.clone()).unwrap_or_default();
                if is_root {
                    book.title = title.clone();
                }
                let system = self.system(cx);
                if let Some(index) = self.index_of(id) {
                    self.cards[index].change(|card| {
                        (card.is_pending, card.asking) = (false, None);
                        card.title_mark = Some((provider, model.clone()));
                        card.set_title(&title, &system);
                    });
                }
                self.lay_out_soon(id, cx);
                self.save_soon(false, cx);
                self.text_changed(id, cx);
                if lost_images {
                    self.show_toast("The model answered using only the text, because the pasted images were too large for it.", cx);
                }
            }
        }
    }

    /// Says below the text why there is no answer. A question that was asked again has the answer from before.
    fn fail(&mut self, id: &str, failure: &Failure, cx: &mut Context<Self>) {
        if self.has_answer_before(id) {
            self.bring_back(id, cx);
        }
        let system = self.system(cx);
        if let Some(index) = self.index_of(id) {
            self.cards[index].change(|card| {
                card.tail = match failure.kind {
                    Kind::Stopped => card::unanswered(&failure.message, card.w, &system),
                    kind => card::failed(&failure.message, kind != Kind::Refused, card.w, &system),
                }
            });
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Lays out the text of a card on another thread, so that a long answer never holds up a frame.
    pub(super) fn lay_out_soon(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(index), Some(node)) = (self.index_of(id), self.book.as_ref().and_then(|book| book.nodes.get(id)).cloned()) else { return };
        // When a layout is done, it looks for text that has arrived since.
        if self.layouts.contains_key(id) || self.cards[index].is_pdf {
            return;
        }
        // Where the text is shown: in the card, in a pane of the reader and in a pinned window.
        let room = |card: &Card| (text_width(card.w), em_for(EM, card.text_scale), card.resized.clone());
        let rooms = move |card: &Card| (room(card), card.pin.as_ref().map(|pin| room(&pin.card)));
        let before = rooms(&self.cards[index]);
        let (own, window) = before.clone();
        let pane = self.reader.index_of(id).map(|pane| (self.reader.panes[pane].width, self.reader.panes[pane].em, self.reader.panes[pane].resized.clone()));
        let (sizes, text_system) = (self.content.pictures.sizes.clone(), cx.text_system().clone());
        let id = id.to_string();
        let own_id = id.clone();
        let work = cx.background_spawn(async move {
            let document = Arc::new(markdown::parse_node(&node));
            let system = WindowTextSystem::new(text_system);
            let lay_out = |(width, em, resized): (f32, f32, HashMap<usize, f32>)| Arc::new(lay_out(document.clone(), Room { width, em, sizes: Some(&sizes), resized: Some(&resized) }, &system));
            let question = |(width, em, _): &(f32, f32, HashMap<usize, f32>)| card::question_layout(&node, *width, *em, &system);
            let (own_question, window_question) = (question(&own), window.as_ref().and_then(question));
            let layout = lay_out(own);
            let pane = pane.map(|room| (room.0, room.1, lay_out(room)));
            let window = window.map(lay_out);
            (node, document, (own_question, layout), pane, (window_question, window))
        });
        let task = cx.spawn(async move |canvas, cx| {
            let (node, document, (question, layout), pane, (window_question, window)) = work.await;
            let _ = canvas.update(cx, |canvas, cx| {
                canvas.layouts.remove(&own_id);
                let Some(index) = canvas.index_of(&own_id) else { return };
                canvas.cards[index].set_question(question);
                canvas.cards[index].set_text(document.clone(), layout);
                if let (Some(pin), Some(layout)) = (&mut canvas.cards[index].pin, window) {
                    pin.card.set_question(window_question);
                    pin.card.set_text(document, layout);
                }
                if let (Some((width, em, layout)), Some(index)) = (pane, canvas.reader.index_of(&own_id)) {
                    canvas.reader.panes[index].set_layout(layout, width, em);
                }
                canvas.find_anchors_in(index);
                if canvas.note.as_ref().is_some_and(|open| open.is_about(&own_id)) {
                    canvas.fit_open_note(cx);
                }
                let is_current = canvas.book.as_ref().and_then(|book| book.node(&own_id)).is_none_or(|now| now.markdown == node.markdown && now.loads == node.loads && now.extension("learn") == node.extension("learn"));
                // Sizes of figures may have arrived in the meantime too.
                let is_waiting = canvas.waits_for_sizes(&canvas.cards[index].live().layout) || canvas.reader.panes.iter().any(|pane| pane.id == own_id && canvas.waits_for_sizes(&pane.layout));
                // The person may have chosen another size too.
                if !is_current || is_waiting || rooms(&canvas.cards[index]) != before {
                    canvas.lay_out_soon(&own_id, cx);
                } else if !canvas.cards[index].is_busy() {
                    canvas.cards[index].change(|card| {
                        // A reason why there is no new answer stays.
                        if card.tail.caret().is_some() {
                            card.tail = Tail::None;
                        }
                    });
                } else {
                    canvas.show_agent_work(cx);
                }
                cx.notify();
            });
        });
        self.layouts.insert(id, task);
    }

    /// Finds the passages that branches of a card are about in its new text.
    pub(super) fn find_anchors_in(&mut self, card: usize) {
        // While an answer is written again, nobody knows yet where the passages will be.
        let document = (!self.cards[card].is_pending).then(|| self.cards[card].document.clone());
        for child in self.children[card].clone() {
            if let Some(node) = self.book.as_ref().and_then(|book| book.node(&self.cards[child].id)) {
                self.cards[child].find_anchor(node, document.as_deref());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Part, tests::open};

    #[gpui::test]
    fn stop_stays_in_the_toolbar_as_the_answer_grows(cx: &mut gpui::TestAppContext) {
        use crate::ai::Part as Answer;
        let (canvas, cx) = open(cx);
        let (id, x, y) = canvas.update_in(cx, |canvas, window, cx| {
            canvas.ask(0, None, "Why?", None, window, cx);
            let card = canvas.cards.last().unwrap();
            let (_, _, right) = card.buttons().find(|(part, ..)| *part == Part::Stop).unwrap();
            let (x, y) = (card.x + card.w - right + 12., card.y + card::HEAD / 2.);
            assert_eq!(card.part_at(x, y, true), Some(Part::Stop));
            assert!(card.tail_button().is_none());
            let id = card.id.clone();
            canvas.receive(&id, Answer::Text("One more sentence. ".repeat(12)), cx);
            canvas.reach(canvas.index_of(&id).unwrap(), window, cx);
            (id, x, y)
        });
        cx.run_until_parked();
        canvas.update_in(cx, |canvas, window, cx| {
            let card = canvas.cards.last().unwrap();
            assert!(!card.is_empty());
            assert_eq!(card.part_at(x, y, true), Some(Part::Stop));
            assert!(card.tail_button().is_none());
            let index = canvas.index_of(&id).unwrap();
            canvas.press_button(index, Part::Stop, true, window, cx);
            assert!(canvas.running[&id].stop.is_stopped());
            canvas.receive(&id, Answer::End(Err(Failure::new(Kind::Stopped, "Stopped."))), cx);
            let card = canvas.cards.last().unwrap();
            assert_eq!(card.part_at(x, y, true), Some(Part::Head));
            let retry = card.tail_button().unwrap();
            assert_eq!(card.part_at(retry.x + 1., retry.y + 1., true), Some(Part::Retry));
        });
        cx.run_until_parked();
        canvas.update_in(cx, |canvas, window, cx| {
            let index = canvas.index_of(&id).unwrap();
            canvas.press_button(index, Part::Retry, true, window, cx);
            assert!(!canvas.running[&id].stop.is_stopped());
            canvas.open_in_reader(&id, window, cx);
            canvas.reader.flight = None;
        });
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| {
            assert!(canvas.tail_button(canvas.reader.panes.len() - 1).is_none());
        });
    }
}
