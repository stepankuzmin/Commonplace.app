//! Questions that are asked again, answers that are changed by hand, and the versions that both leave behind.

use super::*;
use crate::{
    ai::{Failure, Kind, Part as Answer},
    book::{Ask, versions::{Field, State}},
    canvas::versions::Scope,
};
use gpui::{MouseButton, Pixels, Point};

/// An imported document with the question `a`. Below it `b` is about "rabbits" and has `c`, `d` is about all of `a`, and `n` is a note on "dig".
pub(super) fn tree() -> Book {
    let mut book = Book::new("Root", "Imported words.", None);
    let root = book.root_id.clone();
    let mut ask = |id: &str, parent: &str, words: Option<(&str, usize)>, x: f64| {
        let anchor = words.map_or(Value::Null, |(words, start)| json!({ "offset_start": start, "offset_end": start + words.len() }));
        let ask = Ask {
            node_id: id.into(),
            parent_id: Some(parent.into()),
            question: format!("What is {id}?"),
            is_followup: words.is_none(),
            selected_text: words.map(|(words, _)| words.to_string()).unwrap_or_default(),
            anchor,
            position: (x, 0.),
            size: Some((420., 460.)),
            ..Default::default()
        };
        book.ask(ask, "2026-01-01T00:00:00Z").unwrap();
        book.answer(id, Some(id), Some(if id == "a" { "All rabbits can dig." } else { "Old words." }), None);
    };
    ask("a", &root, None, 500.);
    ask("b", "a", Some(("rabbits", 4)), 1000.);
    ask("c", "b", None, 1500.);
    ask("d", "a", None, 2000.);
    book.create(New { id: "n".into(), parent_id: Some("a".into()), markdown: "A note.".into(), is_note: true, is_docked: true, selected_text: "dig".into(), anchor: json!({ "offset_start": 16, "offset_end": 19 }), ..Default::default() }, "1").unwrap();
    book.set_view_state(&json!({ "view": { "x": -400, "y": 100, "scale": 1 }, "mode": "canvas", "node_id": "a" }));
    book
}

pub(super) fn open_book(book: Book, cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas, cx)
}

fn regenerate(canvas: &Entity<Canvas>, id: &str, scope: Scope, cx: &mut VisualTestContext) {
    canvas.update(cx, |canvas, cx| canvas.regenerate(id, scope, cx));
    cx.run_until_parked();
}

fn answer(canvas: &Entity<Canvas>, id: &str, text: &str, cx: &mut VisualTestContext) {
    canvas.update(cx, |canvas, cx| {
        canvas.receive(id, Answer::Text(text.into()), cx);
        canvas.receive(id, Answer::End(Ok("new-model".into())), cx);
    });
    cx.run_until_parked();
}

fn fail(canvas: &Entity<Canvas>, id: &str, kind: Kind, cx: &mut VisualTestContext) {
    canvas.update(cx, |canvas, cx| canvas.receive(id, Answer::End(Err(Failure::new(kind, "No."))), cx));
    cx.run_until_parked();
}

fn running(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<String> {
    let mut running: Vec<String> = canvas.read_with(cx, |canvas, _| canvas.running.keys().cloned().collect());
    running.sort();
    running
}

fn text(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> String {
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        assert_eq!(card.versions, canvas.book.as_ref().unwrap().node(id).unwrap().history.count());
        card.document.text.clone()
    })
}

fn state(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Option<State> {
    canvas.read_with(cx, |canvas, _| {
        let asking = canvas.book.as_ref().unwrap().asking(id);
        assert_eq!(canvas.cards[canvas.index_of(id).unwrap()].asking, asking);
        asking.map(|asking| asking.state)
    })
}

/// The ids of all cards, after a look at whether the cards and the document belong together.
fn cards(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<String> {
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        for (index, card) in canvas.cards.iter().enumerate() {
            let node = book.node(&card.id).unwrap();
            assert_eq!(canvas.parents[index].map(|parent| canvas.cards[parent].id.clone()), node.parent_id);
            assert_eq!(canvas.order.iter().filter(|other| **other == index).count(), usize::from(!node.is_docked()));
        }
        assert_eq!(canvas.cards.len(), book.nodes.len());
        let mut ids: Vec<String> = canvas.cards.iter().skip(1).map(|card| card.id.clone()).collect();
        ids.sort();
        ids
    })
}

/// The words that a card is about, as its parent shows them.
fn passage(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Option<String> {
    canvas.read_with(cx, |canvas, _| {
        let card = canvas.index_of(id).unwrap();
        let range = canvas.cards[card].anchor.clone()?.range;
        Some(canvas.cards[canvas.parents[card].unwrap()].document.text[range].to_string())
    })
}

fn click(at: Point<Pixels>, count: usize, cx: &mut VisualTestContext) {
    for click_count in 1..=count {
        cx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
        cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
    }
}

/// The middle of the first line of a card's answer.
fn on_answer(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas.read_with(cx, |canvas, _| {
        let (x, y) = canvas.cards[canvas.index_of(id).unwrap()].text_origin();
        canvas.place(x + 20., y + 10.)
    })
}

fn on_question(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas.read_with(cx, |canvas, _| {
        let (x, y) = canvas.cards[canvas.index_of(id).unwrap()].question_origin();
        canvas.place(x + 20., y + 6.)
    })
}

#[gpui::test]
fn one_question_asked_again_takes_its_branch_along_and_a_version_brings_it_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::One, cx);
    assert_eq!((running(&canvas, cx), cards(&canvas, cx)), (vec!["a".to_string()], vec!["a".to_string()]));
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of("a").unwrap()];
        assert!(matches!(card.tail, card::Tail::Writing(_)) && card.edges() == 1 && card.title_mark.is_none());
    });
    answer(&canvas, "a", "New rabbits.", cx);
    assert_eq!((text(&canvas, "a", cx), state(&canvas, "a", cx)), ("New rabbits.".into(), None));
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas, "a", cx), cards(&canvas, cx)), ("All rabbits can dig.".into(), ["a", "b", "c", "d", "n"].map(str::to_string).to_vec()));
    assert_eq!((passage(&canvas, "b", cx).as_deref(), passage(&canvas, "n", cx).as_deref()), (Some("rabbits"), Some("dig")));
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 1, cx));
    assert_eq!((text(&canvas, "a", cx), cards(&canvas, cx)), ("New rabbits.".into(), vec!["a".to_string()]));
    let saved = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    assert_eq!(saved.versions("a").iter().map(|node| node.extension("answer")["model"].clone()).collect::<Vec<_>>(), [Value::Null, json!("new-model")]);
}

#[gpui::test]
fn a_branch_is_answered_from_the_top_and_its_parts_side_by_side(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    assert_eq!(running(&canvas, cx), ["a"]);
    assert_eq!((state(&canvas, "b", cx), text(&canvas, "b", cx)), (Some(State::Queued), "Old words.".into()));
    assert_eq!(passage(&canvas, "b", cx), None, "nobody knows where it will be");
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of("b").unwrap()];
        assert!(card.is_busy() && canvas.can_stop("b") && matches!(card.tail, card::Tail::Agent { is_away: true, .. }));
    });
    answer(&canvas, "a", "Today rabbits sleep and dig.", cx);
    assert_eq!((running(&canvas, cx), state(&canvas, "c", cx)), (vec!["b".to_string(), "d".into()], Some(State::Queued)));
    assert_eq!((passage(&canvas, "b", cx).as_deref(), passage(&canvas, "n", cx).as_deref()), (Some("rabbits"), Some("dig")), "both have moved");
    answer(&canvas, "b", "New b.", cx);
    assert_eq!(running(&canvas, cx), ["c", "d"], "c does not wait for d");
    answer(&canvas, "d", "New d.", cx);
    answer(&canvas, "c", "New c.", cx);
    assert_eq!(["b", "c", "d", "n"].map(|id| text(&canvas, id, cx)), ["New b.", "New c.", "New d.", "A note."]);
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    assert_eq!(["a", "b", "c", "d"].map(|id| text(&canvas, id, cx)), ["All rabbits can dig.", "Old words.", "Old words.", "Old words."]);
}

#[gpui::test]
fn siblings_and_the_whole_tree_start_together(cx: &mut TestAppContext) {
    let mut book = tree();
    book.ask(Ask { node_id: "free".into(), question: "And?".into(), position: (0., 900.), ..Default::default() }, "1").unwrap();
    book.answer("free", None, Some("Old."), None);
    let (canvas, cx) = open_book(book, cx);
    regenerate(&canvas, "b", Scope::Siblings, cx);
    assert_eq!((running(&canvas, cx), cards(&canvas, cx)), (vec!["b".to_string(), "d".into()], ["a", "b", "d", "free", "n"].map(str::to_string).to_vec()));
    regenerate(&canvas, "a", Scope::Tree, cx);
    assert_eq!(running(&canvas, cx).len(), 2, "answers are still being written");
    assert!(canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.says("An answer here is still being written."))));
    for id in ["b", "d"] {
        answer(&canvas, id, "New.", cx);
    }
    let root = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().root_id.clone());
    regenerate(&canvas, &root, Scope::Tree, cx);
    assert_eq!(running(&canvas, cx), ["a", "free"], "the imported document stays");
}

#[gpui::test]
fn a_question_whose_passage_is_gone_waits_until_the_person_selects_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    answer(&canvas, "a", "Many rabbits meet other rabbits.", cx);
    assert_eq!((running(&canvas, cx), state(&canvas, "b", cx), state(&canvas, "c", cx)), (vec!["d".to_string()], Some(State::Lost), Some(State::Queued)));
    assert_eq!((text(&canvas, "b", cx), text(&canvas, "n", cx), passage(&canvas, "n", cx)), ("Old words.".into(), "A note.".into(), None));
    canvas.update_in(cx, |canvas, window, cx| {
        let (a, b) = (canvas.index_of("a").unwrap(), canvas.index_of("b").unwrap());
        assert_eq!(canvas.cards[b].tail.action(), "Select again");
        let button = canvas.cards[b].tail_button().unwrap();
        assert_eq!(canvas.cards[b].part_at(button.x + 1., button.y + 1., true), Some(Part::Retry));
        canvas.press_button(b, Part::Retry, true, window, cx);
        assert_eq!(canvas.active.as_deref(), Some("a"));
        // Escape leaves it, and the question still waits.
        canvas.step_back(window, cx);
        canvas.selection = Some(Selection { card: a, anchor: 5..5, range: 5..12, clicks: 1 });
        canvas.open_popup(window, cx);
        assert!(canvas.popup.take().is_some());
        canvas.press_button(b, Part::Retry, true, window, cx);
        canvas.selection = Some(Selection { card: a, anchor: 24..24, range: 24..31, clicks: 1 });
        canvas.open_popup(window, cx);
        assert!(canvas.popup.is_none());
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), passage(&canvas, "b", cx).as_deref()), (vec!["b".to_string(), "d".into()], Some("rabbits")));
    let origin = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("b").unwrap().origin.clone());
    assert_eq!((&origin["selected_text"], &origin["anchor"]["offset_start"]), (&json!("rabbits"), &json!(24)));
    answer(&canvas, "b", "New b.", cx);
    assert_eq!(running(&canvas, cx), ["c", "d"]);
}

/// `tree` with a second question `other` beside `a`, and `below` under it.
fn two_branches() -> Book {
    let mut book = tree();
    let root = book.root_id.clone();
    for (id, parent) in [("other", root.as_str()), ("below", "other")] {
        book.ask(Ask { node_id: id.into(), parent_id: Some(parent.into()), question: format!("What is {id}?"), is_followup: true, position: (0., 900.), ..Default::default() }, "1").unwrap();
        book.answer(id, None, Some("Old words."), None);
    }
    book
}

#[gpui::test]
fn a_passage_that_is_still_looked_for_is_not_sent_when_another_branch_goes_on(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(two_branches(), cx);
    regenerate(&canvas, "a", Scope::Tree, cx);
    assert_eq!(running(&canvas, cx), ["a", "other"]);
    // Both answers come before the search for the passages of the first one has begun.
    canvas.update(cx, |canvas, cx| {
        for (id, text) in [("a", "Nothing is the same."), ("other", "New.")] {
            canvas.receive(id, Answer::Text(text.into()), cx);
            canvas.receive(id, Answer::End(Ok("new-model".into())), cx);
        }
        let mut running: Vec<&str> = canvas.running.keys().map(String::as_str).collect();
        running.sort();
        assert_eq!(running, ["below", "d"], "b waits for its passage, and nothing else waits for b");
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), state(&canvas, "b", cx), state(&canvas, "c", cx)), (vec!["below".to_string(), "d".into()], Some(State::Lost), Some(State::Queued)));
    assert_eq!(text(&canvas, "b", cx), "Old words.");
}

#[gpui::test]
fn a_book_that_was_left_during_the_search_finds_its_passages_when_it_opens(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    regenerate(&canvas, "a", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.receive("a", Answer::Text("Today rabbits sleep.".into()), cx);
        canvas.receive("a", Answer::End(Ok("new-model".into())), cx);
        canvas.close(window, cx);
    });
    let book = library::open_saved(&store, &id).unwrap();
    assert_eq!((book.asking("b"), &book.node("b").unwrap().origin["anchor"]), (None, &Value::Null), "the old place is not taken for the new one");
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    assert_eq!((passage(&canvas, "b", cx).as_deref(), passage(&canvas, "n", cx), running(&canvas, cx).len()), (Some("rabbits"), None, 0));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_question_without_an_answer_is_not_sent_with_a_passage_that_is_gone(cx: &mut TestAppContext) {
    let mut book = tree();
    book.ask(Ask { node_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), selected_text: "rabbits".into(), anchor: json!({ "offset_start": 4, "offset_end": 11 }), ..Default::default() }, "1").unwrap();
    let (canvas, cx) = open_book(book, cx);
    let retry = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.press_button(canvas.index_of("first").unwrap(), Part::Retry, true, window, cx));
        assert_eq!(canvas.read_with(cx, |canvas, _| canvas.running.len()), 0);
    };
    // Once before the search is done, and once after it.
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Hares can dig.", cx));
    retry(cx);
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx).len(), state(&canvas, "first", cx)), (0, Some(State::Lost)));
    canvas.update(cx, |canvas, cx| canvas.stop("first", cx));
    retry(cx);
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx).len(), state(&canvas, "first", cx)), (0, Some(State::Lost)));
    // The words are there again.
    canvas.update(cx, |canvas, cx| {
        canvas.stop("first", cx);
        canvas.keep_answer("a", "Hares and rabbits can dig.", cx);
        canvas.start_answer("first", cx);
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), passage(&canvas, "first", cx).as_deref()), (vec!["first".to_string()], Some("rabbits")));
}

#[gpui::test]
fn an_old_version_marks_its_passage_where_it_is_in_the_text_of_today(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    answer(&canvas, "a", "Today rabbits sleep.", cx);
    for (id, text) in [("b", "New b."), ("c", "New c."), ("d", "New d.")] {
        answer(&canvas, id, text, cx);
    }
    canvas.update(cx, |canvas, cx| canvas.show_version("b", 0, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas, "b", cx).as_str(), passage(&canvas, "b", cx).as_deref()), ("Old words.", Some("rabbits")));

    // The person selects other words. When that fails, they do not have to do it again.
    canvas.update_in(cx, |canvas, window, cx| canvas.write_question("b".into(), "Why?", window, cx));
    cx.simulate_keystrokes("escape");
    regenerate(&canvas, "a", Scope::Branch, cx);
    answer(&canvas, "a", "They sleep. Hares run.", cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.press_button(canvas.index_of("b").unwrap(), Part::Retry, true, window, cx);
        canvas.selection = Some(Selection { card: canvas.index_of("a").unwrap(), anchor: 12..12, range: 12..17, clicks: 1 });
        canvas.open_popup(window, cx);
    });
    cx.run_until_parked();
    fail(&canvas, "b", Kind::Network, cx);
    assert_eq!((state(&canvas, "b", cx), passage(&canvas, "b", cx).as_deref()), (Some(State::Failed), Some("Hares")));
    canvas.update(cx, |canvas, cx| canvas.try_once_more("b", cx));
    answer(&canvas, "b", "About hares.", cx);
    answer(&canvas, "c", "Newer c.", cx);
    // A version about words that are gone has no passage.
    canvas.update(cx, |canvas, cx| canvas.show_version("b", 1, cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas, "b", cx).as_str(), passage(&canvas, "b", cx)), ("New b.", None));
}

#[gpui::test]
fn a_reaction_that_has_lost_its_passage_still_has_a_dot(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update(cx, |canvas, cx| {
        let a = canvas.index_of("a").unwrap();
        canvas.add_reaction(a, json!({ "offset_start": 0, "offset_end": 3 }), "All".into(), "up", cx);
    });
    let has_dot = |cx: &VisualTestContext| {
        canvas.read_with(cx, |canvas, _| {
            let reaction = canvas.cards.len() - 1;
            assert!(canvas.is_reaction(reaction));
            canvas.dots_of(canvas.index_of("a").unwrap()).iter().any(|dot| dot.child == reaction)
        })
    };
    assert!(!has_dot(cx));
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Some rabbits can dig.", cx));
    cx.run_until_parked();
    assert!(has_dot(cx));
}

#[gpui::test]
fn stop_and_failure_bring_the_old_answer_back_with_its_branch(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let before = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    for (scope, kind) in [(Scope::One, Kind::Stopped), (Scope::Branch, Kind::Network), (Scope::Branch, Kind::Refused)] {
        regenerate(&canvas, "a", scope, cx);
        canvas.update(cx, |canvas, cx| {
            canvas.receive("a", Answer::Text("Half".into()), cx);
            if kind == Kind::Stopped {
                canvas.stop("a", cx);
            }
        });
        cx.run_until_parked();
        fail(&canvas, "a", kind, cx);
        assert_eq!((text(&canvas, "a", cx), state(&canvas, "a", cx), state(&canvas, "b", cx)), ("All rabbits can dig.".into(), Some(State::Failed), None));
        assert_eq!((cards(&canvas, cx).len(), passage(&canvas, "b", cx).as_deref()), (5, Some("rabbits")));
        canvas.read_with(cx, |canvas, _| {
            let card = &canvas.cards[canvas.index_of("a").unwrap()];
            assert!(!card.is_busy() && !matches!(card.tail, card::Tail::None) && card.edges() == 0);
            assert_eq!(canvas.book.as_ref().unwrap().node("a"), before.node("a"));
        });
    }
    // Trying again asks as much as the first time.
    canvas.update_in(cx, |canvas, window, cx| canvas.press_button(canvas.index_of("a").unwrap(), Part::Retry, true, window, cx));
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), state(&canvas, "c", cx)), (vec!["a".to_string()], Some(State::Queued)));
    fail(&canvas, "a", Kind::Network, cx);
    canvas.update(cx, |canvas, cx| canvas.try_once_more("a", cx));
    answer(&canvas, "a", " \n", cx);
    assert_eq!((text(&canvas, "a", cx), state(&canvas, "a", cx)), ("All rabbits can dig.".into(), Some(State::Failed)), "an empty answer is none");
}

#[gpui::test]
fn a_question_that_waits_can_be_stopped_alone(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.press_button(canvas.index_of("b").unwrap(), Part::Stop, true, window, cx));
    assert_eq!(["a", "b", "c", "d"].map(|id| state(&canvas, id, cx)), [Some(State::Running), None, None, Some(State::Queued)]);
    answer(&canvas, "a", "Nothing is the same.", cx);
    assert_eq!((running(&canvas, cx), text(&canvas, "b", cx), state(&canvas, "b", cx)), (vec!["d".to_string()], "Old words.".into(), None));
    // Its passage is gone, so it cannot be asked again before the person selects another one.
    regenerate(&canvas, "b", Scope::One, cx);
    assert_eq!((state(&canvas, "b", cx), cards(&canvas, cx).len()), (Some(State::Lost), 5));
}

#[gpui::test]
fn a_question_goes_out_again_without_the_pictures_that_were_refused(cx: &mut TestAppContext) {
    let mut book = tree();
    let mut origin = book.node("d").unwrap().origin.clone();
    origin["attachment_assets"] = json!(["paste-1.png"]);
    book.set_origin("d", origin);
    let (canvas, cx) = open_book(book, cx);
    regenerate(&canvas, "d", Scope::One, cx);
    fail(&canvas, "d", Kind::NoImages, cx);
    assert_eq!((text(&canvas, "d", cx), state(&canvas, "d", cx)), ("Old words.".into(), Some(State::Failed)));
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    answer(&canvas, "d", "Blind.", cx);
    assert_eq!(text(&canvas, "d", cx), "Blind.");
    let origin = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("d").unwrap().origin.clone());
    assert_eq!(origin["attachment_assets"], json!(["paste-1.png"]));
}

#[gpui::test]
fn editing_an_answer_uses_the_cards_reading_size(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let index = canvas.index_of("a").unwrap();
        canvas.cards[index].text_scale = 1.1;
        canvas.write_answer("a".into(), &["All rabbits can dig."; 50].join("\n"), window, cx);
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, cx| {
        let field = canvas.writing_in().unwrap();
        assert_eq!(field.read(cx).letters, card::em_for(card::EM, 1.1) / card::EM);
        let card = &canvas.cards[canvas.index_of("a").unwrap()];
        let height = f32::from(field.read(cx).height) / field.read(cx).scale;
        assert!(height > 0. && height <= card.max_h - card::HEAD, "{height}");
    });
}

#[gpui::test]
fn another_font_lays_out_the_questions_and_the_answers_again(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let texts = |cx: &VisualTestContext| {
        canvas.read_with(cx, |canvas, _| {
            let card = &canvas.cards[canvas.index_of("a").unwrap()];
            (card.question.clone().unwrap(), card.layout.clone())
        })
    };
    let before = texts(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.show_fonts(window, cx));
    cx.run_until_parked();
    let after = texts(cx);
    assert!(!std::sync::Arc::ptr_eq(&before.0, &after.0) && !std::sync::Arc::ptr_eq(&before.1, &after.1));
}

#[gpui::test]
fn the_answer_makes_room_for_the_question_that_is_changed_above_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let place = |cx: &VisualTestContext| {
        canvas.read_with(cx, |canvas, _| {
            let card = &canvas.cards[canvas.index_of("a").unwrap()];
            (card.question_origin(), card.text_origin().1, card.height())
        })
    };
    let (question, answer, height) = place(cx);
    // A card that is folded opens.
    canvas.update_in(cx, |canvas, window, cx| {
        let card = canvas.index_of("a").unwrap();
        canvas.fold(card, crate::canvas::fold::Scope::Card, cx);
        canvas.edit_question(card, window, cx);
    });
    cx.run_until_parked();
    let field = canvas.read_with(cx, |canvas, _| canvas.writing_in().unwrap());
    let mut write = |lines: usize| {
        field.update_in(cx, |field, window, cx| field.set_draft(&vec!["line"; lines].join("\n"), window, cx));
        cx.run_until_parked();
        canvas.update(cx, |_, cx| cx.notify());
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
    let mut book = tree();
    book.answer("a", Some("a"), Some(&"One paragraph.\n\n".repeat(60)), None);
    let (canvas, cx) = open_book(book, cx);
    let scroll = canvas.update_in(cx, |canvas, window, cx| {
        let card = canvas.index_of("a").unwrap();
        assert!(canvas.cards[card].scroll_by(300.));
        canvas.edit_question(card, window, cx);
        canvas.cards[card].scroll
    });
    assert_eq!(scroll, 0.);
}

/// Opens a field, writes ` MORE` in it, and lets the book go away in one of two ways. Returns the saved book.
fn write_and_go(goes: impl FnOnce(&mut Canvas, &mut Window, &mut Context<Canvas>), opens: impl FnOnce(&mut Canvas, &mut Window, &mut Context<Canvas>), cx: &mut TestAppContext) -> Book {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    canvas.update_in(cx, opens);
    cx.run_until_parked();
    cx.simulate_input(" MORE");
    canvas.update_in(cx, goes);
    canvas.read_with(cx, |canvas, _| canvas.saver.flush());
    let book = library::open_saved(&store, &id).unwrap();
    std::fs::remove_dir_all(store.folder()).unwrap();
    book
}

#[gpui::test]
fn what_someone_still_writes_is_kept_when_the_book_goes_away(cx: &mut TestAppContext) {
    type Go = fn(&mut Canvas, &mut Window, &mut Context<Canvas>);
    let ways: [Go; 2] = [|canvas, window, cx| canvas.close(window, cx), |canvas, window, cx| assert!(canvas.leave(window, cx))];
    for goes in ways {
        let book = write_and_go(goes, |canvas, window, cx| canvas.write_answer("c".into(), "Old words.", window, cx), cx);
        assert_eq!((book.node("c").unwrap().markdown.as_str(), book.versions("c").len()), ("Old words. MORE", 2));
        let book = write_and_go(goes, |canvas, window, cx| canvas.write_question("c".into(), "What is c?", window, cx), cx);
        assert_eq!(book.draft("c"), Some("What is c? MORE"));
        let book = write_and_go(goes, |canvas, window, cx| canvas.write_on_card(canvas.index_of("n").unwrap(), window, cx), cx);
        assert_eq!(book.node("n").unwrap().markdown, "A note. MORE");
        let book = write_and_go(goes, |canvas, window, cx| canvas.start_note(point(px(20.), px(700.)), window, cx), cx);
        assert!(book.nodes.values().any(|node| node.is_note() && node.markdown == "MORE"));
        let book = write_and_go(goes, |canvas, window, cx| canvas.rename(canvas.index_of("c").unwrap(), window, cx), cx);
        assert!(book.node("c").unwrap().title.contains("MORE"), "{}", book.node("c").unwrap().title);
    }
}

#[gpui::test]
fn two_clicks_change_a_question_where_it_stands(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let question = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("a").unwrap().origin["question"].clone());
    let draft = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().draft("a").map(str::to_string));
    let edit = |cx: &mut VisualTestContext| {
        click(on_question(&canvas, "a", cx), 2, cx);
        cx.run_until_parked();
        assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
        cx.simulate_keystrokes("cmd-down");
    };
    edit(cx);
    cx.simulate_input(" Never");
    cx.simulate_keystrokes("escape");
    assert_eq!((running(&canvas, cx).len(), draft(cx)), (0, None));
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
    assert_eq!((running(&canvas, cx), question(cx)), (vec!["a".to_string()], json!("What is a? Now\nagain")));
    fail(&canvas, "a", Kind::Network, cx);
    assert_eq!((question(cx), draft(cx).as_deref()), (json!("What is a?"), Some("What is a? Now\nagain")));
    canvas.update(cx, |canvas, cx| canvas.try_once_more("a", cx));
    answer(&canvas, "a", "Yes.", cx);
    assert_eq!((question(cx), draft(cx)), (json!("What is a? Now\nagain"), None));
}

#[gpui::test]
fn two_clicks_change_an_answer_and_keep_what_is_below_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    click(on_answer(&canvas, "a", cx), 2, cx);
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-left");
    cx.simulate_input("Truly: ");
    cx.simulate_keystrokes("cmd-right enter");
    cx.run_until_parked();
    assert_eq!((text(&canvas, "a", cx).as_str(), cards(&canvas, cx).len(), running(&canvas, cx).len()), ("Truly: All rabbits can dig.", 5, 0));
    assert_eq!((passage(&canvas, "b", cx).as_deref(), passage(&canvas, "n", cx).as_deref()), (Some("rabbits"), Some("dig")));
    // What is below the new version now is not in the old one.
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.write_note(canvas.index_of("n").unwrap(), "Changed.", cx);
        canvas.remove_branch(canvas.index_of("d").unwrap(), window, cx);
        canvas.show_version("a", 0, cx);
        assert!(canvas.removal.is_none(), "it is not in this version, so nothing can bring it back here");
    });
    cx.run_until_parked();
    assert_eq!((text(&canvas, "n", cx).as_str(), text(&canvas, "d", cx).as_str(), passage(&canvas, "b", cx).as_deref()), ("A note.", "Old words.", Some("rabbits")));
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 1, cx));
    assert_eq!((text(&canvas, "n", cx).as_str(), cards(&canvas, cx)), ("Changed.", ["a", "b", "c", "n"].map(str::to_string).to_vec()));
    // Words that stay the same are no version.
    click(on_answer(&canvas, "a", cx), 2, cx);
    cx.simulate_keystrokes("cmd-down enter");
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of("a").unwrap()].versions), 2);
}

#[gpui::test]
fn answer_text_is_selected_with_a_drag_and_sources_keep_their_two_clicks(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let at = on_answer(&canvas, "d", cx);
    canvas.update(cx, |canvas, _| (canvas.camera.x, canvas.active) = (-1900., Some("d".into())));
    let at = at - point(px(1500.), px(0.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at + point(px(40.), px(0.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at + point(px(40.), px(0.)), MouseButton::Left, Modifiers::none());
    canvas.update(cx, |canvas, _| {
        assert!(canvas.popup.take().is_some() && canvas.selection.take().is_some() && canvas.writing_in().is_none());
        canvas.camera.x = 20.;
    });
    let root = canvas.read_with(cx, |canvas, _| canvas.cards[0].id.clone());
    click(on_answer(&canvas, &root, cx), 2, cx);
    canvas.read_with(cx, |canvas, _| assert!(canvas.writing_in().is_none() && canvas.selection.as_ref().is_some_and(|selection| !selection.range.is_empty())));
}

#[gpui::test]
fn the_reader_leads_to_the_source_with_one_click_and_changes_the_question_with_two(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("b", window, cx));
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let strip = |cx: &VisualTestContext| {
        canvas.read_with(cx, |canvas, _| {
            let pane = canvas.reader.index_of("b").unwrap();
            crate::canvas::reader::strip_place(&canvas.reader.panes[pane], &canvas.pane_view(pane)).unwrap().0.origin + point(px(30.), px(6.))
        })
    };
    let current = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.current.clone());
    canvas.update(cx, |canvas, _| canvas.reader.flight = None);
    click(strip(cx), 1, cx);
    assert_eq!(current(cx), "a");
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("b", window, cx));
    click(strip(cx), 2, cx);
    cx.run_until_parked();
    assert!(current(cx) == "b" && canvas.read_with(cx, |canvas, _| canvas.is_writing_on("b")));
    cx.simulate_input(" Really?");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(running(&canvas, cx), ["b"]);
    canvas.read_with(cx, |canvas, _| {
        let pane = &canvas.reader.panes[canvas.reader.index_of("b").unwrap()];
        assert!(pane.strip.as_ref().unwrap().document.text.contains("What is b? Really?"));
    });
    answer(&canvas, "b", "In the reader.", cx);
    let on_text = canvas.read_with(cx, |canvas, _| canvas.pane_view(canvas.reader.index_of("b").unwrap()).origin + point(px(20.), px(10.)));
    click(on_text, 2, cx);
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-down");
    cx.simulate_input(" Changed.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(text(&canvas, "b", cx), "In the reader. Changed.");
    // Going back to the first version closes what is not in it any more.
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.toggle_versions_at(canvas.index_of("b").unwrap(), Bounds::default(), window, cx);
        canvas.show_version("b", 0, cx);
        canvas.open_in_reader("c", window, cx);
        canvas.show_version("b", 2, cx);
    });
    cx.run_until_parked();
    assert_eq!((current(cx).as_str(), canvas.read_with(cx, |canvas, _| canvas.reader.index_of("c"))), ("b", None));
}

#[gpui::test]
fn the_edges_of_old_versions_open_a_list_that_brings_them_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let frame = canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of("a").unwrap()].frame());
    for round in 1..4 {
        canvas.update(cx, |canvas, cx| canvas.keep_answer("a", &format!("All rabbits can dig. {round}"), cx));
        cx.run_until_parked();
    }
    let at = canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of("a").unwrap()];
        let stack = card.stack().unwrap();
        assert_eq!((card.versions, card.edges(), stack.bottom()), (4, 2, card.y), "at most two edges show");
        assert_eq!((card.x, card.y, card.w, card.max_h), (frame.x, frame.y, frame.w, 460.));
        assert_eq!((card.part_at(stack.x + 5., stack.y + 1., true), card.part_at(stack.x + 5., stack.y - 1., true)), (Some(Part::Versions), None));
        canvas.place(stack.x + 40., stack.y + 5.)
    });
    click(at, 1, cx);
    cx.run_until_parked();
    // The newest version is first in the list, and the keyboard starts there.
    cx.simulate_keystrokes("down down enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert_eq!(text(&canvas, "a", cx), "All rabbits can dig. 2");
    cx.simulate_keystrokes("escape");
    canvas.update(cx, |canvas, cx| {
        assert!(canvas.versions_panel(cx).is_none());
        canvas.show_version("a", 9, cx);
        assert!(canvas.toasts.iter().any(|toast| toast.says("There is no such version.")));
    });
}

#[gpui::test]
fn the_menu_offers_what_makes_sense_for_each_card(cx: &mut TestAppContext) {
    let mut book = tree();
    book.edit_answer("d", "Mine.", "2");
    let (canvas, cx) = open_book(book, cx);
    let labels = |id: &str, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.question_labels(id));
    let root = canvas.read_with(cx, |canvas, _| canvas.cards[0].id.clone());
    assert_eq!(labels("a", cx), ["Edit question", "Rewrite", "Rewrite branch"]);
    assert_eq!(labels("d", cx), ["Edit question", "Rewrite", "Rewrite siblings", "Rewrite tree", "Versions"]);
    assert_eq!((labels(&root, cx), labels("n", cx)), (vec!["Rewrite tree"], vec![]));
    // The question can be changed even when the card is folded.
    canvas.update_in(cx, |canvas, window, cx| {
        let card = canvas.index_of("a").unwrap();
        canvas.fold(card, fold::Scope::Card, cx);
        canvas.toggle_card_menu(card, window, cx);
        canvas.choose_in_menu("Edit question", window, cx);
        assert!(canvas.is_writing_on("a"));
    });
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_card_menu(canvas.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(!canvas.is_writing_on("a"), "the keyboard went to the menu");
        canvas.choose_in_menu("Rewrite branch", window, cx);
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), state(&canvas, "c", cx)), (vec!["a".to_string()], Some(State::Queued)));
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(canvas.edit_question(canvas.index_of("a").unwrap(), window, cx) && !canvas.is_writing_on("a"), "its answer is being written");
        assert!(!canvas.edit_question(0, window, cx), "the first document is no question");
        canvas.toggle_card_menu(canvas.index_of("d").unwrap(), window, cx);
        canvas.choose_in_menu("Versions", window, cx);
        assert!(canvas.versions_panel(cx).is_some());
    });
}

#[gpui::test]
fn a_first_document_that_answers_a_question_can_be_asked_again(cx: &mut TestAppContext) {
    let mut book = Book::new("Old name", "Old text.", None);
    let root = book.root_id.clone();
    book.set_origin(&root, json!({ "web_root_question": "How?" }));
    let (canvas, cx) = open_book(book, cx);
    canvas.update_in(cx, |canvas, window, cx| assert!(canvas.edit_question(0, window, cx)));
    cx.simulate_input(" And why?");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    answer(&canvas, &root, "# New name\n\nBecause.", cx);
    let title = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().title.clone());
    assert_eq!((title(cx).as_str(), canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[0].origin.clone())), ("New name", json!({ "web_root_question": "How? And why?" })));
    canvas.update(cx, |canvas, cx| canvas.show_version(&root, 0, cx));
    assert_eq!((title(cx).as_str(), text(&canvas, &root, cx).as_str()), ("Old name", "Old text."));
}

#[gpui::test]
fn a_branch_that_is_removed_for_a_moment_goes_on_when_it_comes_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("b").unwrap(), window, cx));
    answer(&canvas, "a", "Today rabbits sleep.", cx);
    assert_eq!(running(&canvas, cx), ["d"]);
    canvas.update_in(cx, |canvas, window, cx| canvas.undo(window, cx));
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), passage(&canvas, "b", cx).as_deref()), (vec!["b".to_string(), "d".into()], Some("rabbits")));
}

#[gpui::test]
fn a_book_that_is_left_in_the_middle_has_its_old_answers_and_the_new_words(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    regenerate(&canvas, "a", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.receive("a", Answer::Text("Half".into()), cx);
        assert!(canvas.edit_question(canvas.index_of("a").unwrap(), window, cx));
        canvas.write_question("c".into(), "What is c?", window, cx);
    });
    cx.simulate_input(" Or not?");
    canvas.update_in(cx, |canvas, window, cx| canvas.close(window, cx));
    let book = library::open_saved(&store, &id).unwrap();
    assert_eq!((book.node("a").unwrap().markdown.as_str(), book.draft("c")), ("All rabbits can dig.", Some("What is c? Or not?")));
    assert_eq!((book.asking("a").map(|asking| asking.state), book.asking("b")), (Some(State::Failed), None));
    let cards = card::read_cards(&book, &cx.update(|_, cx| cx.text_system().clone()));
    assert!(matches!(cards[1].tail, card::Tail::Unanswered(_)) && !cards[1].is_empty());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

/// An agent that has the open book, and what it hears.
pub(super) struct Agent {
    connection: crate::mcp::Connection,
    pub(super) heard: std::sync::mpsc::Receiver<Value>,
    book: String,
    calls: u64,
}

impl Agent {
    pub(super) fn open(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) -> Agent {
        let book = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
        Agent::open_saved(&book, cx)
    }

    /// An agent that is connected and did not open the book.
    pub(super) fn beside(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) -> Agent {
        let book = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
        let (connection, heard) = crate::mcp::connection(1);
        Agent { connection, heard, book, calls: 0 }
    }

    fn open_saved(book: &str, cx: &mut VisualTestContext) -> Agent {
        let (connection, heard) = crate::mcp::connection(1);
        let mut agent = Agent { connection, heard, book: book.to_string(), calls: 0 };
        agent.call("open", json!({ "book": book }), cx);
        assert_eq!(agent.heard.recv().unwrap()["book_id"], book);
        agent.call("next", json!({ "book": book }), cx);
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
        let sent = json!({ "book": self.book, "request": asked["request"], "sequence": 0, "text": content, "final": true, "title": "New" });
        self.call("answer", json!({ "sent": sent, "by": "Codex" }), cx);
        self.call("next", json!({ "book": self.book }), cx);
    }
}

#[gpui::test]
fn an_agent_gets_each_question_when_it_is_ready_with_the_new_text_above_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    assert!(running(&canvas, cx).is_empty(), "the provider does not answer in a book of an agent");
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

    // Another book covers this one, and the agent goes on behind it.
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let other = Book::new("Other", "text", None);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&other, cx.text_system());
        canvas.show(other, cards, window, cx);
    });
    agent.answer(&fourth, "New c.", cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let mut read = Book::new("Root", "", None);
        read.id = id;
        let cards = card::read_cards(&read, cx.text_system());
        canvas.show(read, cards, window, cx);
    });
    cx.run_until_parked();
    let book = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    assert_eq!(["b", "c", "d"].map(|id| book.node(id).unwrap().markdown.as_str()), ["New b.", "New c.", "New d."]);
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_goes_on_with_a_branch_in_a_book_that_is_not_on_the_screen(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    let first = agent.question().unwrap();
    let other = Book::new("Other", "text", None);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&other, cx.text_system());
        canvas.show(other, cards, window, cx);
    });
    agent.answer(&first, "Today rabbits sleep.", cx);
    let second = agent.question().unwrap();
    assert_eq!((&second["card"], &second["way"]), (&json!("b"), &json!(["Root", "New"])));
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_gets_no_question_whose_passage_is_still_looked_for(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message};
    let (canvas, cx) = open_book(two_branches(), cx);
    let agent = Agent::open(&canvas, cx);
    regenerate(&canvas, "a", Scope::Tree, cx);
    let first = agent.question().unwrap();
    // It gives one question to a helper, so it has both at once.
    let call = |id: u64, args: Value| Event { connection: agent.connection.clone(), message: Message::Call { id, name: "answer".into(), args } };
    let reply = |asked: &Value, more: Value| {
        let mut sent = json!({ "book": agent.book, "request": asked["request"] });
        sent.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "sent": sent, "by": "Codex" })
    };
    let send = |event: Event, cx: &mut VisualTestContext| TestAppContext::update(cx, |cx| agent::receive(event, cx));
    send(call(10, reply(&first, json!({ "delegate": true }))), cx);
    send(Event { connection: agent.connection.clone(), message: Message::Call { id: 11, name: "next".into(), args: json!({ "book": agent.book }) } }, cx);
    let second = agent.question().unwrap();
    assert_eq!((&first["card"], &second["card"]), (&json!("a"), &json!("other")));
    // Nothing else runs between the two answers.
    TestAppContext::update(cx, |cx| {
        agent::receive(call(12, reply(&first, json!({ "title": "New", "sequence": 0, "final": true, "text": "Nothing is the same." }))), cx);
        agent::receive(call(13, reply(&second, json!({ "title": "New", "sequence": 0, "final": true, "text": "New." }))), cx);
        canvas.update(cx, |canvas, cx| assert!(["d", "below"].iter().all(|id| canvas.is_with_agent(id, cx)) && !canvas.is_with_agent("b", cx)));
    });
    cx.run_until_parked();
    assert_eq!((state(&canvas, "b", cx), state(&canvas, "d", cx)), (Some(State::Lost), Some(State::Running)));
    assert!(!canvas.update(cx, |canvas, cx| canvas.is_with_agent("b", cx)));
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
}

#[gpui::test]
fn an_agent_that_opens_a_book_gets_a_waiting_question_only_with_its_passage(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for (text, is_there) in [("Many rabbits dig.", true), ("Hares can dig.", false)] {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        let store = store_of(&canvas, cx);
        let mut book = tree();
        book.ask(Ask { node_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), selected_text: "rabbits".into(), anchor: json!({ "offset_start": 4, "offset_end": 11 }), ..Default::default() }, "1").unwrap();
        // The app ended right after this, before it looked for the passages.
        assert!(book.edit_answer("a", text, "2"));
        store.save(&book, &book.updated_at).unwrap();
        let agent = Agent::open_saved(&book.id, cx);
        cx.run_until_parked();
        let asked = agent.question();
        assert_eq!(asked.as_ref().map(|asked| asked["card"].clone()), is_there.then(|| json!("first")));
        assert_eq!((state(&canvas, "first", cx), passage(&canvas, "first", cx).as_deref()), if is_there { (None, Some("rabbits")) } else { (Some(State::Lost), None) });
        canvas.read_with(cx, |canvas, _| canvas.saver.flush());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}

#[gpui::test]
fn stop_takes_a_question_back_from_the_agent_and_a_change_by_hand_reaches_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    regenerate(&canvas, "a", Scope::One, cx);
    let asked = agent.question().unwrap();
    assert!(canvas.read_with(cx, |canvas, _| canvas.can_stop("a")));
    canvas.update(cx, |canvas, cx| canvas.stop("a", cx));
    cx.run_until_parked();
    assert_eq!((text(&canvas, "a", cx).as_str(), cards(&canvas, cx).len()), ("All rabbits can dig.", 5));
    agent.answer(&asked, "Too late.", cx);
    assert_eq!(text(&canvas, "a", cx), "All rabbits can dig.");

    let thread = |agent: &Agent| agent.question().unwrap()["thread"].to_string();
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(canvas.index_of("a").unwrap(), None, "First?", None, window, cx));
    assert!(thread(&agent).contains("All rabbits can dig."));
    canvas.update(cx, |canvas, cx| canvas.keep_answer("d", "Mine.", cx));
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Written by hand.", cx));
    // The follow-up above still waits for its answer, so the text below it cannot change now.
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    assert_eq!(text(&canvas, "a", cx), "Written by hand.");
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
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
    let (canvas, cx) = open_book(tree(), cx);
    for book in [queued, lost] {
        let text = crate::book::portable::export(&book, &Default::default()).unwrap();
        canvas.update_in(cx, |canvas, window, cx| {
            let book = canvas.store.import(&text).unwrap();
            let cards = card::read_cards(&book, cx.text_system());
            canvas.show(book, cards, window, cx);
        });
        cx.run_until_parked();
        assert!(running(&canvas, cx).is_empty());
        assert_eq!((passage(&canvas, "b", cx).as_deref(), state(&canvas, "b", cx)), (Some("rabbits"), None));
    }
}

/// Asks the branch `a` again. The new answer has no "rabbits", so `b` waits for its passage.
fn lose_passage(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    regenerate(canvas, "a", Scope::Branch, cx);
    answer(canvas, "a", "Many cats sleep.", cx);
    answer(canvas, "d", "New d.", cx);
    assert_eq!(state(canvas, "b", cx), Some(State::Lost));
}

#[gpui::test]
fn selected_words_are_for_a_new_question_when_the_old_one_does_not_wait_any_more(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    lose_passage(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.retry("b", window, cx));
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        let a = canvas.index_of("a").unwrap();
        canvas.show_popup(a, asking::Passage::Text(0..3), window, cx);
        assert!(canvas.popup.is_some());
    });
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), passage(&canvas, "b", cx).as_deref()), (vec![], Some("rabbits")));
}

#[gpui::test]
fn importing_an_unfinished_answer_restores_the_branch_and_its_drafts(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let mut book = tree();
    book.set_draft("a", Some("Changed question"));
    book.set_draft("b", Some("Unsent follow-up"));
    book.ask_again("a", false);
    assert_eq!(book.begin_ready("2"), ["a"]);
    assert!(book.node("b").is_none());
    let file = crate::book::portable::export(&book, &Default::default()).unwrap();
    let imported = store.import(&file).unwrap();
    assert_eq!(imported.node("a").unwrap().markdown, "All rabbits can dig.");
    assert_eq!(imported.draft("a"), Some("Changed question"));
    assert_eq!(imported.draft("b"), Some("Unsent follow-up"));
    assert_eq!(imported.asking("a").unwrap().state, State::Failed);
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn an_imported_question_stays_unsent_when_its_passage_returns(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    lose_passage(&canvas, cx);
    canvas.update(cx, |canvas, cx| canvas.keep_draft("b", Some("Changed words"), cx));
    let file = canvas.read_with(cx, |canvas, _| crate::book::portable::export(canvas.book.as_ref().unwrap(), &Default::default()).unwrap());
    let book = store.import(&file).unwrap();
    assert_eq!(book.draft("b"), Some("Changed words"));
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Many rabbits sleep.", cx));
    cx.run_until_parked();
    assert_eq!(running(&canvas, cx), Vec::<String>::new());
    for id in ["b", "c"] {
        assert_eq!(state(&canvas, id, cx), None);
        assert_eq!(text(&canvas, id, cx), "Old words.");
    }
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn a_question_goes_on_when_a_change_by_hand_brings_its_passage_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    lose_passage(&canvas, cx);
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Many dogs sleep.", cx));
    cx.run_until_parked();
    assert_eq!((state(&canvas, "b", cx), running(&canvas, cx)), (Some(State::Lost), vec![]));
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "Many rabbits sleep.", cx));
    cx.run_until_parked();
    assert_eq!((passage(&canvas, "b", cx).as_deref(), running(&canvas, cx)), (Some("rabbits"), vec!["b".to_string()]));
    answer(&canvas, "b", "New b.", cx);
    assert_eq!(running(&canvas, cx), ["c"]);
}

#[gpui::test]
fn the_changed_words_of_a_question_go_away_with_its_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let draft = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().draft("d").map(str::to_string));
    canvas.update(cx, |canvas, cx| canvas.keep_draft("d", Some("Changed words"), cx));
    let remove = |canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>| {
        let d = canvas.index_of("d").unwrap();
        canvas.remove_branch(d, window, cx);
    };
    canvas.update_in(cx, remove);
    canvas.update_in(cx, |canvas, window, cx| canvas.undo_removal(window, cx));
    assert_eq!(draft(&canvas, cx).as_deref(), Some("Changed words"));
    canvas.update_in(cx, remove);
    let has_saved_draft = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| {
        canvas.saver.flush();
        canvas.store.load(&canvas.book.as_ref().unwrap().id).unwrap().unwrap().draft("d").is_some()
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(has_saved_draft(&canvas, cx), "the card can still come back");
    // Nobody presses Undo.
    cx.executor().advance_clock(Duration::from_secs(60));
    cx.run_until_parked();
    assert_eq!((draft(&canvas, cx), has_saved_draft(&canvas, cx)), (None, false));
}

#[gpui::test]
fn words_that_were_not_sent_are_there_when_the_book_opens_again(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let select = |canvas: &mut Canvas, range, window: &mut Window, cx: &mut Context<Canvas>| canvas.show_popup(canvas.index_of("a").unwrap(), asking::Passage::Text(range), window, cx);
    canvas.update_in(cx, |canvas, window, cx| select(canvas, 0..3, window, cx));
    cx.simulate_input("Passage");
    // Another field takes the place of this one.
    canvas.update_in(cx, |canvas, window, cx| select(canvas, 4..11, window, cx));
    cx.simulate_input(" two");
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("a", window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.reader.composer.as_ref().unwrap().0.focus_handle(cx), cx));
    cx.simulate_input("Reader");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.close_reader(window, cx);
        canvas.start_branch(canvas.index_of("a").unwrap(), window, cx);
    });
    cx.simulate_input("Below");
    // The app stops here, without a chance to make a note of what is written in the branch.
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| canvas.saver.flush());

    let book = library::open_saved(&store, &id).unwrap();
    let is_empty = |book: &Book| [Field::Below("a"), Field::Passage("a"), Field::Reader].iter().all(|field| book.unsent(*field).is_empty());
    assert_eq!((book.unsent(Field::Below("a")), book.unsent(Field::Passage("a")), book.unsent(Field::Reader)), ("Below", "Passage two", "Reader"));
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
        assert_eq!(canvas.reader.composer.as_ref().unwrap().0.read(cx).draft(cx), "Reader");
        assert!(canvas.has_draft("a") && canvas.writing.is_none(), "the words wait for the next branch");
        canvas.close_reader(window, cx);
        select(canvas, 0..3, window, cx);
    });
    // What is sent or left with Escape is not kept.
    cx.simulate_keystrokes("escape");
    canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(canvas.index_of("a").unwrap(), window, cx));
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(canvas.book.as_ref().unwrap().nodes.values().any(|node| node.markdown == "Below!"));
        canvas.reader_event(&crate::composer::Event::Note { text: "Reader".into(), is_placed: false }, window, cx);
        assert!(is_empty(canvas.book.as_ref().unwrap()));
    });
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_picture_that_is_not_ready_is_kept_when_the_book_goes_away(cx: &mut TestAppContext) {
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let paste = |_: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>| {
        let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, bytes.clone());
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&picture));
        window.dispatch_action(Box::new(gpui_base::input::Paste), cx);
        // The paste comes before this, and the picture is ready only later.
        cx.defer_in(window, |canvas, window, cx| {
            assert!(canvas.writing_in().unwrap().read(cx).is_busy());
            canvas.close(window, cx);
        });
    };
    let book = write_and_go(paste, |canvas, window, cx| canvas.write_answer("c".into(), "Old words.", window, cx), cx);
    let markdown = &book.node("c").unwrap().markdown;
    assert!(markdown.starts_with("Old words. MORE") && markdown.contains("](asset:"), "{markdown}");
    let book = write_and_go(paste, |canvas, window, cx| canvas.start_note(point(px(20.), px(700.)), window, cx), cx);
    assert!(book.nodes.values().any(|node| node.markdown.starts_with("MORE") && node.markdown.contains("](asset:")));
}

#[gpui::test]
fn retry_and_text_only_send_the_draft_after_a_failed_first_answer(cx: &mut TestAppContext) {
    let mut book = tree();
    book.ask(Ask { node_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "1").unwrap();
    let (canvas, cx) = open_book(book, cx);
    canvas.update(cx, |canvas, cx| canvas.start_answer("first", cx));
    fail(&canvas, "first", Kind::Network, cx);
    canvas.update(cx, |canvas, cx| {
        canvas.keep_draft("first", Some("When?"), cx);
        canvas.try_once_more("first", cx);
        assert_eq!(canvas.book.as_ref().unwrap().nodes["first"].whole_question(), "When?");
    });
    fail(&canvas, "first", Kind::Network, cx);
    canvas.update(cx, |canvas, cx| {
        assert_eq!(canvas.book.as_ref().unwrap().draft("first"), Some("When?"));
        canvas.keep_draft("first", Some("Where?"), cx);
        canvas.try_text_only("first", cx);
        assert_eq!(canvas.book.as_ref().unwrap().nodes["first"].whole_question(), "Where?");
    });
    answer(&canvas, "first", "Here.", cx);
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        assert_eq!((book.nodes["first"].whole_question().as_str(), book.draft("first")), ("Where?", None));
    });
}

#[gpui::test]
fn retry_sends_the_draft_to_the_agent(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update(cx, |canvas, cx| {
        let book = canvas.book.as_mut().unwrap();
        book.ask(Ask { node_id: "first".into(), parent_id: Some("a".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "1").unwrap();
        canvas.sync_cards(&[], cx);
        canvas.keep_draft("first", Some("When?"), cx);
        canvas.try_once_more("first", cx);
    });
    cx.run_until_parked();
    let asked = agent.question().unwrap();
    assert_eq!(asked["question"], "When?");
    agent.answer(&asked, "Now.", cx);
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        assert_eq!((book.nodes["first"].whole_question().as_str(), book.draft("first")), ("When?", None));
    });
}

/// The names of the commands that the palette has for some words.
fn offered(words: &str, canvas: &Entity<Canvas>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    let names = canvas.read_with(cx, |canvas, _| canvas.found_commands());
    cx.simulate_keystrokes("escape");
    names
}

fn run(words: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn versions_of(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> usize {
    canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of(id).unwrap()].versions)
}

#[gpui::test]
fn the_palette_has_everything_for_questions_on_the_canvas_and_in_the_reader(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(two_branches(), cx);
    canvas.update(cx, |canvas, cx| {
        canvas.keep_answer("a", "All rabbits can dig well.", cx);
        canvas.active = Some("a".into());
    });
    cx.run_until_parked();
    let all = ["Edit Question", "Edit Answer", "Rewrite", "Rewrite Branch", "Rewrite Siblings", "Rewrite Tree", "Versions"];
    let has = |names: &[String]| all.map(|name| names.iter().filter(|own| *own == name).count());
    assert_eq!(has(&offered("", &canvas, cx)), [1; 7]);
    // The list of versions opens with the keyboard in it, here and in the reader.
    for place in ["canvas", "reader"] {
        run("versions", cx);
        assert!(canvas.update_in(cx, |canvas, window, cx| canvas.is_choosing_version(window, cx)), "{place}");
        cx.simulate_keystrokes("escape");
        canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("a", window, cx));
        cx.run_until_parked();
    }
    assert_eq!(has(&offered("", &canvas, cx)), [1; 7]);
    // A document that nobody asked for has none of its own.
    let root = canvas.read_with(cx, |canvas, _| canvas.cards[0].id.clone());
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader(&root, window, cx));
    cx.run_until_parked();
    assert_eq!(has(&offered("", &canvas, cx)), [0, 0, 0, 0, 0, 1, 0]);
}

#[gpui::test]
fn keys_edit_and_rewrite_the_selected_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    // From far away, the words that are changed come close enough to be read.
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.reach(canvas.index_of("a").unwrap(), window, cx);
        canvas.camera.scale = 0.2;
    });
    cx.simulate_keystrokes("cmd-e");
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a") && canvas.camera.scale >= 0.6));
    cx.simulate_keystrokes("cmd-right");
    cx.simulate_input(" Now?");
    // The keys do not reach the card while its words are changed, so nothing that was typed gets lost.
    cx.simulate_keystrokes("cmd-shift-e cmd-r");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")) && running(&canvas, cx).is_empty());
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(running(&canvas, cx), ["a"]);
    answer(&canvas, "a", "Rabbits dig.", cx);
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("a").unwrap().whole_question()), "What is a? Now?");

    // A folded card opens for it.
    canvas.update(cx, |canvas, cx| canvas.fold(canvas.index_of("a").unwrap(), fold::Scope::Card, cx));
    cx.simulate_keystrokes("cmd-shift-e cmd-right");
    assert!(canvas.read_with(cx, |canvas, _| !canvas.cards[canvas.index_of("a").unwrap()].is_collapsed));
    cx.simulate_input(" Often.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!((text(&canvas, "a", cx).as_str(), versions_of(&canvas, "a", cx)), ("Rabbits dig. Often.", 3));
    cx.simulate_keystrokes("cmd-r");
    cx.run_until_parked();
    assert_eq!(running(&canvas, cx), ["a"]);
}

#[gpui::test]
fn a_key_rewrites_the_branch_in_the_reader(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("a", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-shift-r");
    cx.run_until_parked();
    assert_eq!((running(&canvas, cx), state(&canvas, "d", cx)), (vec!["a".to_string()], Some(State::Queued)));
}

#[gpui::test]
fn the_stop_key_also_takes_back_a_question_that_waits(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("d").unwrap(), window, cx));
    assert_eq!(state(&canvas, "d", cx), Some(State::Queued));
    cx.simulate_keystrokes("cmd-.");
    cx.run_until_parked();
    assert_eq!((state(&canvas, "d", cx), running(&canvas, cx)), (None, vec!["a".to_string()]));
    // The selected card has nothing to stop any more, so the key is for the answer that is written.
    cx.simulate_keystrokes("cmd-.");
    assert!(canvas.read_with(cx, |canvas, _| canvas.running["a"].is_stopped()));
}

#[gpui::test]
fn the_palette_selects_a_lost_passage_again(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    lose_passage(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("b").unwrap(), window, cx));
    let offered = offered("", &canvas, cx);
    assert!(offered.contains(&"Select Passage Again".to_string()) && !offered.contains(&"Retry Answer".to_string()), "{offered:?}");
    run("select passage", cx);
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.active.clone()).as_deref(), Some("a"));
    canvas.update_in(cx, |canvas, window, cx| canvas.show_popup(canvas.index_of("a").unwrap(), asking::Passage::Text(5..9), window, cx));
    cx.run_until_parked();
    assert_eq!((passage(&canvas, "b", cx).as_deref(), running(&canvas, cx)), (Some("cats"), vec!["b".to_string()]));
}

#[gpui::test]
fn last_rewrite_stops_first(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "d", Scope::One, cx);
    regenerate(&canvas, "b", Scope::One, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("a").unwrap(), window, cx));
    assert_eq!(running(&canvas, cx), ["b", "d"]);
    cx.simulate_keystrokes("cmd-.");
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.running["b"].is_stopped());
        assert!(!canvas.running["d"].is_stopped());
    });
}

#[gpui::test]
fn stop_prefers_the_latest_agent_rewrite_to_older_and_queued_questions(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let _agent = Agent::open(&canvas, cx);
    regenerate(&canvas, "d", Scope::One, cx);
    regenerate(&canvas, "b", Scope::Branch, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("a").unwrap(), window, cx));
    assert_eq!((state(&canvas, "b", cx), state(&canvas, "c", cx)), (Some(State::Running), Some(State::Queued)));
    cx.simulate_keystrokes("cmd-.");
    assert_eq!((state(&canvas, "b", cx), state(&canvas, "d", cx)), (Some(State::Failed), Some(State::Running)));
    cx.simulate_keystrokes("cmd-.");
    assert_eq!(state(&canvas, "d", cx), Some(State::Failed));
}

#[gpui::test]
fn words_in_a_branch_are_kept_while_they_are_written_and_go_with_escape(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("a").unwrap(), window, cx));
    let unsent = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().unsent(Field::Below("a")).to_string());
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Why?");
    assert_eq!(unsent(cx), "Why?");
    cx.simulate_keystrokes("escape");
    assert_eq!(unsent(cx), "");
}

#[gpui::test]
fn one_command_writes_below_a_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("a").unwrap(), window, cx));
    assert!(!offered("New branch", &canvas, cx).is_empty());
    assert!(offered("Ask or note about card", &canvas, cx).is_empty());
}

#[gpui::test]
fn question_keys_leave_the_card_behind_the_new_book_form_alone(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.reach(canvas.index_of("a").unwrap(), window, cx);
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-r cmd-shift-r cmd-e cmd-shift-e");
    assert!(running(&canvas, cx).is_empty());
    assert!(canvas.read_with(cx, |canvas, _| canvas.library.has_entry() && canvas.writing.is_none()));
}

#[gpui::test]
fn opening_a_changed_file_keeps_the_agents_book_separate(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("own.canvas");
    let id = store.book_at(&path).unwrap();
    let _agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, cx| {
        assert!(canvas.book.is_none());
        assert!(cx.global::<agent::Agents>().has(&id));
        assert!(canvas.saver.flush().is_none());
    });
    assert!(store.is_safe(&id));
    std::fs::write(&path, include_bytes!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    let reopened = store.book_at(&path).unwrap();
    assert_ne!(reopened, id);
    assert!(canvas.read_with(cx, |canvas, _| canvas.has_book(&reopened)));
    assert!(store.file_of(&id).is_none());
}

fn edit_in_place(canvas: &Entity<Canvas>, id: &str, answer: bool, cx: &mut VisualTestContext) {
    canvas.update_in(cx, |canvas, window, cx| {
        let card = canvas.index_of(id).unwrap();
        canvas.active = Some(id.into());
        if answer { canvas.edit_whole_answer(card, window, cx) } else { canvas.edit_own_words(card, window, cx) }
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Fresh words");
    cx.simulate_keystrokes("cmd-a");
}

#[gpui::test]
fn the_palette_formats_the_selected_answer_and_escape_keeps_the_selection(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    for (command, expected) in [("Bold", "**Fresh words**"), ("Italic", "*Fresh words*"), ("", "Replaced")] {
        edit_in_place(&canvas, "a", true, cx);
        cx.simulate_keystrokes("cmd-/ escape cmd-shift-p");
        assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
        if command.is_empty() {
            cx.simulate_keystrokes("escape");
            cx.simulate_input("Replaced");
        } else {
            cx.simulate_input(command);
            cx.simulate_keystrokes("enter");
        }
        canvas.update_in(cx, |canvas, window, cx| {
            let field = canvas.writing_in().unwrap();
            assert!(field.focus_handle(cx).contains_focused(window, cx));
            assert_eq!(field.read(cx).draft(cx), expected);
        });
        cx.simulate_keystrokes("escape");
    }
}

#[gpui::test]
fn leaving_the_palette_for_a_command_or_card_keeps_the_answer(cx: &mut TestAppContext) {
    for command in ["Tidy Up", "Imported words", "Settings", "Copy Document as Markdown", "Edit Answer"] {
        let (canvas, cx) = open_book(tree(), cx);
        edit_in_place(&canvas, "a", true, cx);
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input(command);
        assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
        cx.simulate_keystrokes("enter");
        if command == "Edit Answer" {
            // The new answer moves the passages below it. Editing again must wait for them.
            assert!(canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with("Still looking for the passages"))));
            assert_eq!(text(&canvas, "a", cx), "Fresh words");
            cx.simulate_keystrokes("cmd-shift-p");
            cx.simulate_input(command);
            cx.simulate_keystrokes("enter");
        }
        canvas.read_with(cx, |canvas, cx| {
            assert_eq!(canvas.book.as_ref().unwrap().node("a").unwrap().markdown, "Fresh words", "{command}");
            assert_eq!(canvas.writing_in().is_some(), command == "Edit Answer", "{command}");
            if let Some(field) = canvas.writing_in() {
                assert_eq!(field.read(cx).draft(cx), "Fresh words");
            }
            if command == "Imported words" {
                assert_eq!(canvas.active.as_ref(), Some(&canvas.book.as_ref().unwrap().root_id));
            }
            assert_eq!(canvas.setup.is_open(), command == "Settings");
        });
        if command == "Copy Document as Markdown" {
            assert!(cx.read_from_clipboard().unwrap().text().unwrap().contains("Fresh words"));
        }
    }
}

#[gpui::test]
fn settings_over_a_panel_keeps_the_note_and_the_question_draft(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    edit_in_place(&canvas, "placed", false, cx);
    cx.simulate_keystrokes("cmd-/");
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("placed")));
    cx.simulate_keystrokes("cmd-,");
    assert_eq!(keyboard::node("placed", &canvas, cx).markdown, "Fresh words");
    assert!(canvas.read_with(cx, |canvas, _| canvas.writing_in().is_none() && canvas.setup.is_open()));
    let (canvas, cx) = open_book(tree(), cx);
    edit_in_place(&canvas, "a", false, cx);
    cx.simulate_keystrokes("cmd-f");
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
    cx.simulate_keystrokes("cmd-,");
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.writing_in().is_none() && canvas.setup.is_open());
        assert_eq!(canvas.book.as_ref().unwrap().draft("a"), Some("Fresh words"));
    });
}

#[gpui::test]
fn closing_or_replacing_a_book_with_the_palette_open_keeps_the_answer(cx: &mut TestAppContext) {
    for close in [true, false] {
        let (canvas, cx) = open_book(tree(), cx);
        let store = store_of(&canvas, cx);
        let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
        edit_in_place(&canvas, "a", true, cx);
        cx.simulate_keystrokes("cmd-shift-p");
        assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
        canvas.update_in(cx, |canvas, window, cx| {
            if close {
                canvas.close(window, cx);
            } else {
                let book = example();
                let cards = card::read_cards(&book, cx.text_system());
                canvas.show(book, cards, window, cx);
            }
            assert!(canvas.writing_in().is_none() && canvas.saver.flush().is_none());
        });
        assert_eq!(store.load(&id).unwrap().unwrap().node("a").unwrap().markdown, "Fresh words");
    }
}

#[gpui::test]
fn the_new_book_form_drops_an_empty_edit_under_search(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update(cx, |canvas, _| canvas.setup.is_ready = Some(true));
    edit_in_place(&canvas, "a", true, cx);
    cx.simulate_keystrokes("backspace cmd-f");
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
    cx.simulate_keystrokes("cmd-n");
    assert!(canvas.read_with(cx, |canvas, _| canvas.library.has_entry() && canvas.writing_in().is_none()));
    assert_eq!(text(&canvas, "a", cx), "All rabbits can dig.");
}

#[gpui::test]
fn copying_selected_words_in_the_palette_leaves_the_answer_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    edit_in_place(&canvas, "a", true, cx);
    cx.simulate_keystrokes("cmd-/ cmd-shift-p");
    cx.simulate_input("Copy");
    cx.simulate_keystrokes("enter");
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("a")));
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Fresh words");
    cx.simulate_keystrokes("cmd-f cmd-,");
    assert!(canvas.read_with(cx, |canvas, _| canvas.setup.is_open() && canvas.writing_in().is_none()));
    assert_eq!(text(&canvas, "a", cx), "Fresh words");
}

#[gpui::test]
fn saving_an_answer_under_search_closes_the_commands_for_that_field(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    give_file(&canvas, cx);
    edit_in_place(&canvas, "a", true, cx);
    cx.simulate_keystrokes("cmd-shift-p");
    assert!(canvas.read_with(cx, |canvas, _| canvas.found_commands().iter().any(|name| name == "Bold")));
    cx.simulate_keystrokes("cmd-s");
    canvas.update_in(cx, |canvas, window, _| {
        assert!(canvas.writing_in().is_none() && canvas.palette.is_none());
        assert!(canvas.focus.is_focused(window));
    });
    assert_eq!(text(&canvas, "a", cx), "Fresh words");
}

/// Whether the document or one of its versions has these words.
fn has_words(canvas: &Entity<Canvas>, words: &str, cx: &VisualTestContext) -> bool {
    canvas.read_with(cx, |canvas, _| format!("{:?}", canvas.book.as_ref().unwrap()).contains(words))
}

fn edit_docked_note(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.active = Some("a".into());
        canvas.open_note(canvas.index_of("n").unwrap(), true, true, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_input("A long new thought");
}

#[gpui::test]
fn words_in_an_open_note_go_with_the_answer_that_is_rewritten(cx: &mut TestAppContext) {
    for how in ["cmd-r", "cmd-shift-r", "cmd-e cmd-enter", "palette"] {
        let (canvas, cx) = open_book(tree(), cx);
        TestAppContext::update(cx, crate::menu_bar::install);
        edit_docked_note(&canvas, cx);
        assert!(!has_words(&canvas, "A long new thought", cx));
        if how == "palette" {
            cx.simulate_keystrokes("cmd-shift-p");
            cx.simulate_input("rewrite");
            cx.simulate_keystrokes("enter");
        } else {
            how.split(' ').for_each(|keys| cx.simulate_keystrokes(keys));
        }
        cx.run_until_parked();
        assert_eq!(running(&canvas, cx), ["a"], "{how}");
        // With its branch the note stays open, and Return keeps it as usual.
        cx.simulate_keystrokes("enter");
        assert!(has_words(&canvas, "A long new thought", cx), "{how}");
    }
}

#[gpui::test]
fn words_in_an_open_note_are_there_after_undo(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    edit_docked_note(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.undo(window, cx));
    cx.run_until_parked();
    assert!(text(&canvas, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn undo_brings_back_a_note_with_the_words_that_were_still_written(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    edit_docked_note(&canvas, cx);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("delete note");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("n").is_none()));
    cx.simulate_keystrokes("cmd-z");
    cx.run_until_parked();
    assert!(text(&canvas, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn an_edit_ends_when_its_card_goes_away_behind_the_palette(cx: &mut TestAppContext) {
    for keys in ["cmd-e", "cmd-shift-e"] {
        let (canvas, cx) = open_book(tree(), cx);
        let_b_wait(&canvas, cx);
        canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("c").unwrap(), window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes(keys);
        cx.simulate_input("A long new thought");
        cx.simulate_keystrokes("cmd-shift-p");
        answer(&canvas, "a", "All rabbits can dig.", cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("c").is_none() && canvas.writing.is_none()), "{keys}");
        assert!(has_words(&canvas, "A long new thought", cx), "{keys}");
    }
}

#[gpui::test]
fn words_in_an_open_note_go_with_the_version_that_is_put_away(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    regenerate(&canvas, "a", Scope::One, cx);
    answer(&canvas, "a", "New answer.", cx);
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    cx.run_until_parked();
    edit_docked_note(&canvas, cx);
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 1, cx));
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("n").is_none()) && has_words(&canvas, "A long new thought", cx));
}

/// `a` is asked again with its branch, and `b` waits for it. When `a` has its answer, `b` begins and `c` below it goes into the old version.
fn let_b_wait(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    regenerate(canvas, "a", Scope::Branch, cx);
    canvas.update(cx, |canvas, cx| canvas.stop("b", cx));
    regenerate(canvas, "b", Scope::One, cx);
    assert_eq!(running(canvas, cx), ["a"]);
}

#[gpui::test]
fn words_on_a_card_stay_when_a_question_above_it_begins(cx: &mut TestAppContext) {
    // A new branch, the question, the answer and the title of `c`.
    for keys in ["tab", "cmd-e", "cmd-shift-e", "title"] {
        let (canvas, cx) = open_book(tree(), cx);
        let_b_wait(&canvas, cx);
        canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of("c").unwrap(), window, cx));
        cx.run_until_parked();
        match keys {
            "title" => canvas.update_in(cx, |canvas, window, cx| canvas.rename(canvas.index_of("c").unwrap(), window, cx)),
            keys => cx.simulate_keystrokes(keys),
        }
        cx.simulate_input("A long new thought");
        answer(&canvas, "a", "All rabbits can dig.", cx);
        assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("c").is_none()), "{keys}");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(has_words(&canvas, "A long new thought", cx), "{keys}");
    }
}

#[gpui::test]
fn escape_still_takes_back_the_words_on_a_card_that_stays(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    edit_docked_note(&canvas, cx);
    regenerate(&canvas, "b", Scope::One, cx);
    assert_eq!(running(&canvas, cx), ["b"]);
    cx.simulate_keystrokes("escape");
    assert_eq!((has_words(&canvas, "A long new thought", cx), text(&canvas, "n", cx).as_str()), (false, "A note."));
}

#[gpui::test]
fn words_in_an_open_note_stay_in_the_version_in_which_they_were_written(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    // Both versions have the note, because an answer that was changed by hand keeps its cards.
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "All rabbits can dig well.", cx));
    cx.run_until_parked();
    edit_docked_note(&canvas, cx);
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 0, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.keep_all_text(window, cx));
    assert_eq!(text(&canvas, "n", cx), "A note.");
    canvas.update(cx, |canvas, cx| canvas.show_version("a", 1, cx));
    cx.run_until_parked();
    assert!(text(&canvas, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn the_list_of_versions_takes_the_place_of_an_open_note(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update(cx, |canvas, cx| canvas.keep_answer("a", "All rabbits can dig well.", cx));
    cx.run_until_parked();
    edit_docked_note(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_versions(canvas.index_of("a").unwrap(), window, cx));
    cx.run_until_parked();
    assert!(canvas.update_in(cx, |canvas, window, cx| canvas.note.is_none() && canvas.is_choosing_version(window, cx)));
    assert!(text(&canvas, "n", cx).contains("A long new thought"));
}

#[gpui::test]
fn a_question_grows_with_its_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of("b").unwrap());
    // How large the letters of a question are, as a share of those of the answer.
    let share = |question: &crate::text::layout::TextLayout, answer: &crate::text::layout::TextLayout| question.spans[0].size / answer.spans[0].size;
    let shares = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| {
        let live = canvas.cards[card].live();
        (share(live.question.as_ref().unwrap(), &live.layout), live.layout.spans[0].size)
    });
    let (usual, small) = shares(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        // Twice, before the first size is laid out.
        canvas.set_text_size(card, 1.2, cx);
        canvas.set_text_size(card, 1.5, cx);
        canvas.resize(card, (500., 400.), window);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 1.5));
    // The words stay as large and as high while they are changed.
    let height = canvas.read_with(cx, |canvas, _| canvas.cards[card].question.as_ref().unwrap().height);
    canvas.update_in(cx, |canvas, window, cx| canvas.edit_question(card, window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!((canvas.cards[card].question_height().unwrap() - height).abs() < 1., "{:?} {height}", canvas.cards[card].question_height()));
    cx.simulate_keystrokes("escape");
    // A window has a size of its own, and so does a book that is opened again.
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.set_pinned(card, true, window, cx);
        canvas.set_text_size(card, 2., cx);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 2.));
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.set_pinned(card, false, window, cx);
        let book = canvas.book.clone().unwrap();
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(shares(cx), (usual, small * 1.5));
    // So does the line above the document in the reader.
    let strip = |scale: f64, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.open_in_reader("b", window, cx);
            canvas.set_text_size(card, scale, cx);
        });
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| {
            let pane = &canvas.reader.panes[canvas.reader.index_of("b").unwrap()];
            share(pane.strip.as_ref().unwrap(), &pane.layout)
        })
    };
    assert_eq!(strip(1.5, cx), strip(1., cx));
}

#[gpui::test]
fn the_line_at_the_top_stays_when_the_question_above_it_gets_taller(cx: &mut TestAppContext) {
    let mut book = tree();
    let words: String = (0..60).map(|line| format!("Line {line} about rabbits.\n\n")).collect();
    book.edit_answer("b", &words, "2");
    let mut origin = book.node("b").unwrap().origin.clone();
    origin["question"] = "Why do rabbits dig so many holes in the ground? ".repeat(6).into();
    book.set_origin("b", origin);
    let (canvas, cx) = open_book(book, cx);
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of("b").unwrap());
    // The line of the answer that stands at the upper edge of the card, or of the pane in the reader.
    let on_card = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[card];
        let (_, y) = card.text_origin();
        card.layout.place_at(card.body().y - y).0
    });
    let in_reader = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| {
        let pane = canvas.reader.index_of("b").unwrap();
        let view = canvas.pane_view(pane);
        canvas.reader.panes[pane].layout.place_at(f32::from(view.clip.top() - view.origin.y) + 60.).0
    });
    canvas.update(cx, |canvas, _| canvas.cards[card].scroll_by(700.));
    let before = on_card(cx);
    canvas.update_in(cx, |canvas, window, _| canvas.resize(card, (260., 400.), window));
    assert_eq!(on_card(cx), before, "in a narrower card");
    canvas.update(cx, |canvas, cx| canvas.set_text_size(card, 1.6, cx));
    cx.run_until_parked();
    assert_eq!(on_card(cx), before, "in larger letters");
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("b", window, cx));
    cx.run_until_parked();
    canvas.update(cx, |canvas, _| {
        let pane = canvas.reader.index_of("b").unwrap();
        canvas.reader.panes[pane].scroll = 900.;
    });
    let before = in_reader(cx);
    canvas.update(cx, |canvas, cx| canvas.set_text_size(card, 1., cx));
    cx.run_until_parked();
    assert_eq!(in_reader(cx), before, "in the reader");
}

#[gpui::test]
fn a_document_that_an_agent_added_is_changed_like_an_answer(cx: &mut TestAppContext) {
    let mut book = tree();
    book.create(New { id: "added".into(), markdown: "What the studies say.\n\nThey agree.".into(), title: Some("Studies".into()), position: (0., 900.), is_by_agent: true, ..Default::default() }, "1").unwrap();
    let (canvas, cx) = open_book(book, cx);
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of("added").unwrap());
    canvas.update(cx, |canvas, cx| canvas.show_all(true, cx));
    cx.run_until_parked();
    let words = canvas.read_with(cx, |canvas, _| {
        let (x, y) = canvas.cards[card].text_origin();
        canvas.place(x + 20., y + 8.)
    });
    // The first click selects the card and the second one opens its words.
    click(words, 1, cx);
    click(words, 2, cx);
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on("added")));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("They do not agree.");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.book.as_ref().unwrap().node("added").unwrap().markdown, "They do not agree.");
        assert_eq!(canvas.cards[card].document.text, "They do not agree.");
    });
}

#[gpui::test]
fn a_double_click_in_the_document_a_book_is_about_selects_a_word(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update(cx, |canvas, cx| canvas.show_all(true, cx));
    cx.run_until_parked();
    let (words, root) = canvas.read_with(cx, |canvas, _| {
        let (x, y) = canvas.cards[0].text_origin();
        (canvas.place(x + 20., y + 8.), canvas.cards[0].id.clone())
    });
    click(words, 1, cx);
    click(words, 2, cx);
    canvas.read_with(cx, |canvas, _| {
        let selection = canvas.selection.as_ref().expect("a word to ask about");
        assert_eq!((&canvas.cards[0].document.text[selection.range.clone()], canvas.writing.is_none()), ("Imported", true));
    });
    // The keyboard still opens its words.
    cx.simulate_keystrokes("escape cmd-shift-e");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on(&root)));
}

#[gpui::test]
fn a_double_click_puts_the_caret_where_it_was(cx: &mut TestAppContext) {
    let words: String = (0..60).map(|line| format!("Line {line} about **rabbits** that dig.\n\n")).collect();
    let mut book = tree();
    book.edit_answer("b", &words, "2");
    book.create(New { id: "note".into(), markdown: words.clone(), is_note: true, position: (0., 900.), size: Some((420., 400.)), ..Default::default() }, "1").unwrap();
    let (canvas, cx) = open_book(book, cx);
    canvas.update(cx, |canvas, cx| canvas.show_all(true, cx));
    cx.run_until_parked();
    for id in ["b", "note"] {
        let card = canvas.read_with(cx, |canvas, _| canvas.index_of(id).unwrap());
        canvas.update(cx, |canvas, _| canvas.cards[card].scroll_by(700.));
        // The upper left corner of a letter of the word in bold.
        let at = canvas.read_with(cx, |canvas, _| {
            let shown = &canvas.cards[card];
            let place = shown.document.text.find("Line 25").unwrap() + "Line 25 about rab".len();
            let (left, top) = shown.text_origin();
            let (x, y, _, h) = shown.layout.area(&(place..place + 1)).unwrap();
            canvas.place(left + x + 0.5, top + y + h / 2.)
        });
        click(at, 1, cx);
        click(at, 2, cx);
        assert!(canvas.read_with(cx, |canvas, _| canvas.is_writing_on(id)));
        cx.simulate_input("X");
        // The keyboard of a test types a line break with Enter, which macOS does not do here.
        let save = cx.debug_bounds("Save").unwrap().center();
        cx.simulate_click(save, Modifiers::none());
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| {
            let text = &canvas.book.as_ref().unwrap().node(id).unwrap().markdown;
            assert!(text.contains("Line 25 about **rabXbits** that dig."), "{id}: {:?}", text.find('X').map(|at| &text[at.saturating_sub(30)..]));
        });
    }
    // The question has its own words.
    let at = canvas.read_with(cx, |canvas, _| {
        let shown = &canvas.cards[canvas.index_of("a").unwrap()];
        let question = shown.question.as_ref().unwrap();
        let (left, top) = shown.question_origin();
        let (x, y, _, h) = question.area(&("“Wh".len().."“Wha".len())).unwrap();
        (canvas.place(left + x + 0.5, top + y + h / 2.), question.document.text.clone())
    });
    click(at.0, 1, cx);
    click(at.0, 2, cx);
    cx.simulate_input("X");
    let draft = canvas.read_with(cx, |canvas, cx| canvas.writing_in().unwrap().read(cx).draft(cx));
    assert_eq!(draft.find('X'), Some(2), "{draft:?} for {:?}", at.1);
}
