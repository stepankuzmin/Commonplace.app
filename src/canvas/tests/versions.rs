//! Questions that are asked again, answers that are changed by hand, and the versions that both leave behind.

use super::*;
use crate::{
    ai::{Failure, Kind, Part as Answer},
    book::{Ask, versions::{Field, State}},
    canvas::versions::Scope,
};
use gpui::{MouseButton, Pixels, Point};

/// An imported document with the question `a`. Below it `b` is about "rabbits" and has `c`, `d` is about all of `a`, and `n` is a note on "dig".
pub(super) fn tree() -> Canvas {
    let mut canvas = Canvas::new("Root", "Imported words.", None);
    let root = canvas.root_id.clone();
    let mut ask = |id: &str, parent: &str, words: Option<(&str, usize)>, x: f64| {
        let anchor = words.map_or(Value::Null, |(words, start)| json!({ "offset_start": start, "offset_end": start + words.len() }));
        let ask = Ask {
            document_id: id.into(),
            parent_id: Some(parent.into()),
            question: format!("What is {id}?"),
            is_followup: words.is_none(),
            selected_text: words.map(|(words, _)| words.to_string()).unwrap_or_default(),
            anchor,
            position: (x, 0.),
            size: Some((420., 460.)),
            ..Default::default()
        };
        canvas.ask(ask, "2026-01-01T00:00:00Z").unwrap();
        canvas.answer(id, Some(id), Some(if id == "a" { "All rabbits can dig." } else { "Old words." }), None);
    };
    ask("a", &root, None, 500.);
    ask("b", "a", Some(("rabbits", 4)), 1000.);
    ask("c", "b", None, 1500.);
    ask("d", "a", None, 2000.);
    canvas.create(New { id: "n".into(), parent_id: Some("a".into()), markdown: "A note.".into(), is_note: true, is_docked: true, selected_text: "dig".into(), anchor: json!({ "offset_start": 16, "offset_end": 19 }), ..Default::default() }, "1").unwrap();
    canvas.set_view_state(&json!({ "view": { "x": -400, "y": 100, "scale": 1 }, "mode": "canvas", "node_id": "a" }));
    canvas
}

pub(super) fn open_canvas(canvas: Canvas, cx: &mut TestAppContext) -> (Entity<CanvasView>, &mut VisualTestContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas_view, cx)
}

fn rewrite(canvas_view: &Entity<CanvasView>, id: &str, scope: Scope, cx: &mut VisualTestContext) {
    canvas_view.update(cx, |canvas_view, cx| canvas_view.rewrite(id, scope, cx));
    cx.run_until_parked();
}

fn answer(canvas_view: &Entity<CanvasView>, id: &str, text: &str, cx: &mut VisualTestContext) {
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.receive(id, Answer::Text(text.into()), cx);
        canvas_view.receive(id, Answer::End(Ok("new-model".into())), cx);
    });
    cx.run_until_parked();
}

fn fail(canvas_view: &Entity<CanvasView>, id: &str, kind: Kind, cx: &mut VisualTestContext) {
    canvas_view.update(cx, |canvas_view, cx| canvas_view.receive(id, Answer::End(Err(Failure::new(kind, "No."))), cx));
    cx.run_until_parked();
}

fn running(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Vec<String> {
    let mut running: Vec<String> = canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.keys().cloned().collect());
    running.sort();
    running
}

fn text(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> String {
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of(id).unwrap()];
        assert_eq!(card.versions, canvas_view.canvas.as_ref().unwrap().document(id).unwrap().history.count());
        card.parsed.text.clone()
    })
}

fn state(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Option<State> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let asking = canvas_view.canvas.as_ref().unwrap().asking(id);
        assert_eq!(canvas_view.cards[canvas_view.index_of(id).unwrap()].asking, asking);
        asking.map(|asking| asking.state)
    })
}

/// The ids of all cards, after a look at whether the cards and the canvas belong together.
fn cards(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Vec<String> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        for (index, card) in canvas_view.cards.iter().enumerate() {
            let document = canvas.document(&card.id).unwrap();
            assert_eq!(canvas_view.parents[index].map(|parent| canvas_view.cards[parent].id.clone()), document.parent_id);
            assert_eq!(canvas_view.order.iter().filter(|other| **other == index).count(), usize::from(!document.is_docked()));
        }
        assert_eq!(canvas_view.cards.len(), canvas.documents.len());
        let mut ids: Vec<String> = canvas_view.cards.iter().skip(1).map(|card| card.id.clone()).collect();
        ids.sort();
        ids
    })
}

/// The words that a card is about, as its parent shows them.
fn passage(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Option<String> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = canvas_view.index_of(id).unwrap();
        let range = canvas_view.cards[card].anchor.clone()?.range;
        Some(canvas_view.cards[canvas_view.parents[card].unwrap()].parsed.text[range].to_string())
    })
}

fn click(at: Point<Pixels>, count: usize, cx: &mut VisualTestContext) {
    for click_count in 1..=count {
        cx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
        cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
    }
}

/// The middle of the first line of a card's answer.
fn on_answer(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let (x, y) = canvas_view.cards[canvas_view.index_of(id).unwrap()].text_origin();
        canvas_view.place(x + 20., y + 10.)
    })
}

fn on_question(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let (x, y) = canvas_view.cards[canvas_view.index_of(id).unwrap()].question_origin();
        canvas_view.place(x + 20., y + 6.)
    })
}

#[gpui::test]
fn one_question_asked_again_takes_its_branch_along_and_a_version_brings_it_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::One, cx);
    assert_eq!((running(&canvas_view, cx), cards(&canvas_view, cx)), (vec!["a".to_string()], vec!["a".to_string()]));
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
        assert!(matches!(card.tail, card::Tail::Writing(_)) && card.edges() == 1 && card.title_mark.is_none());
    });
    answer(&canvas_view, "a", "New rabbits.", cx);
    assert_eq!((text(&canvas_view, "a", cx), state(&canvas_view, "a", cx)), ("New rabbits.".into(), None));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "a", cx), cards(&canvas_view, cx)), ("All rabbits can dig.".into(), ["a", "b", "c", "d", "n"].map(str::to_string).to_vec()));
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), passage(&canvas_view, "n", cx).as_deref()), (Some("rabbits"), Some("dig")));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 1, cx));
    assert_eq!((text(&canvas_view, "a", cx), cards(&canvas_view, cx)), ("New rabbits.".into(), vec!["a".to_string()]));
    let saved = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    assert_eq!(saved.versions("a").iter().map(|document| document.extension("answer")["model"].clone()).collect::<Vec<_>>(), [Value::Null, json!("new-model")]);
}

#[gpui::test]
fn a_branch_is_answered_from_the_top_and_its_parts_side_by_side(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    assert_eq!(running(&canvas_view, cx), ["a"]);
    assert_eq!((state(&canvas_view, "b", cx), text(&canvas_view, "b", cx)), (Some(State::Queued), "Old words.".into()));
    assert_eq!(passage(&canvas_view, "b", cx), None, "nobody knows where it will be");
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of("b").unwrap()];
        assert!(card.is_busy() && canvas_view.can_stop("b") && matches!(card.tail, card::Tail::Agent { is_away: true, .. }));
    });
    answer(&canvas_view, "a", "Today rabbits sleep and dig.", cx);
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "c", cx)), (vec!["b".to_string(), "d".into()], Some(State::Queued)));
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), passage(&canvas_view, "n", cx).as_deref()), (Some("rabbits"), Some("dig")), "both have moved");
    answer(&canvas_view, "b", "New b.", cx);
    assert_eq!(running(&canvas_view, cx), ["c", "d"], "c does not wait for d");
    answer(&canvas_view, "d", "New d.", cx);
    answer(&canvas_view, "c", "New c.", cx);
    assert_eq!(["b", "c", "d", "n"].map(|id| text(&canvas_view, id, cx)), ["New b.", "New c.", "New d.", "A note."]);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    assert_eq!(["a", "b", "c", "d"].map(|id| text(&canvas_view, id, cx)), ["All rabbits can dig.", "Old words.", "Old words.", "Old words."]);
}

#[gpui::test]
fn siblings_and_the_whole_tree_start_together(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.ask(Ask { document_id: "free".into(), question: "And?".into(), position: (0., 900.), ..Default::default() }, "1").unwrap();
    canvas.answer("free", None, Some("Old."), None);
    let (canvas_view, cx) = open_canvas(canvas, cx);
    rewrite(&canvas_view, "b", Scope::Siblings, cx);
    assert_eq!((running(&canvas_view, cx), cards(&canvas_view, cx)), (vec!["b".to_string(), "d".into()], ["a", "b", "d", "free", "n"].map(str::to_string).to_vec()));
    rewrite(&canvas_view, "a", Scope::Tree, cx);
    assert_eq!(running(&canvas_view, cx).len(), 2, "answers are still being written");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.says("An answer here is still being written."))));
    for id in ["b", "d"] {
        answer(&canvas_view, id, "New.", cx);
    }
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().root_id.clone());
    rewrite(&canvas_view, &root, Scope::Tree, cx);
    assert_eq!(running(&canvas_view, cx), ["a", "free"], "the imported document stays");
}

#[gpui::test]
fn a_question_whose_passage_is_gone_waits_until_the_person_selects_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    answer(&canvas_view, "a", "Many rabbits meet other rabbits.", cx);
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "b", cx), state(&canvas_view, "c", cx)), (vec!["d".to_string()], Some(State::Lost), Some(State::Queued)));
    assert_eq!((text(&canvas_view, "b", cx), text(&canvas_view, "n", cx), passage(&canvas_view, "n", cx)), ("Old words.".into(), "A note.".into(), None));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let (a, b) = (canvas_view.index_of("a").unwrap(), canvas_view.index_of("b").unwrap());
        assert_eq!(canvas_view.cards[b].tail.action(), "Select again");
        let button = canvas_view.cards[b].tail_button().unwrap();
        assert_eq!(canvas_view.cards[b].part_at(button.x + 1., button.y + 1., true), Some(Part::Retry));
        canvas_view.press_button(b, Part::Retry, true, window, cx);
        assert_eq!(canvas_view.selected_card.as_deref(), Some("a"));
        // Escape leaves it, and the question still waits.
        canvas_view.step_back(window, cx);
        canvas_view.selection = Some(Selection { card: a, anchor: 5..5, range: 5..12, clicks: 1 });
        canvas_view.open_popup(window, cx);
        assert!(canvas_view.popup.take().is_some());
        canvas_view.press_button(b, Part::Retry, true, window, cx);
        canvas_view.selection = Some(Selection { card: a, anchor: 24..24, range: 24..31, clicks: 1 });
        canvas_view.open_popup(window, cx);
        assert!(canvas_view.popup.is_none());
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), passage(&canvas_view, "b", cx).as_deref()), (vec!["b".to_string(), "d".into()], Some("rabbits")));
    let origin = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document("b").unwrap().origin.clone());
    assert_eq!((&origin["selected_text"], &origin["anchor"]["offset_start"]), (&json!("rabbits"), &json!(24)));
    answer(&canvas_view, "b", "New b.", cx);
    assert_eq!(running(&canvas_view, cx), ["c", "d"]);
}

/// `tree` with a second question `other` beside `a`, and `below` under it.
fn two_branches() -> Canvas {
    let mut canvas = tree();
    let root = canvas.root_id.clone();
    for (id, parent) in [("other", root.as_str()), ("below", "other")] {
        canvas.ask(Ask { document_id: id.into(), parent_id: Some(parent.into()), question: format!("What is {id}?"), is_followup: true, position: (0., 900.), ..Default::default() }, "1").unwrap();
        canvas.answer(id, None, Some("Old words."), None);
    }
    canvas
}

#[gpui::test]
fn a_passage_that_is_still_looked_for_is_not_sent_when_another_branch_goes_on(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(two_branches(), cx);
    rewrite(&canvas_view, "a", Scope::Tree, cx);
    assert_eq!(running(&canvas_view, cx), ["a", "other"]);
    // Both answers come before the search for the passages of the first one has begun.
    canvas_view.update(cx, |canvas_view, cx| {
        for (id, text) in [("a", "Nothing is the same."), ("other", "New.")] {
            canvas_view.receive(id, Answer::Text(text.into()), cx);
            canvas_view.receive(id, Answer::End(Ok("new-model".into())), cx);
        }
        let mut running: Vec<&str> = canvas_view.running.keys().map(String::as_str).collect();
        running.sort();
        assert_eq!(running, ["below", "d"], "b waits for its passage, and nothing else waits for b");
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "b", cx), state(&canvas_view, "c", cx)), (vec!["below".to_string(), "d".into()], Some(State::Lost), Some(State::Queued)));
    assert_eq!(text(&canvas_view, "b", cx), "Old words.");
}

#[gpui::test]
fn a_canvas_that_was_left_during_the_search_finds_its_passages_when_it_opens(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.receive("a", Answer::Text("Today rabbits sleep.".into()), cx);
        canvas_view.receive("a", Answer::End(Ok("new-model".into())), cx);
        canvas_view.close(window, cx);
    });
    let canvas = library::open_saved(&store, &id).unwrap();
    assert_eq!((canvas.asking("b"), &canvas.document("b").unwrap().origin["anchor"]), (None, &Value::Null), "the old place is not taken for the new one");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), passage(&canvas_view, "n", cx), running(&canvas_view, cx).len()), (Some("rabbits"), None, 0));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_question_without_an_answer_is_not_sent_with_a_passage_that_is_gone(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.ask(Ask { document_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), selected_text: "rabbits".into(), anchor: json!({ "offset_start": 4, "offset_end": 11 }), ..Default::default() }, "1").unwrap();
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let retry = |cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_button(canvas_view.index_of("first").unwrap(), Part::Retry, true, window, cx));
        assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.len()), 0);
    };
    // Once before the search is done, and once after it.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Hares can dig.", cx));
    retry(cx);
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx).len(), state(&canvas_view, "first", cx)), (0, Some(State::Lost)));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop("first", cx));
    retry(cx);
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx).len(), state(&canvas_view, "first", cx)), (0, Some(State::Lost)));
    // The words are there again.
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.stop("first", cx);
        canvas_view.keep_answer("a", "Hares and rabbits can dig.", cx);
        canvas_view.start_answer("first", cx);
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), passage(&canvas_view, "first", cx).as_deref()), (vec!["first".to_string()], Some("rabbits")));
}

#[gpui::test]
fn an_old_version_marks_its_passage_where_it_is_in_the_text_of_today(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    answer(&canvas_view, "a", "Today rabbits sleep.", cx);
    for (id, text) in [("b", "New b."), ("c", "New c."), ("d", "New d.")] {
        answer(&canvas_view, id, text, cx);
    }
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("b", 0, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "b", cx).as_str(), passage(&canvas_view, "b", cx).as_deref()), ("Old words.", Some("rabbits")));

    // The person selects other words. When that fails, they do not have to do it again.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.write_question("b".into(), "Why?", window, cx));
    cx.simulate_keystrokes("escape");
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    answer(&canvas_view, "a", "They sleep. Hares run.", cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.press_button(canvas_view.index_of("b").unwrap(), Part::Retry, true, window, cx);
        canvas_view.selection = Some(Selection { card: canvas_view.index_of("a").unwrap(), anchor: 12..12, range: 12..17, clicks: 1 });
        canvas_view.open_popup(window, cx);
    });
    cx.run_until_parked();
    fail(&canvas_view, "b", Kind::Network, cx);
    assert_eq!((state(&canvas_view, "b", cx), passage(&canvas_view, "b", cx).as_deref()), (Some(State::Failed), Some("Hares")));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.try_once_more("b", cx));
    answer(&canvas_view, "b", "About hares.", cx);
    answer(&canvas_view, "c", "Newer c.", cx);
    // A version about words that are gone has no passage.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("b", 1, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "b", cx).as_str(), passage(&canvas_view, "b", cx)), ("New b.", None));
}

#[gpui::test]
fn a_reaction_that_has_lost_its_passage_still_has_a_dot(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let a = canvas_view.index_of("a").unwrap();
        canvas_view.add_reaction(a, json!({ "offset_start": 0, "offset_end": 3 }), "All".into(), "up", cx);
    });
    let has_dot = |cx: &VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let reaction = canvas_view.cards.len() - 1;
            assert!(canvas_view.is_reaction(reaction));
            canvas_view.dots_of(canvas_view.index_of("a").unwrap()).iter().any(|dot| dot.child == reaction)
        })
    };
    assert!(!has_dot(cx));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Some rabbits can dig.", cx));
    cx.run_until_parked();
    assert!(has_dot(cx));
}

#[gpui::test]
fn stop_and_failure_bring_the_old_answer_back_with_its_branch(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let before = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    for (scope, kind) in [(Scope::One, Kind::Stopped), (Scope::Branch, Kind::Network), (Scope::Branch, Kind::Refused)] {
        rewrite(&canvas_view, "a", scope, cx);
        canvas_view.update(cx, |canvas_view, cx| {
            canvas_view.receive("a", Answer::Text("Half".into()), cx);
            if kind == Kind::Stopped {
                canvas_view.stop("a", cx);
            }
        });
        cx.run_until_parked();
        fail(&canvas_view, "a", kind, cx);
        assert_eq!((text(&canvas_view, "a", cx), state(&canvas_view, "a", cx), state(&canvas_view, "b", cx)), ("All rabbits can dig.".into(), Some(State::Failed), None));
        assert_eq!((cards(&canvas_view, cx).len(), passage(&canvas_view, "b", cx).as_deref()), (5, Some("rabbits")));
        canvas_view.read_with(cx, |canvas_view, _| {
            let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
            assert!(!card.is_busy() && !matches!(card.tail, card::Tail::None) && card.edges() == 0);
            assert_eq!(canvas_view.canvas.as_ref().unwrap().document("a"), before.document("a"));
        });
    }
    // Trying again asks as much as the first time.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_button(canvas_view.index_of("a").unwrap(), Part::Retry, true, window, cx));
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "c", cx)), (vec!["a".to_string()], Some(State::Queued)));
    fail(&canvas_view, "a", Kind::Network, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.try_once_more("a", cx));
    answer(&canvas_view, "a", " \n", cx);
    assert_eq!((text(&canvas_view, "a", cx), state(&canvas_view, "a", cx)), ("All rabbits can dig.".into(), Some(State::Failed)), "an empty answer is none");
}

#[gpui::test]
fn a_question_that_waits_can_be_stopped_alone(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_button(canvas_view.index_of("b").unwrap(), Part::Stop, true, window, cx));
    assert_eq!(["a", "b", "c", "d"].map(|id| state(&canvas_view, id, cx)), [Some(State::Running), None, None, Some(State::Queued)]);
    answer(&canvas_view, "a", "Nothing is the same.", cx);
    assert_eq!((running(&canvas_view, cx), text(&canvas_view, "b", cx), state(&canvas_view, "b", cx)), (vec!["d".to_string()], "Old words.".into(), None));
    // Its passage is gone, so it cannot be asked again before the person selects another one.
    rewrite(&canvas_view, "b", Scope::One, cx);
    assert_eq!((state(&canvas_view, "b", cx), cards(&canvas_view, cx).len()), (Some(State::Lost), 5));
}

#[gpui::test]
fn a_question_goes_out_again_without_the_pictures_that_were_refused(cx: &mut TestAppContext) {
    let mut canvas = tree();
    let mut origin = canvas.document("d").unwrap().origin.clone();
    origin["attachment_assets"] = json!(["paste-1.png"]);
    canvas.set_origin("d", origin);
    let (canvas_view, cx) = open_canvas(canvas, cx);
    rewrite(&canvas_view, "d", Scope::One, cx);
    fail(&canvas_view, "d", Kind::NoImages, cx);
    assert_eq!((text(&canvas_view, "d", cx), state(&canvas_view, "d", cx)), ("Old words.".into(), Some(State::Failed)));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    cx.run_until_parked();
    answer(&canvas_view, "d", "Blind.", cx);
    assert_eq!(text(&canvas_view, "d", cx), "Blind.");
    let origin = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document("d").unwrap().origin.clone());
    assert_eq!(origin["attachment_assets"], json!(["paste-1.png"]));
}

#[gpui::test]
fn editing_an_answer_uses_the_cards_reading_size(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let index = canvas_view.index_of("a").unwrap();
        canvas_view.cards[index].text_scale = 1.1;
        canvas_view.write_answer("a".into(), &["All rabbits can dig."; 50].join("\n"), window, cx);
    });
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, cx| {
        let field = canvas_view.writing_in().unwrap();
        assert_eq!(field.read(cx).letters, card::em_for(card::EM, 1.1) / card::EM);
        let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
        let height = f32::from(field.read(cx).height) / field.read(cx).scale;
        assert!(height > 0. && height <= card.max_h - card::HEAD, "{height}");
    });
}

#[gpui::test]
fn another_font_lays_out_the_questions_and_the_answers_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let texts = |cx: &VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
            (card.question.clone().unwrap(), card.layout.clone())
        })
    };
    let before = texts(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_fonts(window, cx));
    cx.run_until_parked();
    let after = texts(cx);
    assert!(!std::sync::Arc::ptr_eq(&before.0, &after.0) && !std::sync::Arc::ptr_eq(&before.1, &after.1));
}

#[gpui::test]
fn the_answer_makes_room_for_the_question_that_is_changed_above_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let place = |cx: &VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
            (card.question_origin(), card.text_origin().1, card.height())
        })
    };
    let (question, answer, height) = place(cx);
    // A card that is collapsed opens.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let card = canvas_view.index_of("a").unwrap();
        canvas_view.collapse(card, crate::canvas::fold::Scope::Card, cx);
        canvas_view.edit_question(card, window, cx);
    });
    cx.run_until_parked();
    let field = canvas_view.read_with(cx, |canvas_view, _| canvas_view.writing_in().unwrap());
    let mut write = |lines: usize| {
        field.update_in(cx, |field, window, cx| field.set_draft(&vec!["line"; lines].join("\n"), window, cx));
        cx.run_until_parked();
        canvas_view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        place(cx)
    };
    let (one, four) = (write(1), write(4));
    assert_eq!((one.0, four.0), (question, question), "the question stays where it is");
    assert!((one.1 - answer).abs() < 1., "one line needs no more room: {} and {answer}", one.1);
    assert!(four.1 > one.1 + 50. && four.2 > one.2 + 50. && (one.2 - height - card::FOOT).abs() < 1., "the answer and the edge move down: {one:?}, {four:?}");
    assert_eq!(write(1), one);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(place(cx), (question, answer, height));
}

#[gpui::test]
fn a_question_that_was_scrolled_away_is_in_sight_when_it_is_changed(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.answer("a", Some("a"), Some(&"One paragraph.\n\n".repeat(60)), None);
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let scroll = canvas_view.update_in(cx, |canvas_view, window, cx| {
        let card = canvas_view.index_of("a").unwrap();
        assert!(canvas_view.cards[card].scroll_by(300.));
        canvas_view.edit_question(card, window, cx);
        canvas_view.cards[card].scroll
    });
    assert_eq!(scroll, 0.);
}

/// Opens a field, writes ` MORE` in it, and lets the canvas go away in one of two ways. Returns the saved canvas.
fn write_and_go(goes: impl FnOnce(&mut CanvasView, &mut Window, &mut Context<CanvasView>), opens: impl FnOnce(&mut CanvasView, &mut Window, &mut Context<CanvasView>), cx: &mut TestAppContext) -> Canvas {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    canvas_view.update_in(cx, opens);
    cx.run_until_parked();
    cx.simulate_input(" MORE");
    canvas_view.update_in(cx, goes);
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.flush());
    let canvas = library::open_saved(&store, &id).unwrap();
    std::fs::remove_dir_all(store.folder()).unwrap();
    canvas
}

#[gpui::test]
fn what_someone_still_writes_is_kept_when_the_canvas_goes_away(cx: &mut TestAppContext) {
    type Go = fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>);
    let ways: [Go; 2] = [|canvas_view, window, cx| canvas_view.close(window, cx), |canvas_view, window, cx| assert!(canvas_view.leave(window, cx))];
    for goes in ways {
        let canvas = write_and_go(goes, |canvas_view, window, cx| canvas_view.write_answer("c".into(), "Old words.", window, cx), cx);
        assert_eq!((canvas.document("c").unwrap().markdown.as_str(), canvas.versions("c").len()), ("Old words. MORE", 2));
        let canvas = write_and_go(goes, |canvas_view, window, cx| canvas_view.write_question("c".into(), "What is c?", window, cx), cx);
        assert_eq!(canvas.draft("c"), Some("What is c? MORE"));
        let canvas = write_and_go(goes, |canvas_view, window, cx| canvas_view.write_on_card(canvas_view.index_of("n").unwrap(), window, cx), cx);
        assert_eq!(canvas.document("n").unwrap().markdown, "A note. MORE");
        let canvas = write_and_go(goes, |canvas_view, window, cx| canvas_view.start_note(point(px(20.), px(700.)), window, cx), cx);
        assert!(canvas.documents.values().any(|document| document.is_note() && document.markdown == "MORE"));
        let canvas = write_and_go(goes, |canvas_view, window, cx| canvas_view.rename(canvas_view.index_of("c").unwrap(), window, cx), cx);
        assert!(canvas.document("c").unwrap().title.contains("MORE"), "{}", canvas.document("c").unwrap().title);
    }
}

#[gpui::test]
fn two_clicks_change_a_question_where_it_stands(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let question = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document("a").unwrap().origin["question"].clone());
    let draft = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().draft("a").map(str::to_string));
    let edit = |cx: &mut VisualTestContext| {
        click(on_question(&canvas_view, "a", cx), 2, cx);
        cx.run_until_parked();
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
        cx.simulate_keystrokes("cmd-down");
    };
    edit(cx);
    cx.simulate_input(" Never");
    cx.simulate_keystrokes("escape");
    assert_eq!((running(&canvas_view, cx).len(), draft(cx)), (0, None));
    // A click elsewhere keeps the words, and they are there the next time.
    edit(cx);
    cx.simulate_input(" Now");
    cx.simulate_click(point(px(20.), px(720.)), Modifiers::default());
    cx.run_until_parked();
    assert_eq!((question(cx), draft(cx).as_deref()), (json!("What is a?"), Some("What is a? Now")));
    edit(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("again");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), question(cx)), (vec!["a".to_string()], json!("What is a? Now\nagain")));
    fail(&canvas_view, "a", Kind::Network, cx);
    assert_eq!((question(cx), draft(cx).as_deref()), (json!("What is a?"), Some("What is a? Now\nagain")));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.try_once_more("a", cx));
    answer(&canvas_view, "a", "Yes.", cx);
    assert_eq!((question(cx), draft(cx)), (json!("What is a? Now\nagain"), None));
}

#[gpui::test]
fn two_clicks_change_an_answer_and_keep_what_is_below_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    click(on_answer(&canvas_view, "a", cx), 2, cx);
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-left");
    cx.simulate_input("Truly: ");
    cx.simulate_keystrokes("cmd-right enter");
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "a", cx).as_str(), cards(&canvas_view, cx).len(), running(&canvas_view, cx).len()), ("Truly: All rabbits can dig.", 5, 0));
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), passage(&canvas_view, "n", cx).as_deref()), (Some("rabbits"), Some("dig")));
    // What is below the new version now is not in the old one.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.write_note(canvas_view.index_of("n").unwrap(), "Changed.", cx);
        canvas_view.remove_branch(canvas_view.index_of("d").unwrap(), window, cx);
        canvas_view.show_version("a", 0, cx);
        assert!(canvas_view.removal.is_none(), "it is not in this version, so nothing can bring it back here");
    });
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "n", cx).as_str(), text(&canvas_view, "d", cx).as_str(), passage(&canvas_view, "b", cx).as_deref()), ("A note.", "Old words.", Some("rabbits")));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 1, cx));
    assert_eq!((text(&canvas_view, "n", cx).as_str(), cards(&canvas_view, cx)), ("Changed.", ["a", "b", "c", "n"].map(str::to_string).to_vec()));
    // Words that stay the same are no version.
    click(on_answer(&canvas_view, "a", cx), 2, cx);
    cx.simulate_keystrokes("cmd-down enter");
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of("a").unwrap()].versions), 2);
}

#[gpui::test]
fn answer_text_is_selected_with_a_drag_and_sources_keep_their_two_clicks(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let at = on_answer(&canvas_view, "d", cx);
    canvas_view.update(cx, |canvas_view, _| (canvas_view.camera.x, canvas_view.selected_card) = (-1900., Some("d".into())));
    let at = at - point(px(1500.), px(0.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at + point(px(40.), px(0.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at + point(px(40.), px(0.)), MouseButton::Left, Modifiers::none());
    canvas_view.update(cx, |canvas_view, _| {
        assert!(canvas_view.popup.take().is_some() && canvas_view.selection.take().is_some() && canvas_view.writing_in().is_none());
        canvas_view.camera.x = 20.;
    });
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[0].id.clone());
    click(on_answer(&canvas_view, &root, cx), 2, cx);
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.writing_in().is_none() && canvas_view.selection.as_ref().is_some_and(|selection| !selection.range.is_empty())));
}

#[gpui::test]
fn the_reader_leads_to_the_source_with_one_click_and_changes_the_question_with_two(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("b", window, cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let strip = |cx: &VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let pane = canvas_view.reader.index_of("b").unwrap();
            crate::canvas::reader::strip_place(&canvas_view.reader.panes[pane], &canvas_view.pane_view(pane)).unwrap().0.origin + point(px(30.), px(6.))
        })
    };
    let current = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone());
    canvas_view.update(cx, |canvas_view, _| canvas_view.reader.flight = None);
    click(strip(cx), 1, cx);
    assert_eq!(current(cx), "a");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("b", window, cx));
    click(strip(cx), 2, cx);
    cx.run_until_parked();
    assert!(current(cx) == "b" && canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("b")));
    cx.simulate_input(" Really?");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(running(&canvas_view, cx), ["b"]);
    canvas_view.read_with(cx, |canvas_view, _| {
        let pane = &canvas_view.reader.panes[canvas_view.reader.index_of("b").unwrap()];
        assert!(pane.strip.as_ref().unwrap().parsed.text.contains("What is b? Really?"));
    });
    answer(&canvas_view, "b", "In the reader.", cx);
    let on_text = canvas_view.read_with(cx, |canvas_view, _| canvas_view.pane_view(canvas_view.reader.index_of("b").unwrap()).origin + point(px(20.), px(10.)));
    click(on_text, 2, cx);
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-down");
    cx.simulate_input(" Changed.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(text(&canvas_view, "b", cx), "In the reader. Changed.");
    // Going back to the first version closes what is not in it any more.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.toggle_versions_at(canvas_view.index_of("b").unwrap(), Bounds::default(), window, cx);
        canvas_view.show_version("b", 0, cx);
        canvas_view.open_in_reader("c", window, cx);
        canvas_view.show_version("b", 2, cx);
    });
    cx.run_until_parked();
    assert_eq!((current(cx).as_str(), canvas_view.read_with(cx, |canvas_view, _| canvas_view.reader.index_of("c"))), ("b", None));
}

#[gpui::test]
fn the_edges_of_old_versions_open_a_list_that_brings_them_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let frame = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of("a").unwrap()].frame());
    for round in 1..4 {
        canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", &format!("All rabbits can dig. {round}"), cx));
        cx.run_until_parked();
    }
    let at = canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
        let stack = card.stack().unwrap();
        assert_eq!((card.versions, card.edges(), stack.bottom()), (4, 2, card.y), "at most two edges show");
        assert_eq!((card.x, card.y, card.w, card.max_h), (frame.x, frame.y, frame.w, 460.));
        assert_eq!((card.part_at(stack.x + 5., stack.y + 1., true), card.part_at(stack.x + 5., stack.y - 1., true)), (Some(Part::Versions), None));
        canvas_view.place(stack.x + 40., stack.y + 5.)
    });
    click(at, 1, cx);
    cx.run_until_parked();
    // The newest version is first in the list, and the keyboard starts there.
    cx.simulate_keystrokes("down down enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert_eq!(text(&canvas_view, "a", cx), "All rabbits can dig. 2");
    cx.simulate_keystrokes("escape");
    canvas_view.update(cx, |canvas_view, cx| {
        assert!(canvas_view.versions_panel(cx).is_none());
        canvas_view.show_version("a", 9, cx);
        assert!(canvas_view.toasts.iter().any(|toast| toast.says("There is no such version.")));
    });
}

#[gpui::test]
fn the_menu_offers_what_makes_sense_for_each_card(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.edit_answer("d", "Mine.", "2");
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let labels = |id: &str, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.question_labels(id));
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[0].id.clone());
    assert_eq!(labels("a", cx), ["Edit question", "Rewrite", "Rewrite branch"]);
    assert_eq!(labels("d", cx), ["Edit question", "Rewrite", "Rewrite siblings", "Rewrite tree", "Versions"]);
    assert_eq!((labels(&root, cx), labels("n", cx)), (vec!["Rewrite tree"], vec![]));
    // The question can be changed even when the card is collapsed.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let card = canvas_view.index_of("a").unwrap();
        canvas_view.collapse(card, fold::Scope::Card, cx);
        canvas_view.toggle_card_menu(card, window, cx);
        canvas_view.choose_in_menu("Edit question", window, cx);
        assert!(canvas_view.is_writing_on("a"));
    });
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_card_menu(canvas_view.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(!canvas_view.is_writing_on("a"), "the keyboard went to the menu");
        canvas_view.choose_in_menu("Rewrite branch", window, cx);
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "c", cx)), (vec!["a".to_string()], Some(State::Queued)));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(canvas_view.edit_question(canvas_view.index_of("a").unwrap(), window, cx) && !canvas_view.is_writing_on("a"), "its answer is being written");
        assert!(!canvas_view.edit_question(0, window, cx), "the starting document is no question");
        canvas_view.toggle_card_menu(canvas_view.index_of("d").unwrap(), window, cx);
        canvas_view.choose_in_menu("Versions", window, cx);
        assert!(canvas_view.versions_panel(cx).is_some());
    });
}

#[gpui::test]
fn a_starting_document_that_answers_a_question_can_be_asked_again(cx: &mut TestAppContext) {
    let mut canvas = Canvas::new("Old name", "Old text.", None);
    let root = canvas.root_id.clone();
    canvas.set_origin(&root, json!({ "web_root_question": "How?" }));
    let (canvas_view, cx) = open_canvas(canvas, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| assert!(canvas_view.edit_question(0, window, cx)));
    cx.simulate_input(" And why?");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    answer(&canvas_view, &root, "# New name\n\nBecause.", cx);
    let title = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().title.clone());
    assert_eq!((title(cx).as_str(), canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[0].origin.clone())), ("New name", json!({ "web_root_question": "How? And why?" })));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version(&root, 0, cx));
    assert_eq!((title(cx).as_str(), text(&canvas_view, &root, cx).as_str()), ("Old name", "Old text."));
}

#[gpui::test]
fn a_branch_that_is_removed_for_a_moment_goes_on_when_it_comes_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of("b").unwrap(), window, cx));
    answer(&canvas_view, "a", "Today rabbits sleep.", cx);
    assert_eq!(running(&canvas_view, cx), ["d"]);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.undo(window, cx));
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), passage(&canvas_view, "b", cx).as_deref()), (vec!["b".to_string(), "d".into()], Some("rabbits")));
}

#[gpui::test]
fn a_canvas_that_is_left_in_the_middle_has_its_old_answers_and_the_new_words(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.receive("a", Answer::Text("Half".into()), cx);
        assert!(canvas_view.edit_question(canvas_view.index_of("a").unwrap(), window, cx));
        canvas_view.write_question("c".into(), "What is c?", window, cx);
    });
    cx.simulate_input(" Or not?");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.close(window, cx));
    let canvas = library::open_saved(&store, &id).unwrap();
    assert_eq!((canvas.document("a").unwrap().markdown.as_str(), canvas.draft("c")), ("All rabbits can dig.", Some("What is c? Or not?")));
    assert_eq!((canvas.asking("a").map(|asking| asking.state), canvas.asking("b")), (Some(State::Failed), None));
    let cards = card::read_cards(&canvas, &Default::default(), &cx.update(|_, cx| cx.text_system().clone()));
    assert!(matches!(cards[1].tail, card::Tail::Unanswered(_)) && !cards[1].is_empty());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

/// An agent that has the open canvas, and what it hears.
pub(super) struct Agent {
    connection: crate::mcp::Connection,
    pub(super) heard: std::sync::mpsc::Receiver<Value>,
    canvas: String,
    calls: u64,
}

impl Agent {
    pub(super) fn open(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Agent {
        let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
        Agent::open_saved(&canvas, cx)
    }

    /// An agent that is connected and did not open the canvas.
    pub(super) fn beside(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Agent {
        let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
        let (connection, heard) = crate::mcp::connection(1);
        Agent { connection, heard, canvas, calls: 0 }
    }

    fn open_saved(canvas: &str, cx: &mut VisualTestContext) -> Agent {
        let (connection, heard) = crate::mcp::connection(1);
        let mut agent = Agent { connection, heard, canvas: canvas.to_string(), calls: 0 };
        agent.call("open", json!({ "canvas": canvas }), cx);
        assert_eq!(agent.heard.recv().unwrap()["canvas_id"], canvas);
        agent.call("next", json!({ "canvas": canvas }), cx);
        agent
    }

    pub(super) fn call(&mut self, name: &str, args: Value, cx: &mut VisualTestContext) {
        use crate::mcp::{Event, Message};
        self.calls += 1;
        let message = Message::Call { id: self.calls, name: name.into(), args };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: self.connection.clone(), message }, cx));
        cx.run_until_parked();
    }

    /// The next question that the agent gets.
    fn question(&self) -> Option<Value> {
        self.heard.try_iter().map(|said| said["value"].clone()).find(|value| value["status"] == "question")
    }

    fn answer(&mut self, asked: &Value, content: &str, cx: &mut VisualTestContext) {
        let sent = json!({ "canvas": self.canvas, "request": asked["request"], "sequence": 0, "text": content, "final": true, "title": "New" });
        self.call("answer", json!({ "sent": sent, "by": "Codex" }), cx);
        self.call("next", json!({ "canvas": self.canvas }), cx);
    }
}

#[gpui::test]
fn an_agent_gets_each_question_when_it_is_ready_with_the_new_text_above_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    assert!(running(&canvas_view, cx).is_empty(), "the provider does not answer in a canvas of an agent");
    let first = agent.question().unwrap();
    assert_eq!((&first["card"], agent.question()), (&json!("a"), None));
    agent.answer(&first, "Today rabbits sleep.", cx);
    // This one has no passage to look for, so it is ready first.
    let second = agent.question().unwrap();
    assert_eq!(second["card"], "d");
    // It answers one after another and takes the next one from the queue.
    agent.answer(&second, "New d.", cx);
    let third = agent.question().unwrap();
    assert_eq!((&third["card"], &third["on_words"]), (&json!("b"), &json!("rabbits")));
    agent.answer(&third, "New b.", cx);
    let fourth = agent.question().unwrap();
    assert_eq!(fourth["card"], "c");

    // Another canvas covers this one, and the agent goes on behind it.
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let other = Canvas::new("Other", "text", None);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&other, &Default::default(), cx.text_system());
        canvas_view.show(other, cards, window, cx);
    });
    agent.answer(&fourth, "New c.", cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let mut read = Canvas::new("Root", "", None);
        read.id = id;
        let cards = card::read_cards(&read, &Default::default(), cx.text_system());
        canvas_view.show(read, cards, window, cx);
    });
    cx.run_until_parked();
    let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    assert_eq!(["b", "c", "d"].map(|id| canvas.document(id).unwrap().markdown.as_str()), ["New b.", "New c.", "New d."]);
    std::fs::remove_dir_all(store_of(&canvas_view, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_goes_on_with_a_branch_in_a_canvas_that_is_not_on_the_screen(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    let first = agent.question().unwrap();
    let other = Canvas::new("Other", "text", None);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&other, &Default::default(), cx.text_system());
        canvas_view.show(other, cards, window, cx);
    });
    agent.answer(&first, "Today rabbits sleep.", cx);
    let second = agent.question().unwrap();
    assert_eq!((&second["card"], &second["way"]), (&json!("b"), &json!(["Root", "New"])));
    std::fs::remove_dir_all(store_of(&canvas_view, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_gets_no_question_whose_passage_is_still_looked_for(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message};
    let (canvas_view, cx) = open_canvas(two_branches(), cx);
    let agent = Agent::open(&canvas_view, cx);
    rewrite(&canvas_view, "a", Scope::Tree, cx);
    let first = agent.question().unwrap();
    // It gives one question to a helper, so it has both at once.
    let call = |id: u64, args: Value| Event { connection: agent.connection.clone(), message: Message::Call { id, name: "answer".into(), args } };
    let reply = |asked: &Value, more: Value| {
        let mut sent = json!({ "canvas": agent.canvas, "request": asked["request"] });
        sent.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "sent": sent, "by": "Codex" })
    };
    let send = |event: Event, cx: &mut VisualTestContext| TestAppContext::update(cx, |cx| agent::receive(event, cx));
    send(call(10, reply(&first, json!({ "delegate": true }))), cx);
    send(Event { connection: agent.connection.clone(), message: Message::Call { id: 11, name: "next".into(), args: json!({ "canvas": agent.canvas }) } }, cx);
    let second = agent.question().unwrap();
    assert_eq!((&first["card"], &second["card"]), (&json!("a"), &json!("other")));
    // Nothing else runs between the two answers.
    TestAppContext::update(cx, |cx| {
        agent::receive(call(12, reply(&first, json!({ "title": "New", "sequence": 0, "final": true, "text": "Nothing is the same." }))), cx);
        agent::receive(call(13, reply(&second, json!({ "title": "New", "sequence": 0, "final": true, "text": "New." }))), cx);
        canvas_view.update(cx, |canvas_view, cx| assert!(["d", "below"].iter().all(|id| canvas_view.is_with_agent(id, cx)) && !canvas_view.is_with_agent("b", cx)));
    });
    cx.run_until_parked();
    assert_eq!((state(&canvas_view, "b", cx), state(&canvas_view, "d", cx)), (Some(State::Lost), Some(State::Running)));
    assert!(!canvas_view.update(cx, |canvas_view, cx| canvas_view.is_with_agent("b", cx)));
    std::fs::remove_dir_all(store_of(&canvas_view, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_that_opens_a_canvas_gets_a_waiting_question_only_with_its_passage(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for (text, is_there) in [("Many rabbits dig.", true), ("Hares can dig.", false)] {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        let store = store_of(&canvas_view, cx);
        let mut canvas = tree();
        canvas.ask(Ask { document_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), selected_text: "rabbits".into(), anchor: json!({ "offset_start": 4, "offset_end": 11 }), ..Default::default() }, "1").unwrap();
        // The app ended right after this, before it looked for the passages.
        assert!(canvas.edit_answer("a", text, "2"));
        store.save(&canvas, &canvas.updated_at).unwrap();
        let agent = Agent::open_saved(&canvas.id, cx);
        cx.run_until_parked();
        let asked = agent.question();
        assert_eq!(asked.as_ref().map(|asked| asked["card"].clone()), is_there.then(|| json!("first")));
        assert_eq!((state(&canvas_view, "first", cx), passage(&canvas_view, "first", cx).as_deref()), if is_there { (None, Some("rabbits")) } else { (Some(State::Lost), None) });
        canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.flush());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}

#[gpui::test]
fn stop_takes_a_question_back_from_the_agent_and_a_change_by_hand_reaches_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    rewrite(&canvas_view, "a", Scope::One, cx);
    let asked = agent.question().unwrap();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.can_stop("a")));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop("a", cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "a", cx).as_str(), cards(&canvas_view, cx).len()), ("All rabbits can dig.", 5));
    agent.answer(&asked, "Too late.", cx);
    assert_eq!(text(&canvas_view, "a", cx), "All rabbits can dig.");

    let thread = |agent: &Agent| agent.question().unwrap()["trail"].to_string();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(canvas_view.index_of("a").unwrap(), None, "First?", None, window, cx));
    assert!(thread(&agent).contains("All rabbits can dig."));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("d", "Mine.", cx));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Written by hand.", cx));
    // The follow-up above still waits for its answer, so the text below it cannot change now.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    assert_eq!(text(&canvas_view, "a", cx), "Written by hand.");
    std::fs::remove_dir_all(store_of(&canvas_view, cx).folder()).ok();
}

#[gpui::test]
fn a_file_from_elsewhere_asks_nothing_when_it_opens(cx: &mut TestAppContext) {
    let mut queued = tree();
    queued.edit_answer("a", "Words with rabbits.", "2");
    queued.ask_again("d", false);
    let mut lost = tree();
    lost.ask_again("a", true);
    lost.begin_ready("2");
    lost.answer("a", None, Some("Many cats sleep."), None);
    lost.set_passage("b", None, None);
    lost.begin_ready("3");
    lost.answer("d", None, Some("New d."), None);
    lost.edit_answer("a", "Many rabbits sleep.", "4");
    assert!(lost.asking("b").unwrap().state == State::Lost && lost.unsettled().any(|(id, _)| id == "b"));
    let (canvas_view, cx) = open_canvas(tree(), cx);
    for canvas in [queued, lost] {
        let text = crate::book::portable::export(&canvas, &Default::default()).unwrap();
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let canvas = canvas_view.store.import(&text).unwrap();
            let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
            canvas_view.show(canvas, cards, window, cx);
        });
        cx.run_until_parked();
        assert!(running(&canvas_view, cx).is_empty());
        assert_eq!((passage(&canvas_view, "b", cx).as_deref(), state(&canvas_view, "b", cx)), (Some("rabbits"), None));
    }
}

/// Asks the branch `a` again. The new answer has no "rabbits", so `b` waits for its passage.
fn lose_passage(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    rewrite(canvas_view, "a", Scope::Branch, cx);
    answer(canvas_view, "a", "Many cats sleep.", cx);
    answer(canvas_view, "d", "New d.", cx);
    assert_eq!(state(canvas_view, "b", cx), Some(State::Lost));
}

#[gpui::test]
fn selected_words_are_for_a_new_question_when_the_old_one_does_not_wait_any_more(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    lose_passage(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.retry("b", window, cx));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let a = canvas_view.index_of("a").unwrap();
        canvas_view.show_popup(a, asking::Passage::Text(0..3), window, cx);
        assert!(canvas_view.popup.is_some());
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), passage(&canvas_view, "b", cx).as_deref()), (vec![], Some("rabbits")));
}

#[gpui::test]
fn importing_an_unfinished_answer_restores_the_branch_and_its_drafts(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let mut canvas = tree();
    canvas.set_draft("a", Some("Changed question"));
    canvas.set_draft("b", Some("Unsent follow-up"));
    canvas.ask_again("a", false);
    assert_eq!(canvas.begin_ready("2"), ["a"]);
    assert!(canvas.document("b").is_none());
    let file = crate::book::portable::export(&canvas, &Default::default()).unwrap();
    let imported = store.import(&file).unwrap();
    assert_eq!(imported.document("a").unwrap().markdown, "All rabbits can dig.");
    assert_eq!(imported.draft("a"), Some("Changed question"));
    assert_eq!(imported.draft("b"), Some("Unsent follow-up"));
    assert_eq!(imported.asking("a").unwrap().state, State::Failed);
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn an_imported_question_stays_unsent_when_its_passage_returns(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    lose_passage(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_draft("b", Some("Changed words"), cx));
    let file = canvas_view.read_with(cx, |canvas_view, _| crate::book::portable::export(canvas_view.canvas.as_ref().unwrap(), &Default::default()).unwrap());
    let canvas = store.import(&file).unwrap();
    assert_eq!(canvas.draft("b"), Some("Changed words"));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Many rabbits sleep.", cx));
    cx.run_until_parked();
    assert_eq!(running(&canvas_view, cx), Vec::<String>::new());
    for id in ["b", "c"] {
        assert_eq!(state(&canvas_view, id, cx), None);
        assert_eq!(text(&canvas_view, id, cx), "Old words.");
    }
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn a_question_goes_on_when_a_change_by_hand_brings_its_passage_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    lose_passage(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Many dogs sleep.", cx));
    cx.run_until_parked();
    assert_eq!((state(&canvas_view, "b", cx), running(&canvas_view, cx)), (Some(State::Lost), vec![]));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "Many rabbits sleep.", cx));
    cx.run_until_parked();
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), running(&canvas_view, cx)), (Some("rabbits"), vec!["b".to_string()]));
    answer(&canvas_view, "b", "New b.", cx);
    assert_eq!(running(&canvas_view, cx), ["c"]);
}

#[gpui::test]
fn the_changed_words_of_a_question_go_away_with_its_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let draft = |canvas_view: &Entity<CanvasView>, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().draft("d").map(str::to_string));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_draft("d", Some("Changed words"), cx));
    let remove = |canvas_view: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>| {
        let d = canvas_view.index_of("d").unwrap();
        canvas_view.remove_branch(d, window, cx);
    };
    canvas_view.update_in(cx, remove);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.undo_removal(window, cx));
    assert_eq!(draft(&canvas_view, cx).as_deref(), Some("Changed words"));
    canvas_view.update_in(cx, remove);
    let has_saved_draft = |canvas_view: &Entity<CanvasView>, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| {
        canvas_view.saver.flush();
        canvas_view.store.load(&canvas_view.canvas.as_ref().unwrap().id).unwrap().unwrap().draft("d").is_some()
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(has_saved_draft(&canvas_view, cx), "the card can still come back");
    // Nobody presses Undo.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!((draft(&canvas_view, cx), has_saved_draft(&canvas_view, cx)), (None, false));
}

#[gpui::test]
fn words_that_were_not_sent_are_there_when_the_canvas_opens_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let select = |canvas_view: &mut CanvasView, range, window: &mut Window, cx: &mut Context<CanvasView>| canvas_view.show_popup(canvas_view.index_of("a").unwrap(), asking::Passage::Text(range), window, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| select(canvas_view, 0..3, window, cx));
    cx.simulate_input("Passage");
    // Another field takes the place of this one.
    canvas_view.update_in(cx, |canvas_view, window, cx| select(canvas_view, 4..11, window, cx));
    cx.simulate_input(" two");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("a", window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.reader.composer.as_ref().unwrap().0.focus_handle(cx), cx));
    cx.simulate_input("Reader");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.close_reader(window, cx);
        canvas_view.start_branch(canvas_view.index_of("a").unwrap(), window, cx);
    });
    cx.simulate_input("Below");
    // The app stops here, without a chance to make a note of what is written in the branch.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.flush());

    let canvas = library::open_saved(&store, &id).unwrap();
    let is_empty = |canvas: &Canvas| [Field::Below("a"), Field::Passage("a"), Field::Reader].iter().all(|field| canvas.unsent(*field).is_empty());
    assert_eq!((canvas.unsent(Field::Below("a")), canvas.unsent(Field::Passage("a")), canvas.unsent(Field::Reader)), ("Below", "Passage two", "Reader"));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
        assert_eq!(canvas_view.reader.composer.as_ref().unwrap().0.read(cx).draft(cx), "Reader");
        assert!(canvas_view.has_draft("a") && canvas_view.writing.is_none(), "the words wait for the next branch");
        canvas_view.close_reader(window, cx);
        select(canvas_view, 0..3, window, cx);
    });
    // What is sent or left with Escape is not kept.
    cx.simulate_keystrokes("escape");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_branch(canvas_view.index_of("a").unwrap(), window, cx));
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(canvas_view.canvas.as_ref().unwrap().documents.values().any(|document| document.markdown == "Below!"));
        canvas_view.reader_event(&crate::composer::Event::Note { text: "Reader".into(), is_placed: false }, window, cx);
        assert!(is_empty(canvas_view.canvas.as_ref().unwrap()));
    });
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_picture_that_is_not_ready_is_kept_when_the_canvas_goes_away(cx: &mut TestAppContext) {
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let paste = |_: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>| {
        let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes.clone());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&picture));
        window.dispatch_action(Box::new(gpui_base::input::Paste), cx);
        // The paste comes before this, and the picture is ready only later.
        cx.defer_in(window, |canvas_view, window, cx| {
            assert!(canvas_view.writing_in().unwrap().read(cx).is_busy());
            canvas_view.close(window, cx);
        });
    };
    let canvas = write_and_go(paste, |canvas_view, window, cx| canvas_view.write_answer("c".into(), "Old words.", window, cx), cx);
    let markdown = &canvas.document("c").unwrap().markdown;
    assert!(markdown.starts_with("Old words. MORE") && markdown.contains("](asset:"), "{markdown}");
    let canvas = write_and_go(paste, |canvas_view, window, cx| canvas_view.start_note(point(px(20.), px(700.)), window, cx), cx);
    assert!(canvas.documents.values().any(|document| document.markdown.starts_with("MORE") && document.markdown.contains("](asset:")));
}

#[gpui::test]
fn retry_and_text_only_send_the_draft_after_a_failed_first_answer(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.ask(Ask { document_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "1").unwrap();
    let (canvas_view, cx) = open_canvas(canvas, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.start_answer("first", cx));
    fail(&canvas_view, "first", Kind::Network, cx);
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.keep_draft("first", Some("When?"), cx);
        canvas_view.try_once_more("first", cx);
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents["first"].whole_question(), "When?");
    });
    fail(&canvas_view, "first", Kind::Network, cx);
    canvas_view.update(cx, |canvas_view, cx| {
        assert_eq!(canvas_view.canvas.as_ref().unwrap().draft("first"), Some("When?"));
        canvas_view.keep_draft("first", Some("Where?"), cx);
        canvas_view.try_text_only("first", cx);
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents["first"].whole_question(), "Where?");
    });
    answer(&canvas_view, "first", "Here.", cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        assert_eq!((canvas.documents["first"].whole_question().as_str(), canvas.draft("first")), ("Where?", None));
    });
}

#[gpui::test]
fn retry_sends_the_draft_to_the_agent(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let canvas = canvas_view.canvas.as_mut().unwrap();
        canvas.ask(Ask { document_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "1").unwrap();
        canvas_view.sync_cards(&[], cx);
        canvas_view.keep_draft("first", Some("When?"), cx);
        canvas_view.try_once_more("first", cx);
    });
    cx.run_until_parked();
    let asked = agent.question().unwrap();
    assert_eq!(asked["question"], "When?");
    agent.answer(&asked, "Now.", cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        assert_eq!((canvas.documents["first"].whole_question().as_str(), canvas.draft("first")), ("When?", None));
    });
}

/// The names of the commands that the palette has for some words.
fn offered(words: &str, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    let names = canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands());
    cx.simulate_keystrokes("escape");
    names
}

fn run(words: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn versions_of(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> usize {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of(id).unwrap()].versions)
}

#[gpui::test]
fn the_palette_has_everything_for_questions_in_the_canvas_view_and_in_the_reader(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(two_branches(), cx);
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.keep_answer("a", "All rabbits can dig well.", cx);
        canvas_view.selected_card = Some("a".into());
    });
    cx.run_until_parked();
    let all = ["Edit Question", "Edit Answer", "Rewrite", "Rewrite Branch", "Rewrite Siblings", "Rewrite Tree", "Versions"];
    let has = |names: &[String]| all.map(|name| names.iter().filter(|own| *own == name).count());
    assert_eq!(has(&offered("", &canvas_view, cx)), [1; 7]);
    // The list of versions opens with the keyboard in it, here and in the reader.
    for place in ["canvas", "reader"] {
        run("versions", cx);
        assert!(canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.is_choosing_version(window, cx)), "{place}");
        cx.simulate_keystrokes("escape");
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("a", window, cx));
        cx.run_until_parked();
    }
    assert_eq!(has(&offered("", &canvas_view, cx)), [1; 7]);
    // A document that nobody asked for has none of its own.
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[0].id.clone());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader(&root, window, cx));
    cx.run_until_parked();
    assert_eq!(has(&offered("", &canvas_view, cx)), [0, 0, 0, 0, 0, 1, 0]);
}

#[gpui::test]
fn keys_edit_and_rewrite_the_selected_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    // From far away, the words that are changed come close enough to be read.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx);
        canvas_view.camera.scale = 0.2;
    });
    cx.simulate_keystrokes("cmd-e");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a") && canvas_view.camera.scale >= 0.6));
    cx.simulate_keystrokes("cmd-right");
    cx.simulate_input(" Now?");
    // The keys do not reach the card while its words are changed, so nothing that was typed gets lost.
    cx.simulate_keystrokes("cmd-shift-e cmd-r");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")) && running(&canvas_view, cx).is_empty());
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(running(&canvas_view, cx), ["a"]);
    answer(&canvas_view, "a", "Rabbits dig.", cx);
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document("a").unwrap().whole_question()), "What is a? Now?");

    // A collapsed card opens for it.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.collapse(canvas_view.index_of("a").unwrap(), fold::Scope::Card, cx));
    cx.simulate_keystrokes("cmd-shift-e cmd-right");
    assert!(canvas_view.read_with(cx, |canvas_view, _| !canvas_view.cards[canvas_view.index_of("a").unwrap()].is_collapsed));
    cx.simulate_input(" Often.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!((text(&canvas_view, "a", cx).as_str(), versions_of(&canvas_view, "a", cx)), ("Rabbits dig. Often.", 3));
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    assert_eq!(running(&canvas_view, cx), ["a"]);
}

#[gpui::test]
fn a_key_rewrites_the_branch_in_the_reader(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("a", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-shift-r");
    cx.run_until_parked();
    assert_eq!((running(&canvas_view, cx), state(&canvas_view, "d", cx)), (vec!["a".to_string()], Some(State::Queued)));
}

#[gpui::test]
fn the_stop_key_also_takes_back_a_question_that_waits(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("d").unwrap(), window, cx));
    assert_eq!(state(&canvas_view, "d", cx), Some(State::Queued));
    cx.simulate_keystrokes("cmd-.");
    cx.run_until_parked();
    assert_eq!((state(&canvas_view, "d", cx), running(&canvas_view, cx)), (None, vec!["a".to_string()]));
    // The selected card has nothing to stop any more, so the key is for the answer that is written.
    cx.simulate_keystrokes("cmd-.");
    assert_eq!((state(&canvas_view, "a", cx), running(&canvas_view, cx)), (Some(State::Failed), vec![]));
}

#[gpui::test]
fn the_palette_selects_a_lost_passage_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    lose_passage(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("b").unwrap(), window, cx));
    let offered = offered("", &canvas_view, cx);
    assert!(offered.contains(&"Select Passage Again".to_string()) && !offered.contains(&"Retry Answer".to_string()), "{offered:?}");
    run("select passage", cx);
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.selected_card.clone()).as_deref(), Some("a"));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_popup(canvas_view.index_of("a").unwrap(), asking::Passage::Text(5..9), window, cx));
    cx.run_until_parked();
    assert_eq!((passage(&canvas_view, "b", cx).as_deref(), running(&canvas_view, cx)), (Some("cats"), vec!["b".to_string()]));
}

#[gpui::test]
fn last_rewrite_stops_first(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "d", Scope::One, cx);
    rewrite(&canvas_view, "b", Scope::One, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx));
    assert_eq!(running(&canvas_view, cx), ["b", "d"]);
    cx.simulate_keystrokes("cmd-.");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(!canvas_view.running.contains_key("b"));
        assert!(canvas_view.running.contains_key("d"));
    });
}

#[gpui::test]
fn stop_prefers_the_latest_agent_rewrite_to_older_and_queued_questions(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let _agent = Agent::open(&canvas_view, cx);
    rewrite(&canvas_view, "d", Scope::One, cx);
    rewrite(&canvas_view, "b", Scope::Branch, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx));
    assert_eq!((state(&canvas_view, "b", cx), state(&canvas_view, "c", cx)), (Some(State::Running), Some(State::Queued)));
    cx.simulate_keystrokes("cmd-.");
    assert_eq!((state(&canvas_view, "b", cx), state(&canvas_view, "d", cx)), (Some(State::Failed), Some(State::Running)));
    cx.simulate_keystrokes("cmd-.");
    assert_eq!(state(&canvas_view, "d", cx), Some(State::Failed));
}

#[gpui::test]
fn words_in_a_branch_are_kept_while_they_are_written_and_go_with_escape(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx));
    let unsent = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().unsent(Field::Below("a")).to_string());
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Why?");
    assert_eq!(unsent(cx), "Why?");
    cx.simulate_keystrokes("escape");
    assert_eq!(unsent(cx), "");
}

#[gpui::test]
fn one_command_writes_below_a_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx));
    assert!(!offered("New branch", &canvas_view, cx).is_empty());
    assert!(offered("Ask or note about card", &canvas_view, cx).is_empty());
}

#[gpui::test]
fn question_keys_leave_the_card_behind_the_new_canvas_form_alone(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.reach(canvas_view.index_of("a").unwrap(), window, cx);
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-r cmd-shift-r cmd-e cmd-shift-e");
    assert!(running(&canvas_view, cx).is_empty());
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.library.has_entry() && canvas_view.writing.is_none()));
}

#[gpui::test]
fn opening_a_changed_file_keeps_the_agents_canvas_separate(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("own.canvas");
    let id = store.canvas_at(&path).unwrap();
    let _agent = Agent::open(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, cx| {
        assert!(canvas_view.canvas.is_none());
        assert!(cx.global::<agent::Agents>().has(&id));
        assert!(canvas_view.saver.flush().is_none());
    });
    assert!(store.is_safe(&id));
    std::fs::write(&path, include_bytes!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    let reopened = store.canvas_at(&path).unwrap();
    assert_ne!(reopened, id);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&reopened)));
    assert!(store.file_of(&id).is_none());
}

fn edit_in_place(canvas_view: &Entity<CanvasView>, id: &str, answer: bool, cx: &mut VisualTestContext) {
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let card = canvas_view.index_of(id).unwrap();
        canvas_view.selected_card = Some(id.into());
        if answer { canvas_view.edit_whole_answer(card, window, cx) } else { canvas_view.edit_own_words(card, window, cx) }
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Fresh words");
    cx.simulate_keystrokes("cmd-a");
}

#[gpui::test]
fn the_palette_formats_the_selected_answer_and_escape_keeps_the_selection(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    for (command, expected) in [("Bold", "**Fresh words**"), ("Italic", "*Fresh words*"), ("", "Replaced")] {
        edit_in_place(&canvas_view, "a", true, cx);
        cx.simulate_keystrokes("cmd-/ escape cmd-shift-p");
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
        if command.is_empty() {
            cx.simulate_keystrokes("escape");
            cx.simulate_input("Replaced");
        } else {
            cx.simulate_input(command);
            cx.simulate_keystrokes("enter");
        }
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let field = canvas_view.writing_in().unwrap();
            assert!(field.focus_handle(cx).contains_focused(window, cx));
            assert_eq!(field.read(cx).draft(cx), expected);
        });
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn leaving_the_palette_for_a_command_or_card_keeps_the_answer(cx: &mut TestAppContext) {
    for command in ["Tidy Up", "Imported words", "Settings", "Copy Document as Markdown", "Edit Answer"] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        edit_in_place(&canvas_view, "a", true, cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input(command);
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
        cx.simulate_keystrokes("enter");
        if command == "Edit Answer" {
            // The new answer moves the passages below it. Editing again must wait for them.
            assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with("Still looking for the passages"))));
            assert_eq!(text(&canvas_view, "a", cx), "Fresh words");
            cx.simulate_keystrokes("cmd-shift-p");
            cx.simulate_input(command);
            cx.simulate_keystrokes("enter");
        }
        canvas_view.read_with(cx, |canvas_view, cx| {
            assert_eq!(canvas_view.canvas.as_ref().unwrap().document("a").unwrap().markdown, "Fresh words", "{command}");
            assert_eq!(canvas_view.writing_in().is_some(), command == "Edit Answer", "{command}");
            if let Some(field) = canvas_view.writing_in() {
                assert_eq!(field.read(cx).draft(cx), "Fresh words");
            }
            if command == "Imported words" {
                assert_eq!(canvas_view.selected_card.as_ref(), Some(&canvas_view.canvas.as_ref().unwrap().root_id));
            }
            assert_eq!(canvas_view.setup.is_open(), command == "Settings");
        });
        if command == "Copy Document as Markdown" {
            assert!(cx.read_from_clipboard().unwrap().text().unwrap().contains("Fresh words"));
        }
    }
}

#[gpui::test]
fn settings_over_a_panel_keeps_the_note_and_the_question_draft(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    edit_in_place(&canvas_view, "placed", false, cx);
    cx.simulate_keystrokes("cmd-/");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("placed")));
    cx.simulate_keystrokes("cmd-,");
    assert_eq!(keyboard::document("placed", &canvas_view, cx).markdown, "Fresh words");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.writing_in().is_none() && canvas_view.setup.is_open()));
    let (canvas_view, cx) = open_canvas(tree(), cx);
    edit_in_place(&canvas_view, "a", false, cx);
    cx.simulate_keystrokes("cmd-f");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
    cx.simulate_keystrokes("cmd-,");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.writing_in().is_none() && canvas_view.setup.is_open());
        assert_eq!(canvas_view.canvas.as_ref().unwrap().draft("a"), Some("Fresh words"));
    });
}

#[gpui::test]
fn closing_or_replacing_a_canvas_with_the_palette_open_keeps_the_answer(cx: &mut TestAppContext) {
    for close in [true, false] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        let store = store_of(&canvas_view, cx);
        let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
        edit_in_place(&canvas_view, "a", true, cx);
        cx.simulate_keystrokes("cmd-shift-p");
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            if close {
                canvas_view.close(window, cx);
            } else {
                let canvas = example();
                let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
                canvas_view.show(canvas, cards, window, cx);
            }
            assert!(canvas_view.writing_in().is_none() && canvas_view.saver.flush().is_none());
        });
        assert_eq!(store.load(&id).unwrap().unwrap().document("a").unwrap().markdown, "Fresh words");
    }
}

#[gpui::test]
fn the_new_canvas_form_drops_an_empty_edit_under_search(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.setup.is_ready = Some(true));
    edit_in_place(&canvas_view, "a", true, cx);
    cx.simulate_keystrokes("backspace cmd-f");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
    cx.simulate_keystrokes("cmd-n");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.library.has_entry() && canvas_view.writing_in().is_none()));
    assert_eq!(text(&canvas_view, "a", cx), "All rabbits can dig.");
}

#[gpui::test]
fn copying_selected_words_in_the_palette_leaves_the_answer_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    edit_in_place(&canvas_view, "a", true, cx);
    cx.simulate_keystrokes("cmd-/ cmd-shift-p");
    cx.simulate_input("Copy");
    cx.simulate_keystrokes("enter");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("a")));
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Fresh words");
    cx.simulate_keystrokes("cmd-f cmd-,");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.setup.is_open() && canvas_view.writing_in().is_none()));
    assert_eq!(text(&canvas_view, "a", cx), "Fresh words");
}

#[gpui::test]
fn saving_an_answer_under_search_closes_the_commands_for_that_field(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    give_file(&canvas_view, cx);
    edit_in_place(&canvas_view, "a", true, cx);
    cx.simulate_keystrokes("cmd-shift-p");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands().iter().any(|name| name == "Bold")));
    cx.simulate_keystrokes("cmd-s");
    canvas_view.update_in(cx, |canvas_view, window, _| {
        assert!(canvas_view.writing_in().is_none() && canvas_view.palette.is_none());
        assert!(canvas_view.focus.is_focused(window));
    });
    assert_eq!(text(&canvas_view, "a", cx), "Fresh words");
}

/// Whether the document or one of its versions has these words.
fn has_words(canvas_view: &Entity<CanvasView>, words: &str, cx: &VisualTestContext) -> bool {
    canvas_view.read_with(cx, |canvas_view, _| format!("{:?}", canvas_view.canvas.as_ref().unwrap()).contains(words))
}

fn edit_docked_note(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.selected_card = Some("a".into());
        canvas_view.open_note(canvas_view.index_of("n").unwrap(), true, true, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("A long new thought");
}

#[gpui::test]
fn words_in_an_open_note_go_with_the_answer_that_is_rewritten(cx: &mut TestAppContext) {
    for how in ["cmd-r", "cmd-shift-r", "cmd-e cmd-enter", "palette"] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        TestAppContext::update(cx, crate::menu_bar::install);
        edit_docked_note(&canvas_view, cx);
        assert!(!has_words(&canvas_view, "A long new thought", cx));
        if how == "palette" {
            cx.simulate_keystrokes("cmd-shift-p");
            cx.simulate_input("rewrite");
            cx.simulate_keystrokes("enter");
        } else {
            how.split(' ').for_each(|keys| cx.simulate_keystrokes(keys));
        }
        cx.run_until_parked();
        assert_eq!(running(&canvas_view, cx), ["a"], "{how}");
        // With its branch the note stays open, and Return keeps it as usual.
        cx.simulate_keystrokes("enter");
        assert!(has_words(&canvas_view, "A long new thought", cx), "{how}");
    }
}

#[gpui::test]
fn words_in_an_open_note_are_there_after_undo(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    edit_docked_note(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.undo(window, cx));
    cx.run_until_parked();
    assert!(text(&canvas_view, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn undo_brings_back_a_note_with_the_words_that_were_still_written(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    edit_docked_note(&canvas_view, cx);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("delete note");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("n").is_none()));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(text(&canvas_view, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn an_edit_ends_when_its_card_goes_away_behind_the_palette(cx: &mut TestAppContext) {
    for keys in ["cmd-e", "cmd-shift-e"] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        let_b_wait(&canvas_view, cx);
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("c").unwrap(), window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.simulate_input("A long new thought");
        cx.simulate_keystrokes("cmd-shift-p");
        answer(&canvas_view, "a", "All rabbits can dig.", cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("c").is_none() && canvas_view.writing.is_none()), "{keys}");
        assert!(has_words(&canvas_view, "A long new thought", cx), "{keys}");
    }
}

#[gpui::test]
fn words_in_an_open_note_go_with_the_version_that_is_put_away(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    rewrite(&canvas_view, "a", Scope::One, cx);
    answer(&canvas_view, "a", "New answer.", cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    cx.run_until_parked();
    edit_docked_note(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 1, cx));
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("n").is_none()) && has_words(&canvas_view, "A long new thought", cx));
}

/// `a` is asked again with its branch, and `b` waits for it. When `a` has its answer, `b` begins and `c` below it goes into the old version.
fn let_b_wait(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    rewrite(canvas_view, "a", Scope::Branch, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop("b", cx));
    rewrite(canvas_view, "b", Scope::One, cx);
    assert_eq!(running(canvas_view, cx), ["a"]);
}

#[gpui::test]
fn words_on_a_card_stay_when_a_question_above_it_begins(cx: &mut TestAppContext) {
    // A new branch, the question, the answer and the title of `c`.
    for keys in ["tab", "cmd-e", "cmd-shift-e", "title"] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        let_b_wait(&canvas_view, cx);
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("c").unwrap(), window, cx));
        cx.run_until_parked();
        match keys {
            "title" => canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.rename(canvas_view.index_of("c").unwrap(), window, cx)),
            keys => cx.simulate_keystrokes(keys),
        }
        cx.simulate_input("A long new thought");
        answer(&canvas_view, "a", "All rabbits can dig.", cx);
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("c").is_none()), "{keys}");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(has_words(&canvas_view, "A long new thought", cx), "{keys}");
    }
}

#[gpui::test]
fn escape_still_takes_back_the_words_on_a_card_that_stays(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    edit_docked_note(&canvas_view, cx);
    rewrite(&canvas_view, "b", Scope::One, cx);
    assert_eq!(running(&canvas_view, cx), ["b"]);
    cx.simulate_keystrokes("escape");
    assert_eq!((has_words(&canvas_view, "A long new thought", cx), text(&canvas_view, "n", cx).as_str()), (false, "A note."));
}

#[gpui::test]
fn words_in_an_open_note_stay_in_the_version_in_which_they_were_written(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    // Both versions have the note, because an answer that was changed by hand keeps its cards.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "All rabbits can dig well.", cx));
    cx.run_until_parked();
    edit_docked_note(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 0, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.keep_all_text(window, cx));
    assert_eq!(text(&canvas_view, "n", cx), "A note.");
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_version("a", 1, cx));
    cx.run_until_parked();
    assert!(text(&canvas_view, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn the_list_of_versions_takes_the_place_of_an_open_note(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer("a", "All rabbits can dig well.", cx));
    cx.run_until_parked();
    edit_docked_note(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_versions(canvas_view.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    assert!(canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.note.is_none() && canvas_view.is_choosing_version(window, cx)));
    assert!(text(&canvas_view, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn a_question_grows_with_its_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("b").unwrap());
    // How large the letters of a question are, as a share of those of the answer.
    let share = |question: &crate::text::layout::TextLayout, answer: &crate::text::layout::TextLayout| question.spans[0].size / answer.spans[0].size;
    let shares = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| {
        let live = canvas_view.cards[card].live();
        (share(live.question.as_ref().unwrap(), &live.layout), live.layout.spans[0].size)
    });
    let (usual, small) = shares(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        // Twice, before the first size is laid out.
        canvas_view.set_text_size(card, 1.2, cx);
        canvas_view.set_text_size(card, 1.5, cx);
        canvas_view.resize(card, (500., 400.), window);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 1.5));
    // The words stay as large and as high while they are changed.
    let height = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[card].question.as_ref().unwrap().height);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.edit_question(card, window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!((canvas_view.cards[card].question_height().unwrap() - height).abs() < 1., "{:?} {height}", canvas_view.cards[card].question_height()));
    cx.simulate_keystrokes("escape");
    // A window has a size of its own, and so does a canvas that is opened again.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.set_pinned(card, true, window, cx);
        canvas_view.set_text_size(card, 2., cx);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 2.));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.set_pinned(card, false, window, cx);
        let canvas = canvas_view.canvas.clone().unwrap();
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 1.5));
    // So does the line above the document in the reader.
    let strip = |scale: f64, cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.open_in_reader("b", window, cx);
            canvas_view.set_text_size(card, scale, cx);
        });
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| {
            let pane = &canvas_view.reader.panes[canvas_view.reader.index_of("b").unwrap()];
            share(pane.strip.as_ref().unwrap(), &pane.layout)
        })
    };
    assert_eq!(strip(1.5, cx), strip(1., cx));
}

#[gpui::test]
fn the_line_at_the_top_stays_when_the_question_above_it_gets_taller(cx: &mut TestAppContext) {
    let mut canvas = tree();
    let words: String = (0..60).map(|line| format!("Line {line} about rabbits.\n\n")).collect();
    canvas.edit_answer("b", &words, "2");
    let mut origin = canvas.document("b").unwrap().origin.clone();
    origin["question"] = "Why do rabbits dig so many holes in the ground? ".repeat(6).into();
    canvas.set_origin("b", origin);
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("b").unwrap());
    // The line of the answer that stands at the upper edge of the card, or of the pane in the reader.
    let on_card = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[card];
        let (_, y) = card.text_origin();
        card.layout.place_at(card.body().y - y).0
    });
    let in_reader = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| {
        let pane = canvas_view.reader.index_of("b").unwrap();
        let view = canvas_view.pane_view(pane);
        canvas_view.reader.panes[pane].layout.place_at(f32::from(view.clip.top() - view.origin.y) + 60.).0
    });
    canvas_view.update(cx, |canvas_view, _| canvas_view.cards[card].scroll_by(700.));
    let before = on_card(cx);
    canvas_view.update_in(cx, |canvas_view, window, _| canvas_view.resize(card, (260., 400.), window));
    assert_eq!(on_card(cx), before, "in a narrower card");
    canvas_view.update(cx, |canvas_view, cx| canvas_view.set_text_size(card, 1.6, cx));
    cx.run_until_parked();
    assert_eq!(on_card(cx), before, "in larger letters");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("b", window, cx));
    cx.run_until_parked();
    canvas_view.update(cx, |canvas_view, _| {
        let pane = canvas_view.reader.index_of("b").unwrap();
        canvas_view.reader.panes[pane].scroll = 900.;
    });
    let before = in_reader(cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.set_text_size(card, 1., cx));
    cx.run_until_parked();
    assert_eq!(in_reader(cx), before, "in the reader");
}

#[gpui::test]
fn a_document_that_an_agent_added_is_changed_like_an_answer(cx: &mut TestAppContext) {
    let mut canvas = tree();
    canvas.create(New { id: "added".into(), markdown: "What the studies say.\n\nThey agree.".into(), title: Some("Studies".into()), position: (0., 900.), is_by_agent: true, ..Default::default() }, "1").unwrap();
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("added").unwrap());
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_all(true, cx));
    cx.run_until_parked();
    let words = canvas_view.read_with(cx, |canvas_view, _| {
        let (x, y) = canvas_view.cards[card].text_origin();
        canvas_view.place(x + 20., y + 8.)
    });
    // The first click selects the card and the second one opens its words.
    click(words, 1, cx);
    click(words, 2, cx);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on("added")));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("They do not agree.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_eq!(canvas_view.canvas.as_ref().unwrap().document("added").unwrap().markdown, "They do not agree.");
        assert_eq!(canvas_view.cards[card].parsed.text, "They do not agree.");
    });
}

#[gpui::test]
fn a_double_click_in_the_document_a_canvas_is_about_selects_a_word(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_all(true, cx));
    cx.run_until_parked();
    let (words, root) = canvas_view.read_with(cx, |canvas_view, _| {
        let (x, y) = canvas_view.cards[0].text_origin();
        (canvas_view.place(x + 20., y + 8.), canvas_view.cards[0].id.clone())
    });
    click(words, 1, cx);
    click(words, 2, cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        let selection = canvas_view.selection.as_ref().expect("a word to ask about");
        assert_eq!((&canvas_view.cards[0].parsed.text[selection.range.clone()], canvas_view.writing.is_none()), ("Imported", true));
    });
    // The keyboard still opens its words.
    cx.simulate_keystrokes("escape cmd-shift-e");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on(&root)));
}

#[gpui::test]
fn a_double_click_puts_the_caret_where_it_was(cx: &mut TestAppContext) {
    let words: String = (0..60).map(|line| format!("Line {line} about **rabbits** that dig.\n\n")).collect();
    let mut canvas = tree();
    canvas.edit_answer("b", &words, "2");
    canvas.create(New { id: "note".into(), markdown: words.clone(), is_note: true, position: (0., 900.), size: Some((420., 400.)), ..Default::default() }, "1").unwrap();
    let (canvas_view, cx) = open_canvas(canvas, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.show_all(true, cx));
    cx.run_until_parked();
    for id in ["b", "note"] {
        let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of(id).unwrap());
        canvas_view.update(cx, |canvas_view, _| canvas_view.cards[card].scroll_by(700.));
        // The upper left corner of a letter of the word in bold.
        let at = canvas_view.read_with(cx, |canvas_view, _| {
            let shown = &canvas_view.cards[card];
            let place = shown.parsed.text.find("Line 25").unwrap() + "Line 25 about rab".len();
            let (left, top) = shown.text_origin();
            let (x, y, _, h) = shown.layout.area(&(place..place + 1)).unwrap();
            canvas_view.place(left + x + 0.5, top + y + h / 2.)
        });
        click(at, 1, cx);
        click(at, 2, cx);
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.is_writing_on(id)));
        cx.simulate_input("X");
        // The keyboard of a test types a line break with Enter, which macOS does not do here.
        let save = cx.debug_bounds("Save").unwrap().center();
        cx.simulate_click(save, Modifiers::none());
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| {
            let text = &canvas_view.canvas.as_ref().unwrap().document(id).unwrap().markdown;
            assert!(text.contains("Line 25 about **rabXbits** that dig."), "{id}: {:?}", text.find('X').map(|at| &text[at.saturating_sub(30)..]));
        });
    }
    // The question has its own words.
    let at = canvas_view.read_with(cx, |canvas_view, _| {
        let shown = &canvas_view.cards[canvas_view.index_of("a").unwrap()];
        let question = shown.question.as_ref().unwrap();
        let (left, top) = shown.question_origin();
        let (x, y, _, h) = question.area(&("“Wh".len().."“Wha".len())).unwrap();
        (canvas_view.place(left + x + 0.5, top + y + h / 2.), question.parsed.text.clone())
    });
    click(at.0, 1, cx);
    click(at.0, 2, cx);
    cx.simulate_input("X");
    let draft = canvas_view.read_with(cx, |canvas_view, cx| canvas_view.writing_in().unwrap().read(cx).draft(cx));
    assert_eq!(draft.find('X'), Some(2), "{draft:?} for {:?}", at.1);
}
