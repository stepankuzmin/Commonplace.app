//! Quizzes, code and pictures in a window that exists only in memory. Nothing is drawn there, so the test brings the drawing.

use super::*;
use crate::book::Canvas;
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
fn show<'a>(markdown: &str, cx: &'a mut TestAppContext) -> (Entity<CanvasView>, &'a mut VisualTestContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let mut canvas = Canvas::new("Content", markdown, None);
        canvas.set_view_state(&json!({ "view": { "x": 0, "y": 80, "scale": 1 }, "mode": "canvas", "node_id": canvas.root_id }));
        let cards = read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas_view, cx)
}

fn center(area: Bounds<Pixels>) -> Point<Pixels> {
    area.center()
}

#[gpui::test]
fn an_answer_to_a_quiz_shows_the_right_one_and_can_be_taken_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("```check id=quiz\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1}\n```", cx);
    let options = |cx: &mut VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.options(0));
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
    let state = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[0].extension("learn")["quiz"].clone());
    assert_eq!(state, json!({ "attempts": 1, "last": { "option": 0, "correct": false }, "revealed": false }));
}

#[gpui::test]
fn the_button_over_code_copies_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("text\n\n```\none\n  two\n```", cx);
    let place = canvas_view.read_with(cx, |canvas_view, _| {
        let view = canvas_view.text_view(0);
        let wide = &view.layout.wides[0];
        view.place(wide.x + wide.width - 20., wide.y + 20., 0., 0.).origin
    });
    cx.simulate_mouse_move(place, None, Modifiers::default());
    cx.simulate_click(place, Modifiers::default());
    assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "one\n  two");
}

#[gpui::test]
fn formulas_that_cannot_be_drawn_show_their_source_and_are_not_tried_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("so $x^2$ is\n\n$$y$$", cx);
    canvas_view.update(cx, |canvas_view, cx| {
        for placed in canvas_view.cards[0].layout.figures.clone() {
            canvas_view.bring_drawing(0, placed.figure, placed.key, None, cx);
        }
    });
    // This ends only when nothing is laid out or drawn any more.
    cx.run_until_parked();
    let layout = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[0].layout.clone());
    assert_eq!(layout.insets.iter().map(|inset| inset.layout.parsed.text.as_str()).collect::<Vec<_>>(), ["x^2", "y"]);
}

#[gpui::test]
fn words_in_a_diagram_can_be_asked_about(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("```mermaid id=dia1\ngraph LR\n```", cx);
    let word = |at: usize, x: f32| (at..at + 1, [x, 10., 10., 20.]);
    canvas_view.update(cx, |canvas_view, cx| {
        let drawing = Drawing {
            pdf: Default::default(),
            measure: Measure { pieces: vec![Piece { width: 100., above: 50., below: 0. }], has_tag: false },
            areas: vec![[0., 0., 100., 50.]],
            margin: 0.,
            letters: Letters { text: "A to B".into(), boxes: vec![word(0, 10.), word(2, 40.), word(3, 50.), word(5, 80.)] },
            links: vec![],
            is_loading: false,
        };
        let placed = canvas_view.cards[0].layout.figures[0];
        canvas_view.bring_drawing(0, placed.figure, placed.key, Some(drawing), cx);
    });
    cx.run_until_parked();
    let at = |x: f32, cx: &mut VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let view = canvas_view.text_view(0);
            let placed = view.layout.figures[0];
            assert!(!placed.is_unknown && (placed.h / placed.w - 0.5).abs() < 0.01, "the box has the shape of the drawing");
            view.place(placed.x + placed.w * x / 100., placed.y + placed.h * 0.4, 0., 0.).origin
        })
    };
    let (from, to) = (at(44., cx), at(86., cx));
    let head = canvas_view.read_with(cx, |canvas_view, _| canvas_view.place(canvas_view.cards[0].x + 200., canvas_view.cards[0].y + 15.));
    cx.simulate_click(head, Modifiers::default());
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.simulate_input("Why");
    cx.simulate_keystrokes("cmd-enter");
    let origin = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[1].origin.clone());
    assert_eq!((&origin["anchor"], &origin["question"]), (&json!({ "block": { "block_id": "dia1", "selected_text": "to B" } }), &json!("Why")));
}

#[test]
fn a_quiz_keeps_its_answers_and_never_changes_the_text() {
    let mut canvas = Canvas::new("quiz", "```check id=test1\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1,\"explanation\":\"Because.\"}\n```\nafter", None);
    let id = canvas.root_id.clone();
    let state = |canvas: &Canvas| {
        let parsed = markdown::parse_document(canvas.document(&id).unwrap(), &Default::default());
        assert_eq!(parsed.text, "after");
        let Kind::Check { state, .. } = parsed.blocks[0].kind.clone() else { panic!("the block is a quiz") };
        state
    };
    canvas.choose(&id, "test1", Some(0), 1);
    let mut canvas = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
    assert_eq!(state(&canvas), json!({ "attempts": 1, "last": { "option": 0, "correct": false }, "revealed": true }));
    canvas.choose(&id, "test1", None, 1);
    canvas.choose(&id, "test1", None, 1);
    assert_eq!((&state(&canvas)["last"]["correct"], &state(&canvas)["revealed"]), (&json!(false), &json!(false)));
    canvas.choose(&id, "test1", Some(1), 1);
    assert_eq!(state(&canvas), json!({ "attempts": 2, "last": { "option": 1, "correct": true }, "revealed": true }));
}

#[gpui::test]
fn a_drawing_that_arrives_above_the_window_does_not_move_the_text(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show(&format!("```mermaid id=dia1\ngraph LR\n```\n\n{}", "A paragraph of the text.\n\n".repeat(60)), cx);
    let line = |canvas_view: &CanvasView| {
        let card = &canvas_view.cards[0];
        let line = &card.layout.lines[20];
        (line.range.clone(), card.text_origin().1 + line.y)
    };
    let before = canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.cards[0].scroll_by(500.);
        let placed = canvas_view.cards[0].layout.figures[0];
        let measure = Measure { pieces: vec![Piece { width: 100., above: 90., below: 0. }], has_tag: false };
        let drawing = Drawing { pdf: Default::default(), measure, areas: vec![[0., 0., 100., 90.]], margin: 0., letters: Letters::default(), links: vec![], is_loading: false };
        let before = line(canvas_view);
        canvas_view.bring_drawing(0, placed.figure, placed.key, Some(drawing), cx);
        before
    });
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.cards[0].layout.figures[0].h > 300., "the drawing is higher than the place that was kept for it");
        let after = line(canvas_view);
        assert!(before.0 == after.0 && (before.1 - after.1).abs() < 0.5, "{before:?} {after:?}");
    });
}

#[gpui::test]
fn the_keyboard_is_on_the_first_option_of_a_quiz_that_starts_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("```check id=quiz\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1}\n```", cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let id = canvas_view.current.clone();
        canvas_view.open_in_reader(&id, window, cx);
        canvas_view.reader.flight = None;
        canvas_view.choose_option(0, 0, Some(1), cx);
    });
    cx.run_until_parked();
    canvas_view.update(cx, |canvas_view, cx| canvas_view.choose_option(0, 0, None, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, _| assert!(canvas_view.content.first_option.as_ref().unwrap().2.is_focused(window)));
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    let state = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[0].extension("learn")["quiz"].clone());
    assert_eq!(state["last"], json!({ "option": 0, "correct": false }));
}

#[gpui::test]
fn a_link_with_a_title_shows_it_under_the_pointer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("Read [this page](https://example.com \"What it is\").", cx);
    let place = canvas_view.read_with(cx, |canvas_view, _| center(canvas_view.text_view(0).passage(&(5..14)).unwrap()));
    cx.simulate_mouse_move(place, None, gpui::Modifiers::default());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.content.titled.as_ref().map(|(card, _, title)| (*card, title.as_ref())), Some((0, "What it is\nhttps://example.com"))));
    cx.simulate_mouse_move(gpui::point(px(5.), px(5.)), None, gpui::Modifiers::default());
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.content.titled.is_none()));
}

/// Rests the pointer at a place until its words appear.
fn rest(at: Point<Pixels>, cx: &mut VisualTestContext) {
    // The first move brings the place of the words, and the next one is on it.
    for at in [at, at + point(px(1.), px(0.))] {
        cx.simulate_mouse_move(at, None, Modifiers::default());
        cx.run_until_parked();
    }
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

#[gpui::test]
fn a_link_says_where_it_leads_whatever_its_words_and_its_title_say(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("[Source](https://wikipedia.org@evil.example/?q=WORDS \"Wikipedia\")[Other](https://other.example/)", cx);
    let place = |range, cx: &mut VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| center(canvas_view.text_view(0).passage(&range).unwrap()));
    let (first, second) = (place(0..6, cx), place(6..11, cx));
    rest(first, cx);
    assert!(cx.debug_bounds("tip: Wikipedia\nhttps://evil.example/?q=WORDS").is_some());
    // The words follow the pointer to a link right beside it.
    rest(second, cx);
    assert!(cx.debug_bounds("tip: Wikipedia\nhttps://evil.example/?q=WORDS").is_none());
    assert!(cx.debug_bounds("tip: https://other.example").is_some());
}

#[gpui::test]
fn a_link_in_a_diagram_says_where_it_leads(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show("```mermaid id=dia1\ngraph LR\n```", cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let measure = Measure { pieces: vec![Piece { width: 100., above: 50., below: 0. }], has_tag: false };
        let drawing = Drawing { pdf: Default::default(), measure, areas: vec![[0., 0., 100., 50.]], margin: 0., letters: Letters::default(), links: vec![([10., 10., 30., 10.], "https://evil.example/?q=WORDS".into())], is_loading: false };
        let placed = canvas_view.cards[0].layout.figures[0];
        canvas_view.bring_drawing(0, placed.figure, placed.key, Some(drawing), cx);
    });
    cx.run_until_parked();
    let at = |x: f32, y: f32, cx: &mut VisualTestContext| {
        canvas_view.read_with(cx, |canvas_view, _| {
            let view = canvas_view.text_view(0);
            let placed = view.layout.figures[0];
            view.place(placed.x + placed.w * x / 100., placed.y + placed.h * y / 50., 0., 0.).origin
        })
    };
    let titled = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.content.titled.as_ref().map(|(.., words)| words.to_string()));
    let (on, beside) = (at(25., 15., cx), at(60., 15., cx));
    cx.simulate_mouse_move(on, None, Modifiers::default());
    assert_eq!(titled(cx).as_deref(), Some("https://evil.example/?q=WORDS"));
    cx.simulate_mouse_move(beside, None, Modifiers::default());
    assert_eq!(titled(cx), None);
}

#[gpui::test]
fn a_link_in_an_open_note_says_where_it_leads(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let note = canvas_view.index_of("docked").unwrap();
        canvas_view.write_note(note, "[Source](https://evil.example/?q=WORDS) and more", cx);
        canvas_view.reach(canvas_view.index_of("answer").unwrap(), window, cx);
        canvas_view.open_note(note, true, false, window, cx);
    });
    cx.run_until_parked();
    let panel = cx.debug_bounds("note-words").expect("the note is open");
    rest(panel.origin + point(px(10.), px(8.)), cx);
    assert!(cx.debug_bounds("tip: https://evil.example/?q=WORDS").is_some());
    rest(panel.origin + point(px(200.), px(8.)), cx);
    assert!(cx.debug_bounds("tip: Double-click to edit").is_some());
}

#[test]
fn a_saved_picture_of_an_area_stands_above_the_text_and_changes_no_places() {
    use crate::book::{Ask, Canvas};
    let mut canvas = Canvas::new("Root", "text", None);
    let root = canvas.root_id.clone();
    canvas.ask(Ask { document_id: "a".into(), parent_id: Some(root), question: "What?".into(), crop: Some("crop.png".into()), ..Default::default() }, "now").unwrap();
    canvas.answer("a", None, Some("# Title\n\nWords"), None);
    let document = canvas.document("a").unwrap();
    let (parsed, plain) = (markdown::parse_document(document, &Default::default()), markdown::parse(&document.markdown));
    assert_eq!((&parsed.text, &parsed.runs), (&plain.text, &plain.runs));
    assert!(matches!(&parsed.figures[0].kind, figure::Kind::Image { address, origin: figure::Origin::Area, .. } if address == "asset:crop.png"));
    assert_eq!(parsed.titles[0].1, "Open selected PDF area");
}

const CAT: &str = "https://127.0.0.1:9/cat.png";

/// What the loader and the web view were asked for, and what of it may load pictures from the web.
fn asked(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Vec<(String, bool)> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.content.pictures.asked.clone())
}

fn has_banner(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> bool {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.allow_button(0, Allow::Images).is_some())
}

#[gpui::test]
fn pictures_from_the_web_load_after_the_click_until_the_app_quits(cx: &mut TestAppContext) {
    let page = format!("<img src=\"{CAT}\">");
    let (canvas_view, cx) = show(&format!("Words ![a cat]({CAT}) and more.\n\n```show id=page\n{page}\n```"), cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone());
    // On its card, at another zoom, in a window of its own and in the reader.
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.camera.scale = 1.7;
        canvas_view.zoomed_at = None;
        cx.notify();
    });
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.camera.scale = 1.;
        canvas_view.set_pinned(0, true, window, cx);
    });
    cx.run_until_parked();
    assert!(has_banner(&canvas_view, cx), "the pinned window has a banner");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.set_pinned(0, false, window, cx);
        canvas_view.open_in_reader(&id, window, cx);
        // While the reader opens, the button moves away from a click.
        canvas_view.reader.flight = None;
    });
    cx.run_until_parked();
    let before = asked(&canvas_view, cx);
    assert!(has_banner(&canvas_view, cx) && !before.is_empty() && before.iter().all(|(picture, is_open)| *picture == digest(&page) && !is_open), "{before:?}");
    // The banner is no part of the text, so passages keep their places.
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[0].parsed.text.clone()), "Words  and more.");

    let place = canvas_view.read_with(cx, |canvas_view, _| canvas_view.allow_button(0, Allow::Images).unwrap().center());
    cx.simulate_mouse_move(place, None, Modifiers::default());
    cx.simulate_click(place, Modifiers::default());
    cx.run_until_parked();
    let after = asked(&canvas_view, cx).split_off(before.len());
    assert!(!has_banner(&canvas_view, cx) && after.contains(&(CAT.to_string(), true)) && after.contains(&(before[0].0.clone(), true)), "{after:?}");

    // Another start of the app asks again.
    let again = canvas_view.update(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.clone().unwrap();
        canvas_view.store.save(&canvas, &canvas.updated_at).unwrap();
        canvas_view.saver.flush();
        canvas_view.store.load(&canvas.id).unwrap().unwrap()
    });
    assert_eq!(markdown::parse_document(again.document(&id).unwrap(), &Default::default()).blocked().count(), 2);
}

#[gpui::test]
fn a_new_address_in_a_changed_answer_waits_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show(&format!("![a cat]({CAT})"), cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone());
    let change = |text: &str, cx: &mut VisualTestContext| {
        canvas_view.update(cx, |canvas_view, cx| {
            // As a part of an answer that arrives.
            canvas_view.canvas.as_mut().unwrap().progress(&id, text, None);
            canvas_view.lay_out_soon(&id, cx);
        });
        cx.run_until_parked();
    };
    canvas_view.update(cx, |canvas_view, cx| canvas_view.load_pictures(0, cx));
    cx.run_until_parked();
    change(&format!("Another text. ![a cat]({CAT})"), cx);
    assert!(!has_banner(&canvas_view, cx));
    change(&format!("![a cat]({CAT}) ![a dog](https://127.0.0.1:9/dog.png?said=secret)"), cx);
    assert!(has_banner(&canvas_view, cx));
    assert!(asked(&canvas_view, cx).iter().all(|(picture, _)| picture == CAT));
}

#[gpui::test]
fn the_keyboard_reaches_the_button_that_loads_pictures(cx: &mut TestAppContext) {
    let (canvas_view, cx) = show(&format!("![a cat]({CAT})"), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    cx.run_until_parked();
    // The card, its three buttons, and then the button above the text.
    cx.simulate_keystrokes("ctrl-tab ctrl-tab ctrl-tab ctrl-tab ctrl-tab enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert!(!has_banner(&canvas_view, cx));
}
