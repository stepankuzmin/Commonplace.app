//! The canvas in a window that exists only in memory: what a person does and what is in the document afterwards.

use super::*;
use crate::{hole::New, pictures, settings::questions::Questions, text::markdown::parse};
use gpui::{Entity, ExternalPaths, Modifiers, TestAppContext, VisualTestContext, point};

/// A document with an answer below it, a docked note on the answer and a placed note.
fn example() -> Hole {
    let mut hole = Hole::new("Root", "Rabbits live in warrens and have many rooms.", None);
    let root = hole.root_id.clone();
    let new = |id: &str, parent: &str, is_docked, x| New { id: id.into(), parent_id: Some(parent.into()), markdown: format!("Words of {id}"), is_note: id != "answer", is_docked, position: (x, 0.), ..Default::default() };
    for new in [new("answer", &root, false, 600.), new("docked", "answer", true, 0.), new("placed", &root, false, 1200.)] {
        hole.create(new, "now").unwrap();
    }
    hole.set_view_state(&json!({ "view": { "x": 0, "y": 0, "scale": 1 }, "mode": "canvas", "node_id": "answer" }));
    hole
}

fn open(cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
    let store = Store::at(std::env::temp_dir().join(crate::hole::ids::uuid()));
    cx.update(|cx| {
        cx.set_global(Theme::light());
        cx.set_global(Questions::default());
        gpui_base::init(cx);
        cx.bind_keys(crate::composer::keys());
        cx.bind_keys(keys());
        cx.bind_keys(crate::controls::keys());
        agent::prepare(&store, cx);
    });
    let saver = Saver::new(store.clone(), |_| {});
    let (canvas, cx) = cx.add_window_view(|_, cx| Canvas::new(store, saver, cx));
    canvas.update_in(cx, |canvas, window, cx| {
        window.activate_window();
        let hole = example();
        let cards = card::read_cards(&hole, cx.text_system());
        canvas.show(hole, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas, cx)
}

fn ids(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<String> {
    canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().nodes.keys().skip(1).cloned().collect())
}

#[gpui::test]
fn a_removed_branch_comes_back_where_it_was(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let before = canvas.read_with(cx, |canvas, _| canvas.hole.clone().unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx));
    assert_eq!(ids(&canvas, cx), ["placed"]);
    canvas.read_with(cx, |canvas, _| {
        assert_eq!((canvas.cards.len(), canvas.order.len(), &canvas.children[0]), (2, 2, &vec![1]));
        assert_eq!(canvas.current, before.root_id);
    });
    cx.simulate_keystrokes("cmd-z");
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.hole.as_ref().unwrap().nodes, before.nodes);
        assert_eq!((canvas.cards.len(), &canvas.children[0], &canvas.children[1], canvas.current.as_str()), (4, &vec![1, 3], &vec![2], "answer"));
        assert!(!canvas.order.contains(&2), "a docked note has no card");
    });
}

#[gpui::test]
fn a_removed_branch_is_gone_when_its_message_goes_away(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx));
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(ids(&canvas, cx), ["placed"]);
    assert!(canvas.read_with(cx, |canvas, _| canvas.removal.is_none() && canvas.toasts.is_empty()));
}

#[gpui::test]
fn a_note_is_written_on_the_empty_canvas(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let write = |text: &str, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
        cx.simulate_input(text);
    };
    write("Never", cx);
    cx.simulate_keystrokes("escape");
    assert_eq!(ids(&canvas, cx).len(), 3);
    write("One", cx);
    cx.simulate_keystrokes("enter");
    write("", cx);
    // Pressing elsewhere keeps what was written, and an empty note goes away.
    cx.simulate_click(point(px(20.), px(720.)), Modifiers::default());
    write("Two", cx);
    cx.simulate_click(point(px(20.), px(720.)), Modifiers::default());
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let notes: Vec<_> = canvas.hole.as_ref().unwrap().nodes.values().skip(4).cloned().collect();
        assert_eq!(notes.iter().map(|note| note.markdown.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        assert!(notes[0].is_note() && notes[0].parent_id.is_none() && notes[0].position == (300., 700.));
    });
}

#[gpui::test]
fn a_picture_that_is_dropped_on_a_new_note_is_saved_with_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let file = std::env::temp_dir().join(format!("{}.png", crate::hole::ids::uuid()));
    image::RgbaImage::new(3, 2).save(&file).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    cx.write_to_clipboard(ClipboardItem { entries: vec![gpui::ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone(); 5].into()))] });
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.toasts.iter().any(|toast| toast.says(pictures::TOO_MANY))));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let hole = canvas.hole.as_ref().unwrap();
        let files = crate::hole::assets::references(hole.nodes.values().last().unwrap());
        assert_eq!(files.len(), 4);
        assert!(files.iter().all(|name| canvas.store.asset(&hole.id, name).unwrap().exists()));
    });
    std::fs::remove_file(file).unwrap();
}

#[test]
fn a_double_click_takes_a_word_and_a_triple_click_a_paragraph() {
    let document = parse("One two, three\n\nfour");
    assert_eq!(&document.text[unit_at(&document, 5, 2)], "two");
    assert_eq!(&document.text[unit_at(&document, 5, 3)], "One two, three");
    assert_eq!(unit_at(&document, 5, 1), 5..5);
}

#[test]
fn copied_blocks_are_separated() {
    let document = parse("# Title\n\ntext\n\n- a\n- b");
    assert_eq!(selected_text(&document, &(2..document.text.len())), "tle\n\ntext\n\na\n\nb");
}

#[gpui::test]
fn a_note_beside_its_text_is_changed_and_gets_a_place(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let markdown = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().node("docked").unwrap().markdown.clone());
    canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of("docked").unwrap(), true, true, window, cx));
    cx.simulate_input("!");
    cx.simulate_keystrokes("escape");
    assert_eq!(markdown(&canvas, cx), "Words of docked");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    assert_eq!(markdown(&canvas, cx), "Words of docked!");
    cx.simulate_keystrokes("cmd-enter");
    canvas.read_with(cx, |canvas, _| {
        let index = canvas.index_of("docked").unwrap();
        assert!(!canvas.cards[index].is_docked && canvas.order.contains(&index) && canvas.note.is_none());
        let node = canvas.hole.as_ref().unwrap().node("docked").unwrap();
        assert!(!node.is_docked() && node.position != (0., 0.));
    });
}

#[gpui::test]
fn a_note_is_back_when_its_question_has_no_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let before = canvas.hole.clone().unwrap();
        assert!(canvas.turn_into_question(canvas.index_of("docked").unwrap(), None, window, cx));
        assert!(canvas.hole.as_ref().unwrap().node("docked").unwrap().is_pending);
        let failure = crate::ai::Failure::new(crate::ai::Kind::Network, "No network.");
        canvas.receive("docked", crate::ai::Part::End(Err(failure)), cx);
        assert_eq!(canvas.hole.as_ref().unwrap().nodes, before.nodes);
        assert!(canvas.cards[canvas.index_of("docked").unwrap()].is_docked);
    });
}

#[gpui::test]
fn a_question_is_asked_again_without_the_pictures_that_failed(cx: &mut TestAppContext) {
    use crate::ai::{Failure, Kind, Part};
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, _, cx| {
        let hole = canvas.hole.as_mut().unwrap();
        hole.ask(crate::hole::Ask { node_id: "q".into(), attachments: vec!["paste-1.png".into()], ..Default::default() }, "now").unwrap();
        assert_eq!(hole.node("q").unwrap().title, "Pasted image");
        canvas.add_card("q", cx);
        canvas.start_answer("q", cx);
        canvas.receive("q", Part::End(Err(Failure::new(Kind::Provider, "Too large."))), cx);
        assert!(matches!(canvas.cards[4].tail, card::Tail::Writing(_)), "it is asked again");
        canvas.receive("q", Part::Text("Fine.".into()), cx);
        canvas.receive("q", Part::End(Ok(())), cx);
        assert_eq!(canvas.hole.as_ref().unwrap().node("q").unwrap().markdown, "Fine.");
        assert!(canvas.toasts.iter().any(|toast| toast.says("Answered without the pasted image(s) — the request was too large for this model.")));
    });
}
