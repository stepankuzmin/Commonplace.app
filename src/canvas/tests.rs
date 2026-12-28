//! The canvas in a window that exists only in memory: what a person does and what is in the document afterwards.

mod arrange;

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

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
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

pub(super) fn store_of(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Store {
    canvas.read_with(cx, |canvas, _| canvas.store.clone())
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

#[gpui::test]
fn an_answer_goes_on_while_its_branch_is_removed(cx: &mut TestAppContext) {
    use crate::ai::Part;
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.ask(canvas.index_of("answer").unwrap(), None, "And then?", None, window, cx);
        let id = canvas.cards.last().unwrap().id.clone();
        canvas.receive(&id, Part::Text("First. ".into()), cx);
        canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx);
        canvas.receive(&id, Part::Text("Second.".into()), cx);
        canvas.receive(&id, Part::End(Ok(())), cx);
        canvas.undo(window, cx);
        let node = canvas.hole.as_ref().unwrap().node(&id).unwrap();
        assert_eq!((node.markdown.as_str(), node.is_pending), ("First. Second.", false));
    });
}

#[gpui::test]
fn an_agent_answers_a_branch_that_is_removed_and_comes_back(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas, cx) = open(cx);
    let (connection, heard) = connection(1);
    let send = |id: u64, name: &str, args: Value, cx: &mut VisualTestContext| {
        let message = Message::Call { id, name: name.into(), args };
        canvas.update_in(cx, |canvas, window, cx| canvas.receive_from_agent(Event { connection: connection.clone(), message }, window, cx));
        cx.run_until_parked();
    };
    let hole = canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().id.clone());
    send(1, "open", json!({ "hole_id": hole }), cx);
    let session = heard.recv().unwrap()["opened"].clone();
    let ask = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.ask(canvas.index_of("answer").unwrap(), None, "Why?", None, window, cx));
        heard.try_iter().map(|said| said["value"].clone()).find(|value| value["question"].is_string()).unwrap()
    };
    let answer = |asked: &Value, content: &str, is_partial: bool| json!({ "session_id": session, "request_id": asked["request_id"], "title": "Because", "content": content, "partial": is_partial });
    let remove = |cx: &mut VisualTestContext| canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx));

    let asked = ask(cx);
    let id = asked["node_id"].as_str().unwrap();
    send(2, "answer", answer(&asked, "Part ", true), cx);
    assert_eq!(heard.recv().unwrap()["value"]["ok"], true);
    remove(cx);
    send(3, "publish", json!({ "hole_id": hole, "parent_id": id, "title": "Below", "content": "More.", "kind": "note" }), cx);
    send(4, "answer", answer(&asked, "and rest.", false), cx);
    assert_eq!(ids(&canvas, cx), ["placed"]);
    canvas.update_in(cx, |canvas, window, cx| canvas.undo(window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        assert_eq!((card.document.text.as_str(), card.is_pending, matches!(card.tail, card::Tail::None)), ("Part and rest.", false, true));
        assert_eq!(canvas.cards.len(), canvas.hole.as_ref().unwrap().nodes.len(), "every document has its card");
    });

    // Without Undo the question is withdrawn when the message goes away.
    let asked = ask(cx);
    remove(cx);
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    send(5, "answer", answer(&asked, "Too late.", true), cx);
    let said = heard.try_iter().last().unwrap();
    assert_eq!(said["value"]["cancelled"], true, "{said}");
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
}

#[gpui::test]
fn files_that_only_a_removed_branch_needs_go_with_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let id = canvas.hole.as_ref().unwrap().id.clone();
        canvas.store.put_asset(&id, "a.png", b"x").unwrap();
        canvas.write_note(canvas.index_of("docked").unwrap(), "![](asset:a.png)", cx);
        let file = canvas.store.asset(&id, "a.png").unwrap();
        canvas.remove_branch(canvas.index_of("docked").unwrap(), window, cx);
        assert!(file.exists());
        canvas.close(cx);
        assert!(!file.exists());
    });
}

#[gpui::test]
fn a_field_below_a_card_keeps_its_draft_until_it_is_sent(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let open_field = |cx: &mut VisualTestContext| canvas.update_in(cx, |canvas, window, cx| canvas.open_drawer(1, window, cx));
    open_field(cx);
    cx.simulate_input("Why");
    cx.simulate_keystrokes("escape");
    open_field(cx);
    cx.simulate_input("? 1");
    cx.simulate_keystrokes("enter");
    canvas.read_with(cx, |canvas, _| {
        let note = canvas.hole.as_ref().unwrap().nodes.values().last().unwrap().clone();
        assert_eq!((note.markdown.as_str(), note.is_note(), note.is_docked()), ("Why? 1", true, false));
        assert_ne!(canvas.hole.as_ref().unwrap().node("answer").unwrap().extension("attention")["seen_at"], Value::Null);
    });
    open_field(cx);
    cx.simulate_keystrokes("2");
    let lens = canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().nodes.values().last().unwrap().origin["lens"].clone());
    assert_eq!(lens, "eli5");
}

#[gpui::test]
fn the_menu_renames_and_a_reaction_stays_with_its_text(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.rename(1, window, cx));
    cx.simulate_input("New name");
    cx.simulate_keystrokes("enter");
    canvas.update_in(cx, |canvas, window, cx| canvas.rename(1, window, cx));
    cx.simulate_input("Other");
    cx.simulate_keystrokes("escape");
    canvas.update_in(cx, |canvas, _, cx| {
        assert_eq!(canvas.hole.as_ref().unwrap().node("answer").unwrap().title, "New name");
        canvas.add_reaction(1, json!({ "offset_start": 0, "offset_end": 5 }), "Words".into(), "up", cx);
        let reaction = canvas.cards.len() - 1;
        assert!(canvas.is_reaction(reaction) && canvas.dots_of(1).iter().all(|dot| dot.child != reaction));
        assert_eq!(canvas.hole.as_ref().unwrap().nodes.values().last().unwrap().origin["instruction"], "This landed well — use a similar approach.");
        assert!(!canvas.hole.as_ref().unwrap().can_become_question(&canvas.cards[reaction].id));
    });
}

#[gpui::test]
fn a_picture_in_the_text_of_a_note_is_deleted_when_the_change_is_dropped(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let file = std::env::temp_dir().join(format!("{}.png", crate::hole::ids::uuid()));
    image::RgbaImage::new(3, 2).save(&file).unwrap();
    cx.write_to_clipboard(ClipboardItem { entries: vec![gpui::ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()))] });
    let saved = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.store.files(&canvas.hole.as_ref().unwrap().id).unwrap().len());
    for (end, files) in [("escape", 0), ("enter", 1)] {
        canvas.update_in(cx, |canvas, window, cx| canvas.write_on_card(canvas.index_of("placed").unwrap(), window, cx));
        cx.simulate_keystrokes("cmd-v");
        cx.run_until_parked();
        assert_eq!(saved(&canvas, cx), 1);
        cx.simulate_keystrokes(end);
        assert_eq!(saved(&canvas, cx), files);
    }
    let text = canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().node("placed").unwrap().markdown.clone());
    assert!(text.starts_with("Words of placed\n\n![Pasted image](asset:paste-"), "{text}");
    std::fs::remove_file(file).unwrap();
}

#[gpui::test]
fn an_agent_works_on_the_screen_and_behind_it(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas, cx) = open(cx);
    let store = canvas.read_with(cx, |canvas, _| canvas.store.clone());
    let mut hole = example();
    store.save(&hole, &hole.updated_at).unwrap();
    let (connection, heard) = connection(1);
    let mut number = 0;
    let send = |message: Message, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.receive_from_agent(Event { connection: connection.clone(), message }, window, cx));
        cx.run_until_parked();
    };
    let mut call = |name: &str, args: Value| {
        number += 1;
        Message::Call { id: number, name: name.into(), args }
    };
    let words = |cx: &VisualTestContext, id: &str| canvas.read_with(cx, |canvas, _| if let card::Tail::Agent { words, .. } = canvas.cards[canvas.index_of(id).unwrap()].tail { words } else { "" });
    let title = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().map(|hole| hole.title.clone()));

    send(call("open", json!({ "hole_id": hole.id })), cx);
    let session = heard.recv().unwrap()["opened"].clone();
    assert_eq!(title(cx).as_deref(), Some("Root"));
    let root = canvas.read_with(cx, |canvas, _| canvas.index_of(&hole.root_id).unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(root, None, "Why?", None, window, cx));
    let asked = heard.recv().unwrap()["value"].clone();
    let id = asked["node_id"].as_str().unwrap();
    assert_eq!((asked["question"].as_str(), words(cx, id)), (Some("Why?"), "Thinking"));
    let answer = |content: &str, is_partial: bool| json!({ "session_id": session, "request_id": asked["request_id"], "title": "Because", "content": content, "partial": is_partial });
    send(call("answer", answer("Part ", true)), cx);
    assert_eq!(words(cx, id), "Writing");

    // Another document covers this one, and the agent goes on behind it.
    let other = Hole::new("Other", "text", None);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&other, cx.text_system());
        canvas.show(other.clone(), cards, window, cx);
    });
    send(call("answer", answer("and rest.", false)), cx);
    assert_eq!(title(cx).as_deref(), Some("Other"));
    // What is read from the disk is old. The canvas shows what the agent has.
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&hole, cx.text_system());
        canvas.show(hole.clone(), cards, window, cx);
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        assert_eq!((card.document.text.as_str(), card.is_pending), ("Part and rest.", false));
        canvas.saver.flush();
    });
    assert_eq!(title(cx).as_deref(), Some("Root"));
    hole = store.load(&hole.id).unwrap().unwrap();
    assert_eq!((hole.title.as_str(), hole.node(id).unwrap().title.as_str()), ("Root", "Because"));

    // The agent stops to listen, then it leaves, and the question can go to the provider.
    send(Message::Cancel(3), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(root, None, "And?", None, window, cx));
    let last = canvas.read_with(cx, |canvas, _| canvas.cards.last().unwrap().id.clone());
    assert_eq!(words(cx, &last), "Saved — waiting for the agent");
    send(Message::Gone, cx);
    canvas.read_with(cx, |canvas, _| {
        assert!(matches!(canvas.cards.last().unwrap().tail, card::Tail::Unanswered(_)));
        canvas.saver.flush();
    });
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_pdf_waits_for_the_text_of_an_agent_and_shows_its_pages_again(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    // The text of the pages is read on a thread of its own.
    cx.executor().allow_parking();
    let (canvas, cx) = open(cx);
    let store = canvas.read_with(cx, |canvas, _| canvas.store.clone());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdfs/mixed.pdf");
    let hole = crate::ingest::open(&store, &file, &|_| {}).unwrap();
    let (connection, _heard) = connection(1);
    let send = |message: Message, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.receive_from_agent(Event { connection: connection.clone(), message }, window, cx));
        cx.run_until_parked();
    };
    let shown = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| (canvas.cards[0].is_pdf, canvas.cards[0].is_converting, canvas.text_version_words(0)));
    let wants = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().nodes[&hole.root_id].extension("pdf")["convert_request"] == true);
    send(Message::Call { id: 1, name: "open".into(), args: json!({ "hole_id": hole.id }) }, cx);
    assert_eq!(shown(cx), (true, false, None));
    canvas.update_in(cx, |canvas, _, cx| canvas.start_text_version(0, cx));
    assert_eq!(shown(cx), (false, true, Some("Creating text version".into())));
    // The agent leaves before it has begun, and its work waits for the next one.
    send(Message::Gone, cx);
    assert_eq!((shown(cx), wants(cx)), ((false, true, Some("Saved — waiting for the agent".into())), true));
    canvas.update_in(cx, |canvas, _, cx| canvas.stop_text_version(0, cx));
    assert_eq!((shown(cx), wants(cx)), ((true, false, None), false));
    canvas.read_with(cx, |canvas, _| canvas.saver.flush());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn every_line_of_the_menu_bar_does_something(cx: &mut TestAppContext) {
    use gpui::OwnedMenuItem;
    let (canvas, cx) = open(cx);
    cx.update(|_, cx| crate::menu_bar::install(cx));
    let gray = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let menus = cx.get_menus().expect("there are menus");
            let items = menus.into_iter().flat_map(|menu| menu.items);
            items.filter_map(|item| if let OwnedMenuItem::Action { name, action, .. } = item { (!window.is_action_available(&*action, cx)).then(|| name.to_string()) } else { None }).collect::<Vec<_>>()
        })
    };
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    // These belong to a field in which someone writes.
    assert_eq!(gray(cx), ["Redo", "Cut", "Paste"]);
    cx.dispatch_action(commands::ReadOrReturn);
    assert!(canvas.read_with(cx, |canvas, _| canvas.reader.is_shown));
    assert_eq!(gray(cx), ["Redo", "Cut", "Paste", "Zoom In", "Zoom Out", "Actual Size"]);
    cx.dispatch_action(commands::ReadOrReturn);
    let scale = canvas.read_with(cx, |canvas, _| canvas.camera.scale);
    cx.dispatch_action(commands::ZoomIn);
    cx.dispatch_action(commands::CopyDocument);
    cx.dispatch_action(library::ToggleRail);
    cx.dispatch_action(palette::Toggle);
    canvas.read_with(cx, |canvas, _| assert!(canvas.camera.scale > scale && canvas.library.width() > 0. && canvas.palette.is_some()));
    assert!(cx.read_from_clipboard().unwrap().text().unwrap().starts_with("# "));
}

#[gpui::test]
fn selected_text_is_asked_about_without_a_question_and_a_whole_card_is_not(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.selection = Some(Selection { card: 0, anchor: 0..0, range: 0..7, clicks: 1 });
        canvas.open_popup(window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter");
    let asked = canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().nodes.last().unwrap().1.clone());
    assert_eq!((asked.title.as_str(), asked.is_pending, &asked.origin["selected_text"], &asked.origin["question"]), ("…", true, &json!("Rabbits"), &json!("")));
    let count = ids(&canvas, cx).len();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_drawer(canvas.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter enter cmd-shift-enter");
    assert_eq!(ids(&canvas, cx).len(), count);
}

#[gpui::test]
fn retry_works_after_a_failure_but_not_after_a_refused_key(cx: &mut TestAppContext) {
    use crate::ai::{Failure, Kind, Part};
    let (canvas, cx) = open(cx);
    let can_retry = |kind: Kind, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.ask(0, None, "Why?", None, window, cx);
            let id = canvas.cards.last().unwrap().id.clone();
            canvas.receive(&id, Part::End(Err(Failure::new(kind, "No."))), cx);
            canvas.cards.last().unwrap().tail_button().is_some()
        })
    };
    assert_eq!([can_retry(Kind::Network, cx), can_retry(Kind::Key, cx), can_retry(Kind::Refused, cx)], [true, true, false]);
}

#[gpui::test]
fn styled_markdown_is_written_selected_and_undone_like_plain_text(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.write_on_card(canvas.index_of("placed").unwrap(), window, cx));
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("# 漢字 **bold** [link](https://a.example)");
    cx.simulate_keystrokes("cmd-left right right shift-right shift-right cmd-b");
    cx.simulate_input("x");
    cx.simulate_keystrokes("cmd-z cmd-z cmd-shift-z cmd-shift-z cmd-right");
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    let text = canvas.read_with(cx, |canvas, _| canvas.hole.as_ref().unwrap().node("placed").unwrap().markdown.clone());
    assert_eq!(text, "# **x** **bold** [link](https://a.example)!");
}
