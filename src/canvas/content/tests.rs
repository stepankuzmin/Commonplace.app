//! Quizzes, code and pictures in a window that exists only in memory. Nothing is drawn there, so the test brings the drawing.

use super::*;
use crate::book::Book;
use serde_json::json;
use crate::{
    canvas::{card::read_cards, tests::open},
    drawing::{Drawing, Letters},
    book::{json_canvas, loads::digest},
    text::{
        figure::{Measure, Piece},
        markdown,
    },
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};

/// Shows one card with this text, at its own size in the corner of the window.
fn show<'a>(markdown: &str, cx: &'a mut TestAppContext) -> (Entity<Canvas>, &'a mut VisualTestContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let mut book = Book::new("Content", markdown, None);
        book.set_view_state(&json!({ "view": { "x": 0, "y": 80, "scale": 1 }, "mode": "canvas", "node_id": book.root_id }));
        let cards = read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas, cx)
}

fn center(area: Bounds<Pixels>) -> Point<Pixels> {
    area.center()
}

#[gpui::test]
fn an_answer_to_a_quiz_shows_the_right_one_and_can_be_taken_back(cx: &mut TestAppContext) {
    let (canvas, cx) = show("```check id=quiz\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1}\n```", cx);
    let options = |cx: &mut VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.options(0));
    let press = |index: usize, cx: &mut VisualTestContext| {
        let place = center(options(cx)[index].3);
        cx.simulate_mouse_move(place, None, Modifiers::default());
        cx.simulate_click(place, Modifiers::default());
        cx.run_until_parked();
    };
    assert_eq!(options(cx).iter().map(|option| option.2.as_str()).collect::<Vec<_>>(), ["no", "yes", "Try again"]);
    press(0, cx);
    assert_eq!(options(cx).iter().map(|option| option.2.as_str()).collect::<Vec<_>>(), ["Try again"]);
    press(0, cx);
    assert_eq!(options(cx).len(), 3);
    let state = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[0].extension("learn")["quiz"].clone());
    assert_eq!(state, json!({ "attempts": 1, "last": { "option": 0, "correct": false }, "revealed": false }));
}

#[gpui::test]
fn the_button_over_code_copies_it(cx: &mut TestAppContext) {
    let (canvas, cx) = show("text\n\n```\none\n  two\n```", cx);
    let place = canvas.read_with(cx, |canvas, _| {
        let view = canvas.text_view(0);
        let wide = &view.layout.wides[0];
        view.place(wide.x + wide.width - 20., wide.y + 20., 0., 0.).origin
    });
    cx.simulate_mouse_move(place, None, Modifiers::default());
    cx.simulate_click(place, Modifiers::default());
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "one\n  two");
}

#[gpui::test]
fn formulas_that_cannot_be_drawn_show_their_source_and_are_not_tried_again(cx: &mut TestAppContext) {
    let (canvas, cx) = show("so $x^2$ is\n\n$$y$$", cx);
    canvas.update(cx, |canvas, cx| {
        for placed in canvas.cards[0].layout.figures.clone() {
            canvas.bring_drawing(0, placed.figure, placed.key, None, cx);
        }
    });
    // This ends only when nothing is laid out or drawn any more.
    cx.run_until_parked();
    let layout = canvas.read_with(cx, |canvas, _| canvas.cards[0].layout.clone());
    assert_eq!(layout.insets.iter().map(|inset| inset.layout.document.text.as_str()).collect::<Vec<_>>(), ["x^2", "y"]);
}

#[gpui::test]
fn words_in_a_diagram_can_be_asked_about(cx: &mut TestAppContext) {
    let (canvas, cx) = show("```mermaid id=dia1\ngraph LR\n```", cx);
    let word = |at: usize, x: f32| (at..at + 1, [x, 10., 10., 20.]);
    canvas.update(cx, |canvas, cx| {
        let drawing = Drawing {
            pdf: Default::default(),
            measure: Measure { pieces: vec![Piece { width: 100., above: 50., below: 0. }], has_tag: false },
            areas: vec![[0., 0., 100., 50.]],
            margin: 0.,
            letters: Letters { text: "A to B".into(), boxes: vec![word(0, 10.), word(2, 40.), word(3, 50.), word(5, 80.)] },
            links: vec![],
            is_loading: false,
        };
        let placed = canvas.cards[0].layout.figures[0];
        canvas.bring_drawing(0, placed.figure, placed.key, Some(drawing), cx);
    });
    cx.run_until_parked();
    let at = |x: f32, cx: &mut VisualTestContext| {
        canvas.read_with(cx, |canvas, _| {
            let view = canvas.text_view(0);
            let placed = view.layout.figures[0];
            assert!(!placed.is_unknown && (placed.h / placed.w - 0.5).abs() < 0.01, "the box has the shape of the drawing");
            view.place(placed.x + placed.w * x / 100., placed.y + placed.h * 0.4, 0., 0.).origin
        })
    };
    let (from, to) = (at(44., cx), at(86., cx));
    let head = canvas.read_with(cx, |canvas, _| canvas.place(canvas.cards[0].x + 200., canvas.cards[0].y + 15.));
    cx.simulate_click(head, Modifiers::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.simulate_input("Why");
    cx.simulate_keystrokes("cmd-enter");
    let origin = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[1].origin.clone());
    assert_eq!((&origin["anchor"], &origin["question"]), (&json!({ "block": { "block_id": "dia1", "selected_text": "to B" } }), &json!("Why")));
}

#[test]
fn a_quiz_keeps_its_answers_and_never_changes_the_text() {
    let mut book = Book::new("quiz", "```check id=test1\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1,\"explanation\":\"Because.\"}\n```\nafter", None);
    let id = book.root_id.clone();
    let state = |book: &Book| {
        let document = markdown::parse_node(book.node(&id).unwrap());
        assert_eq!(document.text, "after");
        let Kind::Check { state, .. } = document.blocks[0].kind.clone() else { panic!("the block is a quiz") };
        state
    };
    book.choose(&id, "test1", Some(0), 1);
    let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
    assert_eq!(state(&book), json!({ "attempts": 1, "last": { "option": 0, "correct": false }, "revealed": true }));
    book.choose(&id, "test1", None, 1);
    book.choose(&id, "test1", None, 1);
    assert_eq!((&state(&book)["last"]["correct"], &state(&book)["revealed"]), (&json!(false), &json!(false)));
    book.choose(&id, "test1", Some(1), 1);
    assert_eq!(state(&book), json!({ "attempts": 2, "last": { "option": 1, "correct": true }, "revealed": true }));
}

#[gpui::test]
fn a_drawing_that_arrives_above_the_window_does_not_move_the_text(cx: &mut TestAppContext) {
    let (canvas, cx) = show(&format!("```mermaid id=dia1\ngraph LR\n```\n\n{}", "A paragraph of the text.\n\n".repeat(60)), cx);
    let line = |canvas: &Canvas| {
        let card = &canvas.cards[0];
        let line = &card.layout.lines[20];
        (line.range.clone(), card.text_origin().1 + line.y)
    };
    let before = canvas.update(cx, |canvas, cx| {
        canvas.cards[0].scroll_by(500.);
        let placed = canvas.cards[0].layout.figures[0];
        let measure = Measure { pieces: vec![Piece { width: 100., above: 90., below: 0. }], has_tag: false };
        let drawing = Drawing { pdf: Default::default(), measure, areas: vec![[0., 0., 100., 90.]], margin: 0., letters: Letters::default(), links: vec![], is_loading: false };
        let before = line(canvas);
        canvas.bring_drawing(0, placed.figure, placed.key, Some(drawing), cx);
        before
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.cards[0].layout.figures[0].h > 300., "the drawing is higher than the place that was kept for it");
        let after = line(canvas);
        assert!(before.0 == after.0 && (before.1 - after.1).abs() < 0.5, "{before:?} {after:?}");
    });
}

#[gpui::test]
fn the_keyboard_is_on_the_first_option_of_a_quiz_that_starts_again(cx: &mut TestAppContext) {
    let (canvas, cx) = show("```check id=quiz\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1}\n```", cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let id = canvas.current.clone();
        canvas.open_in_reader(&id, window, cx);
        canvas.reader.flight = None;
        canvas.choose_option(0, 0, Some(1), cx);
    });
    cx.run_until_parked();
    canvas.update(cx, |canvas, cx| canvas.choose_option(0, 0, None, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, _| assert!(canvas.content.first_option.as_ref().unwrap().2.is_focused(window)));
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    let state = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[0].extension("learn")["quiz"].clone());
    assert_eq!(state["last"], json!({ "option": 0, "correct": false }));
}

#[gpui::test]
fn a_link_with_a_title_shows_it_under_the_pointer(cx: &mut TestAppContext) {
    let (canvas, cx) = show("Read [this page](https://example.com \"What it is\").", cx);
    let place = canvas.read_with(cx, |canvas, _| center(canvas.text_view(0).passage(&(5..14)).unwrap()));
    cx.simulate_mouse_move(place, None, gpui::Modifiers::default());
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.content.titled.as_ref().map(|(card, _, title)| (*card, title.as_ref())), Some((0, "What it is"))));
    cx.simulate_mouse_move(gpui::point(px(5.), px(5.)), None, gpui::Modifiers::default());
    canvas.read_with(cx, |canvas, _| assert!(canvas.content.titled.is_none()));
}

#[test]
fn a_saved_picture_of_a_region_stands_above_the_text_and_changes_no_places() {
    use crate::book::{Ask, Book};
    let mut book = Book::new("Root", "text", None);
    let root = book.root_id.clone();
    book.ask(Ask { node_id: "a".into(), parent_id: Some(root), question: "What?".into(), crop: Some("crop.png".into()), ..Default::default() }, "now").unwrap();
    book.answer("a", None, Some("# Title\n\nWords"), None);
    let node = book.node("a").unwrap();
    let (document, plain) = (markdown::parse_node(node), markdown::parse(&node.markdown));
    assert_eq!((&document.text, &document.runs), (&plain.text, &plain.runs));
    assert!(matches!(&document.figures[0].kind, figure::Kind::Image { address, origin: figure::Origin::Region, .. } if address == "asset:crop.png"));
    assert_eq!(document.titles[0].1, "Open selected PDF region");
}

const CAT: &str = "https://127.0.0.1:9/cat.png";

/// What the loader and the web view were asked for, and what of it may load pictures from the web.
fn asked(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<(String, bool)> {
    canvas.read_with(cx, |canvas, _| canvas.content.pictures.asked.clone())
}

fn has_banner(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> bool {
    canvas.read_with(cx, |canvas, _| canvas.load_button(0).is_some())
}

#[gpui::test]
fn pictures_from_the_web_load_after_the_click_and_the_click_is_remembered(cx: &mut TestAppContext) {
    let page = format!("<img src=\"{CAT}\">");
    let (canvas, cx) = show(&format!("Words ![a cat]({CAT}) and more.\n\n```show id=page\n{page}\n```"), cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.current.clone());
    // On its card, at another zoom, in a window of its own and in the reader.
    canvas.update(cx, |canvas, cx| {
        canvas.camera.scale = 1.7;
        canvas.zoomed_at = None;
        cx.notify();
    });
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.camera.scale = 1.;
        canvas.set_pinned(0, true, window, cx);
    });
    cx.run_until_parked();
    assert!(has_banner(&canvas, cx), "the pinned window has a banner");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.set_pinned(0, false, window, cx);
        canvas.open_in_reader(&id, window, cx);
        // While the reader opens, the button moves away from a click.
        canvas.reader.flight = None;
    });
    cx.run_until_parked();
    let before = asked(&canvas, cx);
    assert!(has_banner(&canvas, cx) && !before.is_empty() && before.iter().all(|(picture, is_open)| *picture == digest(&page) && !is_open), "{before:?}");
    // The banner is no part of the text, so passages keep their places.
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.cards[0].document.text.clone()), "Words  and more.");

    let place = canvas.read_with(cx, |canvas, _| canvas.load_button(0).unwrap().center());
    cx.simulate_mouse_move(place, None, Modifiers::default());
    cx.simulate_click(place, Modifiers::default());
    cx.run_until_parked();
    let after = asked(&canvas, cx).split_off(before.len());
    assert!(!has_banner(&canvas, cx) && after.contains(&(CAT.to_string(), true)) && after.contains(&(before[0].0.clone(), true)), "{after:?}");

    // The app starts again.
    let again = canvas.update(cx, |canvas, _| {
        let book = canvas.book.clone().unwrap();
        canvas.store.save(&book, &book.updated_at).unwrap();
        canvas.saver.flush();
        canvas.store.load(&book.id).unwrap().unwrap()
    });
    assert_eq!(markdown::parse_node(again.node(&id).unwrap()).blocked().count(), 0);
}

#[gpui::test]
fn a_new_address_in_a_changed_answer_waits_again(cx: &mut TestAppContext) {
    let (canvas, cx) = show(&format!("![a cat]({CAT})"), cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.current.clone());
    let change = |text: &str, cx: &mut VisualTestContext| {
        canvas.update(cx, |canvas, cx| {
            // As a part of an answer that arrives.
            canvas.book.as_mut().unwrap().progress(&id, text, None);
            canvas.lay_out_soon(&id, cx);
        });
        cx.run_until_parked();
    };
    canvas.update(cx, |canvas, cx| canvas.load_pictures(0, cx));
    cx.run_until_parked();
    change(&format!("Another text. ![a cat]({CAT})"), cx);
    assert!(!has_banner(&canvas, cx));
    change(&format!("![a cat]({CAT}) ![a dog](https://127.0.0.1:9/dog.png?said=secret)"), cx);
    assert!(has_banner(&canvas, cx));
    assert!(asked(&canvas, cx).iter().all(|(picture, _)| picture == CAT));
}

#[gpui::test]
fn the_keyboard_reaches_the_button_that_loads_pictures(cx: &mut TestAppContext) {
    let (canvas, cx) = show(&format!("![a cat]({CAT})"), cx);
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    // The card, its three buttons, and then the button above the text.
    cx.simulate_keystrokes("ctrl-tab ctrl-tab ctrl-tab ctrl-tab ctrl-tab enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert!(!has_banner(&canvas, cx));
}
