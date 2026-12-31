//! Agents such as Claude Code that open canvases here and answer the questions on them. What they do arrives through the
//! socket in `mcp`. While an agent has a canvas, questions go to it and not to the provider in the settings.

use super::{
    CanvasView,
    card::{Card, Tail, unanswered},
    taskbar::{button, gap, pill},
    versions::{Found, Search},
};
use crate::{
    canvas::card::read_cards,
    controls,
    book::{Canvas, ids},
    mcp::{Away, Change, Event, Host, Work, serve},
    store::Store,
    theme::Theme,
    window::{self, Source},
};
use futures::StreamExt;
use serde_json::Value;
use gpui::{AnyElement, App, AppContext, Context, FontWeight, Global, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Task, Window, WindowTextSystem, div, px};
use std::time::{Duration, Instant};

/// Everything about agents. It belongs to the app and not to a window, so that their work goes on without one.
pub struct Agents(Host, Option<Task<()>>, Store);

impl Global for Agents {}

impl Agents {
    /// Whether an agent works on a canvas.
    pub fn has(&self, canvas: &str) -> bool {
        self.0.session(canvas).is_some()
    }
}

pub(crate) fn store_for_opening(store: &Store, cx: &App) -> Store {
    store.keeping(cx.try_global::<Agents>().map(|agents| agents.0.parked_ids()).unwrap_or_default())
}

/// How often the app looks for agents that have been quiet for too long.
const LOOK: Duration = Duration::from_secs(5);

/// Windows ask about their agents from the start, so this comes before the first window.
pub fn prepare(store: &Store, cx: &mut App) {
    cx.set_global(Agents(Host::new(store.clone()), None, store.clone()));
}

/// Starts to listen for agents.
pub fn listen(store: &Store, cx: &mut App) {
    let (store, own_store) = (store.clone(), store.clone());
    let serving = cx.background_spawn(async move { serve(&own_store) });
    cx.spawn(async move |cx| {
        let mut events = match serving.await {
            Ok(events) => events,
            Err(error) => return eprintln!("Agents can't connect. {error:#}"),
        };
        while let Some(event) = events.next().await {
            // An agent may open a canvas after the person has closed the window. Every other call gets its answer without one.
            let wanted = cx.update(|cx| cx.global::<Agents>().0.wants_to_show(&event).filter(|_| window::front(cx).is_none()));
            if let Some(canvas) = wanted {
                // The window shows it from its first frame on.
                let _ = store.set_preference(crate::store::LAST, Some(&canvas));
                cx.update(|cx| window::open(Source::Last, cx)).await;
            }
            cx.update(|cx| {
                receive(event, cx);
                watch(cx);
            });
        }
    })
    .detach();
}

/// Takes one call of an agent and shows what it leads to.
pub(super) fn receive(event: Event, cx: &mut App) {
    with_canvases(cx, |host, canvases| host.receive(event, canvases));
    follow(cx);
}

/// Runs a call of the model that answers in the app, and shows what it leads to.
pub(super) fn for_model(name: &str, args: &Value, cx: &mut App) -> Value {
    let mut result = Value::Null;
    with_canvases(cx, |host, canvases| result = host.for_model(name, args, canvases));
    follow(cx);
    result
}

/// Lets the agents work on the documents of all windows.
fn with_canvases(cx: &mut App, work: impl FnOnce(&mut Host, &mut [Canvas])) {
    let lent = window::all(cx).into_iter().filter_map(|window| Some((window, window.update(cx, |canvas_view, _, _| canvas_view.lend_canvas()).ok()??)));
    let (windows, mut canvases): (Vec<_>, Vec<_>) = lent.collect::<Vec<_>>().into_iter().unzip();
    work(&mut cx.global_mut::<Agents>().0, &mut canvases);
    for (window, canvas) in windows.into_iter().zip(canvases) {
        let _ = window.update(cx, |canvas_view, _, _| canvas_view.take_canvas_back(canvas));
    }
}

/// Does what the last calls of the agents lead to, in the window of each document.
fn follow(cx: &mut App) {
    for change in cx.global_mut::<Agents>().0.take_changes() {
        match change {
            Change::Load(opening) => {
                let (store, id) = (cx.global::<Agents>().2.clone(), opening.canvas_id.clone());
                let saver = window::saver(cx);
                let loading = cx.background_spawn(async move {
                    // A window may just have let go of it, and that must not happen after the reading.
                    if let Some(saver) = saver {
                        saver.flush();
                    }
                    let turn = store.turn_soon();
                    (store.load(&id).transpose(), turn)
                });
                cx.spawn(async move |cx| {
                    // The turn ends when the app has the canvas. Until then another agent would write to the file.
                    let (loaded, _turn) = loading.await;
                    cx.update(|cx| {
                        with_canvases(cx, |host, canvases| host.open(opening, loaded, canvases));
                        follow(cx);
                    });
                })
                .detach();
            }
            Change::Show(id) => {
                // A canvas that no file has must not leave the screen without a word, so the agent gets another window.
                let free = || window::front(cx).filter(|window| window.read(cx).is_ok_and(|canvas_view| canvas_view.free_for_agent(cx)));
                match window::showing(&id, cx).or_else(free) {
                    Some(window) => drop(window.update(cx, |canvas_view, window, cx| canvas_view.show_for_agent(id, window, cx))),
                    None => window::open(Source::Canvas(id), cx).detach(),
                }
            }
            Change::Status(ref id) | Change::Save(ref id) | Change::Text { canvas: ref id, .. } | Change::Card { canvas: ref id, .. } | Change::Cards { canvas: ref id, .. } | Change::Proposal(ref id) | Change::Answered { canvas: ref id, .. } => {
                // A document that is in no window is saved by any of them.
                match window::showing(id, cx).or_else(|| window::front(cx)) {
                    Some(window) => drop(window.update(cx, |canvas_view, _, cx| canvas_view.show_change(change, cx))),
                    None => without_window(change, cx),
                }
            }
        }
    }
}

/// Goes on below an answer that an agent has completed in a canvas that is not on the screen.
fn answered_behind(canvas: String, cx: &mut App) {
    let Some(searches) = cx.global::<Agents>().0.parked(&canvas).map(Search::all) else { return };
    let work = cx.background_spawn(async move { searches.into_iter().map(Search::run).collect::<Vec<Found>>() });
    cx.spawn(async move |cx| {
        let found = work.await;
        cx.update(|cx| go_on_behind(&canvas, &found, cx));
    })
    .detach();
}

/// Takes over where the passages of a text are now, and sends the agent the questions that are ready.
pub(super) fn go_on_behind(canvas: &str, found: &[Found], cx: &mut App) {
    // The canvas may be on the screen by now.
    if window::showing(canvas, cx).is_some_and(|canvas_view| canvas_view.update(cx, |canvas_view, _, cx| canvas_view.take_found(canvas, found, cx)).unwrap_or(false)) {
        return;
    }
    cx.global_mut::<Agents>().0.go_on(canvas, |canvas| {
        found.iter().for_each(|found| found.apply(canvas));
        canvas.begin_ready(&ids::now())
    });
    follow(cx);
}

/// Saves what an agent changed while there is no window, and goes on below its answers.
fn without_window(change: Change, cx: &mut App) {
    match change {
        Change::Save(id) => {
            if let Some(canvas) = cx.global::<Agents>().0.parked(&id).cloned() {
                window::save(canvas, cx);
            }
        }
        Change::Answered { canvas, .. } => answered_behind(canvas, cx),
        _ => {}
    }
}

/// Looks now and then whether an agent has been quiet for too long, as long as there is one.
fn watch(cx: &mut App) {
    if cx.global::<Agents>().1.is_some() || cx.global::<Agents>().0.is_empty() {
        return;
    }
    let looking = cx.spawn(async move |cx| {
        cx.background_executor().timer(LOOK).await;
        cx.update(|cx| {
            with_canvases(cx, |host, canvases| host.check_quiet(Instant::now(), canvases));
            follow(cx);
            cx.global_mut::<Agents>().1 = None;
            watch(cx);
        });
    });
    cx.global_mut::<Agents>().1 = Some(looking);
}

/// Tells every agent that the app quits. The documents are not on the screen any more.
pub fn leave(cx: &mut App) {
    cx.global_mut::<Agents>().0.close_all(&mut []);
    follow(cx);
}

fn words(work: Work, away: Option<Away>, is_empty: bool) -> &'static str {
    match work {
        _ if away.is_some() => "Saved, waiting for the agent",
        Work::Queued => "Waiting for the previous answer",
        Work::Drawing => "Drawing…",
        Work::Delegated => "Another agent is helping…",
        Work::Thinking if is_empty => "Thinking",
        Work::Thinking => "Writing",
    }
}

/// What the banner says: its title and the rest.
fn banner_words(away: Option<Away>, ended: Option<&str>, has_questions: bool) -> Option<(&'static str, String)> {
    let questions = if has_questions { " Your unanswered questions are saved too." } else { "" };
    Some(match (away, ended) {
        (Some(Away::Quiet), _) => ("The agent isn't responding", "You can keep asking. Your questions are saved until the agent returns.".into()),
        (Some(Away::Cancelled), _) => {
            ("The agent stopped listening", "You can keep asking. Your questions are saved until the agent returns.".into())
        }
        (None, Some("done")) => ("Session ended", format!("The canvas is saved. Reopen it from your terminal to continue.{questions}")),
        (None, Some(_)) => ("The agent left", format!("The canvas is saved. Reopen it from your terminal to continue.{questions}")),
        (None, None) => return None,
    })
}

impl CanvasView {
    /// Shows and saves what agents changed after something that the person did here.
    fn agent_changes(&mut self, cx: &mut Context<Self>) {
        for change in cx.global_mut::<Agents>().0.take_changes() {
            self.show_change(change, cx);
        }
    }

    /// Shows and saves what an agent changed in this canvas.
    fn show_change(&mut self, change: Change, cx: &mut Context<Self>) {
        let is_shown = |id: &str| self.canvas.as_ref().is_some_and(|canvas| canvas.id == id);
        match change {
            Change::Status(id) if is_shown(&id) => self.show_agent_work(cx),
            Change::Text { canvas, document } if is_shown(&canvas) => {
                self.lay_out_soon(&document, cx);
                self.show_agent_work(cx);
            }
            Change::Card { canvas, document } if is_shown(&canvas) => self.sync_card(&document, cx),
            Change::Cards { canvas, documents, operation } if is_shown(&canvas) => self.show_changed(&documents, &operation, cx),
            Change::Proposal(id) if is_shown(&id) => self.open_review(cx),
            Change::Answered { canvas, document } if is_shown(&canvas) => self.text_changed(&document, cx),
            Change::Answered { canvas, .. } => answered_behind(canvas, cx),
            Change::Save(id) if is_shown(&id) => {
                self.save_soon(false, cx);
                self.save();
            }
            Change::Save(id) => {
                if let Some(canvas) = cx.global::<Agents>().0.parked(&id) {
                    self.saver.save(canvas.clone(), false);
                }
            }
            _ => {}
        }
    }

    /// Shows the cards that an agent changed, says so, and lets the person take it back.
    pub(super) fn show_changed(&mut self, documents: &[String], operation: &str, cx: &mut Context<Self>) {
        self.glide = None;
        self.sync_cards(documents, cx);
        // A text may have changed under a passage, and a new note may be about one.
        self.go_on(cx);
        let Some(entry) = self.canvas.as_ref().and_then(|canvas| canvas.log.find(operation)) else { return };
        let words = format!("{} {}.", entry.by, entry.words);
        // The message of a removal must stay, because the branch is gone for good when it goes away.
        if self.removal.is_some() {
            return self.show_toast(words, cx);
        }
        let operation = operation.to_string();
        self.show_toast_with(words, "Undo", move |canvas_view, _, cx| canvas_view.undo_agent(&operation, cx), cx);
    }

    /// Takes back what an agent did with one call.
    fn undo_agent(&mut self, operation: &str, cx: &mut Context<Self>) {
        self.note_live();
        let Some(canvas) = &mut self.canvas else { return };
        match canvas.undo_for_person(operation) {
            Ok(changed) => {
                self.tell_agent_changed(&changed, cx);
                self.sync_cards(&changed, cx);
                self.go_on(cx);
                self.save_soon(false, cx);
            }
            Err(refusal) => self.show_toast(refusal.message, cx),
        }
    }

    /// Shows a card as it is in the canvas now.
    pub(super) fn sync_card(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else { return self.add_card(id, cx) };
        let system = WindowTextSystem::new(cx.text_system().clone());
        let Some(document) = self.canvas.as_ref().and_then(|canvas| canvas.document(id)) else { return };
        if document.history.count() != self.cards[index].versions {
            return self.sync_cards(&[id.to_string()], cx);
        }
        let is_transcribing = document.extension("pdf")["converting"] == true;
        if self.cards[index].is_transcribing && !is_transcribing {
            self.show_pages_again(id);
        }
        let Some((canvas, document)) = self.canvas.as_ref().and_then(|canvas| Some((canvas, canvas.document(id)?))) else { return };
        let asking = canvas.asking(id);
        self.cards[index].change(|card| {
            card.is_pending = document.is_pending;
            if card.asking != asking {
                card.show_asking(asking, &system);
            }
            card.set_title(&document.title, &system);
        });
        self.lay_out_soon(id, cx);
    }

    fn free_for_agent(&self, cx: &App) -> bool {
        !self.needs_answer_to_leave(cx)
    }

    /// Brings the canvas of an agent on the screen.
    fn show_for_agent(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        // Tests and benchmarks must not take the keyboard away from the person at this Mac.
        #[cfg(not(feature = "bench"))]
        {
            cx.activate(true);
            window.activate_window();
        }
        if self.canvas.as_ref().is_some_and(|canvas| canvas.id == id) {
            // The provider may be at work here. The agent has its questions now.
            self.stop_all_answers();
            self.stop_transcriptions();
            // Nor does the provider wait for the web any more.
            let waiting: Vec<String> = self.cards.iter().filter(|card| card.parsed.wish.is_some()).map(|card| card.id.clone()).collect();
            waiting.iter().for_each(|id| self.lay_out_soon(id, cx));
            self.show_agent_work(cx);
            // Questions that wait for a passage are not among those that the agent has.
            return self.go_on(cx);
        }
        let Some(canvas) = cx.global::<Agents>().0.parked(&id).cloned() else { return };
        let (store, loads, text_system) = (self.store.clone(), self.loads.clone(), cx.text_system().clone());
        let reading = cx.background_spawn(async move {
            let _ = crate::canvas::library::note_opening(&store, &canvas.id);
            let cards = read_cards(&canvas, &loads, &text_system);
            (canvas, cards)
        });
        cx.spawn_in(window, async move |canvas_view, cx| {
            let (canvas, cards) = reading.await;
            let _ = canvas_view.update_in(cx, |canvas_view, window, cx| {
                if canvas_view.has_canvas(&canvas.id) || window::activate_canvas(&canvas.id, cx) {
                    return;
                }
                if canvas_view.free_for_agent(cx) {
                    canvas_view.show(canvas, cards, window, cx);
                } else {
                    window::open(Source::Ready(Box::new((canvas, cards))), cx).detach();
                }
            });
        })
        .detach();
    }

    /// The document to show instead of one that was just read. When an agent has it, the app has a newer one than the file.
    /// The second part has the cards that differ.
    pub(super) fn latest(&mut self, read: Canvas, cx: &mut Context<Self>) -> (Canvas, Vec<String>) {
        self.put_away(cx);
        let Some(latest) = cx.global_mut::<Agents>().0.unpark(&read.id) else { return (read, vec![]) };
        let changed = latest.documents.iter().filter(|(id, document)| read.documents.get(*id) != Some(document)).map(|(id, _)| id.clone()).collect();
        (latest, changed)
    }

    /// Shows the cards that changed while the canvas was read, and what the agent does.
    pub(super) fn show_latest(&mut self, changed: Vec<String>, cx: &mut Context<Self>) {
        changed.iter().for_each(|id| self.sync_card(id, cx));
        self.show_agent_work(cx);
    }

    /// Writes below each question what its agent does with it.
    pub(super) fn show_agent_work(&mut self, cx: &mut Context<Self>) {
        let Some(canvas) = &self.canvas else { return };
        let host = &cx.global::<Agents>().0;
        let away = host.away(&canvas.id);
        let system = self.system(cx);
        self.pdfs.agent = host.session(&canvas.id).map(|_| away.is_some());
        for card in &mut self.cards {
            if !card.is_transcribing && canvas.document(&card.id).is_some_and(|document| document.extension("pdf")["converting"] == true) {
                card.change(Card::show_transcribing);
            }
        }
        let pdfs = &self.pdfs;
        for card in self.cards.iter_mut().filter(|card| card.is_pending || card.is_transcribing && !pdfs.has_model_at(&card.id)) {
            match host.work(&canvas.id, &card.id) {
                Some(work) => {
                    let since = match card.tail {
                        Tail::Agent { since, .. } => since,
                        _ => Instant::now(),
                    };
                    let words = words(work, away, card.is_empty());
                    card.change(|card| card.tail = Tail::Agent { words, since, is_away: away.is_some() });
                }
                None if card.is_transcribing => {
                    let words = "Saved, waiting for the agent";
                    card.change(|card| card.tail = Tail::Agent { words, since: Instant::now(), is_away: true });
                }
                // The agent has left. Now the provider can answer, too.
                None if matches!(card.tail, Tail::Agent { .. }) => card.change(|card| card.tail = unanswered("Saved until the agent opens this canvas again.", card.w, &system)),
                None => {}
            }
        }
        cx.notify();
    }

    /// Whether questions have to wait, because the agent does not listen now.
    pub(super) fn is_agent_away(&self, cx: &Context<Self>) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| cx.global::<Agents>().0.away(&canvas.id).is_some())
    }

    /// The last rewrite sent to the agent that still has no answer.
    pub(super) fn last_agent_rewrite(&self, cx: &App) -> Option<usize> {
        let session = cx.global::<Agents>().0.session(&self.canvas.as_ref()?.id)?;
        session.questions().find(|id| self.has_answer_before(id)).and_then(|id| self.index_of(id))
    }

    /// Sends the question of a card to the agent of this canvas. Returns whether there is one.
    pub(super) fn ask_agent(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(canvas) = &self.canvas else { return false };
        if !cx.global_mut::<Agents>().0.ask(id, canvas) {
            return false;
        }
        self.show_agent_work(cx);
        // A question must not get lost, whatever happens to the app or the agent.
        self.save_soon(false, cx);
        self.save();
        self.agent_changes(cx);
        true
    }

    /// Asks the agent of this canvas for the text of a PDF. Returns whether there is one.
    pub(super) fn ask_agent_for_text(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(canvas) = &mut self.canvas else { return false };
        if !cx.global_mut::<Agents>().0.ask_for_text(id, canvas) {
            return false;
        }
        self.show_agent_work(cx);
        self.save_soon(false, cx);
        self.save();
        self.agent_changes(cx);
        true
    }

    /// Shows the pages again instead of the text that an agent writes or was asked for.
    pub(super) fn give_up_agent_text(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(canvas) = &mut self.canvas else { return };
        cx.global_mut::<Agents>().0.give_up_text(id, canvas);
        self.agent_changes(cx);
    }

    /// Tells the agent that these cards are gone.
    pub(super) fn tell_agent_removed(&mut self, documents: &[String], cx: &mut Context<Self>) {
        if let Some(canvas) = &self.canvas {
            cx.global_mut::<Agents>().0.removed(&canvas.id, documents);
        }
    }

    /// Tells the agent that these cards have another text than the one it knows.
    pub(super) fn tell_agent_changed(&mut self, documents: &[String], cx: &mut Context<Self>) {
        if let Some(canvas) = &self.canvas {
            cx.global_mut::<Agents>().0.changed(&canvas.id, documents);
        }
    }

    /// Whether an agent answers the questions of this canvas.
    pub(super) fn has_agent(&self, cx: &Context<Self>) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| cx.global::<Agents>().0.session(&canvas.id).is_some())
    }

    /// Whether the agent of this canvas has a question or will get it.
    pub(super) fn is_with_agent(&self, id: &str, cx: &Context<Self>) -> bool {
        self.canvas.as_ref().is_some_and(|canvas| cx.global::<Agents>().0.work(&canvas.id, id).is_some())
    }

    /// Ends the work of an agent on a canvas that the person deletes.
    pub(super) fn end_for_deleted(&mut self, id: &str, cx: &mut Context<Self>) {
        cx.global_mut::<Agents>().0.deleted(id, self.canvas.as_mut_slice());
        self.agent_changes(cx);
    }

    /// Takes the canvas off the screen. An agent may go on with it.
    pub(super) fn put_away(&mut self, cx: &mut Context<Self>) {
        if let Some(canvas) = self.canvas.take() {
            cx.global_mut::<Agents>().0.park(canvas);
        }
    }

    fn end_session(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.canvas.as_ref().map(|canvas| canvas.id.clone()) else { return };
        cx.global_mut::<Agents>().0.close(&id, "done", self.canvas.as_mut_slice());
        self.agent_changes(cx);
    }

    /// How full the memory of the agent is, for the bar at the top.
    pub(super) fn agent_usage(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let theme = cx.global::<Theme>();
        let (usage, is_old) = cx.global::<Agents>().0.usage(&self.canvas.as_ref()?.id)?;
        let agent = if usage["agent"] == "claude" { "Claude Code" } else { "Codex CLI" };
        let count = |name: &str| in_thousands(usage[name].as_u64().unwrap_or_default());
        let detail = format!("{agent} · {} · {} / {} tokens{}", usage["model"].as_str().unwrap_or("unknown model"), count("used_tokens"), count("window_tokens"), if is_old { " · last measured" } else { "" });
        let percent = usage["percent"].as_f64()?.round().clamp(0., 100.);
        let share = div().id("context-usage").min_w(px(28.)).flex().justify_center().text_color(if is_old { theme.faint } else { theme.dim }).child(format!("{percent}%")).tooltip(controls::tip(detail));
        Some(div().flex().items_center().gap(px(6.)).child(share).child(gap(theme)).into_any_element())
    }

    /// The button that ends the session with the agent.
    pub(super) fn done_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = *cx.global::<Theme>();
        cx.global::<Agents>().0.session(&self.canvas.as_ref()?.id)?;
        let done = button("done", "End the session (the canvas stays saved)", &theme).px(px(4.)).child("Done").on_click(cx.listener(|canvas_view, _, _, cx| canvas_view.end_session(cx)));
        Some(pill(&theme).child(done).into_any_element())
    }

    /// Tells the person when the agent does not listen or has left.
    pub(super) fn agent_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = *cx.global::<Theme>();
        let canvas = self.canvas.as_ref()?;
        let host = &cx.global::<Agents>().0;
        let away = host.away(&canvas.id);
        let (title, text) = banner_words(away, host.ended(&canvas.id), self.cards.iter().any(|card| card.is_pending))?;
        if self.closed_banner == Some(title) {
            return None;
        }
        let close = button("close-banner", "Dismiss", &theme).child(controls::icon("close", 16., theme.dim)).on_click(cx.listener(move |canvas_view, _, _, cx| {
            canvas_view.closed_banner = Some(title);
            cx.notify();
        }));
        let words = div().flex_1().min_w_0().child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(title)).child(text);
        let banner = controls::popover(&theme).id("agent-banner").occlude().flex().items_start().gap(px(10.)).w(px(560.)).max_w_full().py(px(10.)).pl(px(14.)).pr(px(12.)).text_size(px(12.)).line_height(px(18.)).child(words).child(close);
        Some(div().absolute().top(px(64.)).left_0().right_0().px(px(14.)).flex().justify_center().font_family(".SystemUIFont").text_color(theme.text).child(banner).into_any_element())
    }
}

/// 12345 as 12,345.
fn in_thousands(number: u64) -> String {
    let digits = number.to_string();
    let groups: Vec<&str> = digits.as_bytes().rchunks(3).rev().map(|group| std::str::from_utf8(group).expect("digits are ASCII")).collect();
    groups.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_have_commas() {
        assert_eq!([0, 999, 1000, 1234567].map(in_thousands), ["0", "999", "1,000", "1,234,567"]);
    }

    #[test]
    fn a_banner_says_why_nobody_answers() {
        assert!(banner_words(None, None, true).is_none());
        assert_eq!(banner_words(Some(Away::Quiet), None, false).unwrap().0, "The agent isn't responding");
        let (title, text) = banner_words(None, Some("agent_exited"), true).unwrap();
        assert!(title == "The agent left" && text.ends_with("questions are saved too."));
    }
}

#[gpui::test]
fn an_agent_leaves_pending_edits_and_open_fields_alone(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = super::tests::open(cx);
    super::tests::give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_soon(false, cx);
        assert!(!canvas_view.free_for_agent(cx));
        canvas_view.save();
        assert!(canvas_view.free_for_agent(cx));
        canvas_view.start_note_in_the_middle(window, cx);
        assert!(!canvas_view.free_for_agent(cx));
    });
}
