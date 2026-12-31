//! The canvas in a window that exists only in memory: what a person does and what is in the document afterwards.

mod active;
mod arrange;
mod changes;
mod keyboard;
mod omnibox;
mod shortcuts;
mod versions;
mod windows;
mod zoom;

use super::*;
use crate::{book::New, pictures, settings::questions::Questions, text::markdown::parse};
use gpui::{Entity, ExternalPaths, Modifiers, TestAppContext, VisualTestContext, point};

/// A document with an answer below it, a docked note on the answer and a placed note.
fn example() -> Book {
    let mut book = Book::new("Root", "Rabbits live in warrens and have many rooms.", None);
    let root = book.root_id.clone();
    let new = |id: &str, parent: &str, is_docked, x| New { id: id.into(), parent_id: Some(parent.into()), markdown: format!("Words of {id}"), is_note: id != "answer", is_docked, position: (x, 0.), ..Default::default() };
    for new in [new("answer", &root, false, 600.), new("docked", "answer", true, 0.), new("placed", &root, false, 1200.)] {
        book.create(new, "now").unwrap();
    }
    book.set_view_state(&json!({ "view": { "x": 0, "y": 0, "scale": 1 }, "mode": "canvas", "node_id": "answer" }));
    book
}

/// Prepares an app as `main` does, with an empty folder for its books.
fn prepare(cx: &mut App) -> Store {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    cx.set_global(Theme::light());
    cx.set_global(Questions::default());
    gpui_base::init(cx);
    cx.bind_keys(crate::composer::keys());
    cx.bind_keys(keys());
    cx.bind_keys(crate::controls::keys());
    agent::prepare(&store, cx);
    store
}

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
    let store = cx.update(prepare);
    let saver = Saver::new(store.clone(), |_| {});
    let (canvas, cx) = cx.add_window_view(|_, cx| Canvas::new(store, saver, cx));
    canvas.update_in(cx, |canvas, window, cx| {
        window.activate_window();
        let book = example();
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas, cx)
}

pub(super) fn store_of(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Store {
    canvas.read_with(cx, |canvas, _| canvas.store.clone())
}

/// Puts the open book into a file, so that another one can take its place without a question.
pub(super) fn give_file(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    let path = store_of(canvas, cx).folder().join("own.canvas");
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path, window, cx).detach());
    cx.run_until_parked();
}

fn ids(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<String> {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.keys().skip(1).cloned().collect())
}

#[gpui::test]
fn a_removed_branch_comes_back_where_it_was(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let before = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx));
    assert_eq!(ids(&canvas, cx), ["placed"]);
    canvas.read_with(cx, |canvas, _| {
        assert_eq!((canvas.cards.len(), canvas.order.len(), &canvas.children[0]), (2, 2, &vec![1]));
        assert_eq!(canvas.current, before.root_id);
    });
    cx.simulate_keystrokes("cmd-z");
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.book.as_ref().unwrap().nodes, before.nodes);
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
        let notes: Vec<_> = canvas.book.as_ref().unwrap().nodes.values().skip(4).cloned().collect();
        assert_eq!(notes.iter().map(|note| note.markdown.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        assert!(notes[0].is_note() && notes[0].parent_id.is_none() && notes[0].position == (300., 700.));
    });
}

#[gpui::test]
fn a_new_note_on_the_empty_canvas_has_no_quick_questions_and_shows_all_its_words(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    cx.run_until_parked();
    // There is no document that a quick question could be about, so a number is a letter like any other.
    cx.simulate_keystrokes("1");
    cx.simulate_input(&" word".repeat(80));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let note = canvas.book.as_ref().unwrap().nodes.values().last().unwrap().clone();
        assert!(note.is_note() && note.markdown.starts_with("1 word word"), "{}", note.markdown);
        assert_eq!(canvas.cards[canvas.index_of(&note.id).unwrap()].overflow(), 0.);
    });
}

#[gpui::test]
fn a_field_keeps_its_height_when_the_first_letter_is_typed(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let height = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, cx| canvas.writing_in().unwrap().read(cx).height)
    };
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    let empty = height(cx);
    cx.simulate_input("O");
    assert_eq!((height(cx), empty > px(0.)), (empty, true), "on the empty canvas");
    canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(1, window, cx));
    let empty = height(cx);
    cx.simulate_input("O");
    assert_eq!(height(cx), empty, "below a card");
}

#[gpui::test]
fn bold_works_in_every_field_for_a_note(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    cx.simulate_input("One");
    cx.simulate_keystrokes("cmd-a cmd-b end enter");
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.book.as_ref().unwrap().nodes.values().last().unwrap().markdown, "**One**"));
    canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(canvas.index_of("answer").unwrap(), window, cx));
    cx.simulate_input("Two");
    cx.simulate_keystrokes("cmd-a cmd-b end enter");
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.book.as_ref().unwrap().nodes.values().last().unwrap().markdown, "**Two**"));
}

#[gpui::test]
fn a_picture_that_is_dropped_on_a_new_note_is_saved_with_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let file = std::env::temp_dir().join(format!("{}.png", crate::book::ids::uuid()));
    image::RgbaImage::new(3, 2).save(&file).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    cx.write_to_clipboard(ClipboardItem { entries: vec![gpui::ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone(); 5].into()))] });
    cx.simulate_keystrokes("cmd-v");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.toasts.iter().any(|toast| toast.says(pictures::TOO_MANY))));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        let files = crate::book::assets::references(book.nodes.values().last().unwrap());
        assert_eq!(files.len(), 4);
        assert!(files.iter().all(|name| canvas.store.asset(&book.id, name).unwrap().exists()));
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
    let markdown = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("docked").unwrap().markdown.clone());
    canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of("docked").unwrap(), true, true, window, cx));
    cx.simulate_input("!");
    cx.simulate_keystrokes("escape");
    assert_eq!(markdown(&canvas, cx), "Words of docked");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("!");
    cx.simulate_keystrokes("enter");
    assert_eq!(markdown(&canvas, cx), "Words of docked!");
    cx.simulate_keystrokes("cmd-shift-enter");
    canvas.read_with(cx, |canvas, _| {
        let index = canvas.index_of("docked").unwrap();
        assert!(!canvas.cards[index].is_docked && canvas.order.contains(&index) && canvas.note.is_none());
        let node = canvas.book.as_ref().unwrap().node("docked").unwrap();
        assert!(!node.is_docked() && node.position != (0., 0.));
    });
}

#[gpui::test]
fn a_note_is_back_when_its_question_has_no_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let before = canvas.book.clone().unwrap();
        assert!(canvas.turn_into_question(canvas.index_of("docked").unwrap(), None, window, cx));
        assert!(canvas.book.as_ref().unwrap().node("docked").unwrap().is_pending);
        let failure = crate::ai::Failure::new(crate::ai::Kind::Network, "No network.");
        canvas.receive("docked", crate::ai::Part::End(Err(failure)), cx);
        assert_eq!(canvas.book.as_ref().unwrap().nodes, before.nodes);
        assert!(canvas.cards[canvas.index_of("docked").unwrap()].is_docked);
    });
}

#[gpui::test]
fn a_question_is_asked_again_without_the_pictures_that_failed(cx: &mut TestAppContext) {
    use crate::ai::{Failure, Kind, Part};
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, _, cx| {
        let book = canvas.book.as_mut().unwrap();
        book.ask(crate::book::Ask { node_id: "q".into(), attachments: vec!["paste-1.png".into()], ..Default::default() }, "now").unwrap();
        assert_eq!(book.node("q").unwrap().title, "Pasted image");
        canvas.add_card("q", cx);
        canvas.start_answer("q", cx);
        canvas.receive("q", Part::End(Err(Failure::new(Kind::Provider, "Too large."))), cx);
        assert!(matches!(canvas.cards[4].tail, card::Tail::Writing(_)), "it is asked again");
        canvas.receive("q", Part::Text("Fine.".into()), cx);
        canvas.receive("q", Part::End(Ok("test-model".into())), cx);
        assert_eq!(canvas.book.as_ref().unwrap().node("q").unwrap().markdown, "Fine.");
        assert!(canvas.toasts.iter().any(|toast| toast.says("The model answered using only the text, because the pasted images were too large for it.")));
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
        canvas.receive(&id, Part::End(Ok("test-model".into())), cx);
        canvas.undo(window, cx);
        let node = canvas.book.as_ref().unwrap().node(&id).unwrap();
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
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message }, cx));
        cx.run_until_parked();
    };
    let book = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    send(1, "open", json!({ "book": book }), cx);
    send(2, "next", json!({ "book": book }), cx);
    let ask = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.ask(canvas.index_of("answer").unwrap(), None, "Why?", None, window, cx));
        heard.try_iter().map(|said| said["value"].clone()).find(|value| value["question"].is_string()).unwrap()
    };
    let answer = |asked: &Value, part: u64, text: &str, is_final: bool| json!({ "sent": { "book": book, "request": asked["request"], "sequence": part, "title": "Because", "text": text, "final": is_final }, "by": "Codex" });
    let remove = |cx: &mut VisualTestContext| canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("answer").unwrap(), window, cx));

    let asked = ask(cx);
    let id = asked["card"].as_str().unwrap();
    send(3, "answer", answer(&asked, 0, "Part ", false), cx);
    assert_eq!(heard.recv().unwrap()["value"]["status"], "received");
    remove(cx);
    send(4, "change", json!({ "sent": { "book": book, "revision": asked["revision"], "operation_id": "below", "actions": [{ "op": "add", "parent": id, "title": "Below", "text": "More.", "kind": "note" }] }, "by": "Codex" }), cx);
    send(5, "answer", answer(&asked, 1, "and rest.", true), cx);
    assert_eq!(ids(&canvas, cx), ["placed"]);
    canvas.update_in(cx, |canvas, window, cx| canvas.undo(window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        assert_eq!((card.document.text.as_str(), card.is_pending, matches!(card.tail, card::Tail::None)), ("Part and rest.", false, true));
        assert_eq!(canvas.cards.len(), canvas.book.as_ref().unwrap().nodes.len(), "every document has its card");
    });

    // Without Undo the question is withdrawn when the message goes away.
    send(6, "next", json!({ "book": book }), cx);
    let asked = ask(cx);
    remove(cx);
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    send(7, "answer", answer(&asked, 0, "Too late.", false), cx);
    let said = heard.try_iter().last().unwrap();
    assert_eq!(said["value"]["status"], "removed", "{said}");
    std::fs::remove_dir_all(store_of(&canvas, cx).folder()).ok();
}

#[gpui::test]
fn files_that_only_a_removed_branch_needs_go_with_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let id = canvas.book.as_ref().unwrap().id.clone();
        canvas.store.put_asset(&id, "a.png", b"x").unwrap();
        canvas.write_note(canvas.index_of("docked").unwrap(), "![](asset:a.png)", cx);
        let file = canvas.store.asset(&id, "a.png").unwrap();
        canvas.remove_branch(canvas.index_of("docked").unwrap(), window, cx);
        assert!(file.exists());
        canvas.close(window, cx);
        assert!(!file.exists());
    });
}

#[gpui::test]
fn a_branch_goes_on_with_the_words_that_were_not_sent(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let open_field = |cx: &mut VisualTestContext| canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(1, window, cx));
    // The app stopped before the words were sent, or an agent has put them there.
    canvas.update(cx, |canvas, _| canvas.book.as_mut().unwrap().set_unsent(crate::book::versions::Field::Below("answer"), "Why"));
    open_field(cx);
    cx.simulate_input("? 1");
    cx.simulate_keystrokes("enter");
    canvas.read_with(cx, |canvas, _| {
        let note = canvas.book.as_ref().unwrap().nodes.values().last().unwrap().clone();
        assert_eq!((note.markdown.as_str(), note.is_note(), note.is_docked()), ("Why? 1", true, false));
        assert_eq!(canvas.book.as_ref().unwrap().unsent(crate::book::versions::Field::Below("answer")), "");
    });
    open_field(cx);
    assert_eq!(canvas.read_with(cx, |canvas, cx| canvas.writing_in().unwrap().read(cx).draft(cx)), "", "they were sent");
    cx.simulate_keystrokes("2");
    let lens = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.values().last().unwrap().origin["lens"].clone());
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
        assert_eq!(canvas.book.as_ref().unwrap().node("answer").unwrap().title, "New name");
        canvas.add_reaction(1, json!({ "offset_start": 0, "offset_end": 5 }), "Words".into(), "up", cx);
        let reaction = canvas.cards.len() - 1;
        assert!(canvas.is_reaction(reaction) && canvas.dots_of(1).iter().all(|dot| dot.child != reaction));
        assert_eq!(canvas.book.as_ref().unwrap().nodes.values().last().unwrap().origin["instruction"], "This landed well — use a similar approach.");
        assert!(!canvas.book.as_ref().unwrap().can_become_question(&canvas.cards[reaction].id));
    });
}

#[gpui::test]
fn a_picture_in_the_text_of_a_note_is_deleted_when_the_change_is_dropped(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let file = std::env::temp_dir().join(format!("{}.png", crate::book::ids::uuid()));
    image::RgbaImage::new(3, 2).save(&file).unwrap();
    cx.write_to_clipboard(ClipboardItem { entries: vec![gpui::ClipboardEntry::ExternalPaths(ExternalPaths(vec![file.clone()].into()))] });
    let saved = |canvas: &Entity<Canvas>, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.store.files(&canvas.book.as_ref().unwrap().id).unwrap().len());
    for (end, files) in [("escape", 0), ("enter", 1)] {
        canvas.update_in(cx, |canvas, window, cx| canvas.write_on_card(canvas.index_of("placed").unwrap(), window, cx));
        cx.simulate_keystrokes("cmd-v");
        cx.run_until_parked();
        assert_eq!(saved(&canvas, cx), 1);
        cx.simulate_keystrokes(end);
        assert_eq!(saved(&canvas, cx), files);
    }
    let text = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("placed").unwrap().markdown.clone());
    assert!(text.starts_with("Words of placed\n\n![Pasted image](asset:paste-"), "{text}");
    std::fs::remove_file(file).unwrap();
}

#[gpui::test]
fn an_agent_works_on_the_screen_and_behind_it(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = canvas.read_with(cx, |canvas, _| canvas.store.clone());
    let mut book = example();
    store.save(&book, &book.updated_at).unwrap();
    let (connection, heard) = connection(1);
    let mut number = 0;
    let send = |message: Message, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message }, cx));
        cx.run_until_parked();
    };
    let mut call = |name: &str, args: Value| {
        number += 1;
        Message::Call { id: number, name: name.into(), args }
    };
    let words = |cx: &VisualTestContext, id: &str| canvas.read_with(cx, |canvas, _| if let card::Tail::Agent { words, .. } = canvas.cards[canvas.index_of(id).unwrap()].tail { words } else { "" });
    let title = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| book.title.clone()));

    send(call("open", json!({ "book": book.id })), cx);
    send(call("next", json!({ "book": book.id })), cx);
    assert_eq!(heard.try_iter().last().unwrap()["value"]["status"], "open");
    assert_eq!(title(cx).as_deref(), Some("Root"));
    let root = canvas.read_with(cx, |canvas, _| canvas.index_of(&book.root_id).unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(root, None, "Why?", None, window, cx));
    let asked = heard.recv().unwrap()["value"].clone();
    let id = asked["card"].as_str().unwrap();
    assert_eq!((asked["question"].as_str(), words(cx, id)), (Some("Why?"), "Thinking"));
    let own = book.id.clone();
    let answer = |part: u64, text: &str, is_final: bool| json!({ "sent": { "book": own, "request": asked["request"], "sequence": part, "title": "Because", "text": text, "final": is_final }, "by": "Codex" });
    send(call("answer", answer(0, "Part ", false)), cx);
    assert_eq!(words(cx, id), "Writing");

    // Another document covers this one, and the agent goes on behind it.
    let other = Book::new("Other", "text", None);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&other, cx.text_system());
        canvas.show(other.clone(), cards, window, cx);
    });
    send(call("answer", answer(1, "and rest.", true)), cx);
    assert_eq!(title(cx).as_deref(), Some("Other"));
    // What is read from the disk is old. The canvas shows what the agent has.
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book.clone(), cards, window, cx);
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        assert_eq!((card.document.text.as_str(), card.is_pending), ("Part and rest.", false));
        canvas.saver.flush();
    });
    assert_eq!(title(cx).as_deref(), Some("Root"));
    book = store.load(&book.id).unwrap().unwrap();
    assert_eq!((book.title.as_str(), book.node(id).unwrap().title.as_str()), ("Root", "Because"));

    // The agent stops to listen, then it leaves, and the question can go to the provider.
    send(call("next", json!({ "book": book.id })), cx);
    send(Message::Cancel(5), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(root, None, "And?", None, window, cx));
    let last = canvas.read_with(cx, |canvas, _| canvas.cards.last().unwrap().id.clone());
    assert_eq!(words(cx, &last), "Saved, waiting for the agent");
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
    give_file(&canvas, cx);
    let store = canvas.read_with(cx, |canvas, _| canvas.store.clone());
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdfs/mixed.pdf");
    let book = crate::ingest::open(&store, &file, &|_| {}).unwrap();
    let (connection, _heard) = connection(1);
    let send = |message: Message, cx: &mut VisualTestContext| {
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message }, cx));
        cx.run_until_parked();
    };
    let shown = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| (canvas.cards[0].is_pdf, canvas.cards[0].is_converting, canvas.text_version_words(0)));
    let wants = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[&book.root_id].extension("pdf")["convert_request"] == true);
    send(Message::Call { id: 1, name: "open".into(), args: json!({ "book": book.id }) }, cx);
    assert_eq!(shown(cx), (true, false, None));
    canvas.update_in(cx, |canvas, _, cx| canvas.start_text_version(0, cx));
    assert_eq!(shown(cx), (false, true, Some("Creating text version".into())));
    // The agent leaves before it has begun, and its work waits for the next one.
    send(Message::Gone, cx);
    assert_eq!((shown(cx), wants(cx)), ((false, true, Some("Saved, waiting for the agent".into())), true));
    canvas.update_in(cx, |canvas, _, cx| canvas.stop_text_version(0, cx));
    assert_eq!((shown(cx), wants(cx)), ((true, false, None), false));
    canvas.read_with(cx, |canvas, _| canvas.saver.flush());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn every_line_of_the_menu_bar_does_something(cx: &mut TestAppContext) {
    use gpui::OwnedMenuItem;
    let (canvas, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    let gray = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        cx.update(|window, cx| {
            let menus = cx.get_menus().expect("there are menus");
            let items = menus.into_iter().flat_map(|menu| menu.items);
            items.filter_map(|item| if let OwnedMenuItem::Action { name, action, .. } = item { (!window.is_action_available(&*action, cx)).then(|| name.to_string()) } else { None }).collect::<Vec<_>>()
        })
    };
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    // These belong to a field in which someone writes, and nothing was removed that could come back.
    assert_eq!(gray(cx), ["Undo", "Redo", "Cut", "Paste"]);
    cx.dispatch_action(commands::ReadOrReturn);
    assert!(canvas.read_with(cx, |canvas, _| canvas.reader.is_shown));
    assert_eq!(gray(cx), ["Undo", "Redo", "Cut", "Paste", "Actual Size", "Zoom In", "Zoom Out", "Tidy Up"]);
    cx.dispatch_action(commands::ReadOrReturn);
    let scale = canvas.read_with(cx, |canvas, _| canvas.camera.scale);
    cx.dispatch_action(commands::ZoomIn);
    cx.dispatch_action(commands::CopyDocument);
    cx.dispatch_action(palette::Find);
    canvas.read_with(cx, |canvas, _| assert!(canvas.camera.scale > scale && canvas.palette.is_some()));
    assert!(cx.read_from_clipboard().unwrap().text().unwrap().starts_with("# "));
}

#[gpui::test]
fn items_of_the_view_menu_say_what_they_will_do(cx: &mut TestAppContext) {
    use gpui::OwnedMenuItem;
    let (_canvas, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    let said = |cx: &mut VisualTestContext| {
        cx.run_until_parked();
        let menus = cx.update(|_, cx| cx.get_menus()).expect("there are menus");
        let view = menus.into_iter().find(|menu| menu.name == "View").expect("there is a View menu");
        let names: Vec<String> = view.items.into_iter().filter_map(|item| if let OwnedMenuItem::Action { name, .. } = item { Some(name) } else { None }).collect();
        [names[1].clone(), names[6].clone()]
    };
    assert_eq!(said(cx), ["Open in Reader", "Use Dark Appearance"]);
    cx.simulate_keystrokes("cmd-shift-l");
    cx.dispatch_action(commands::ReadOrReturn);
    assert_eq!(said(cx), ["Back to Canvas", "Use Light Appearance"]);
    cx.simulate_keystrokes("cmd-shift-l");
    cx.dispatch_action(commands::ReadOrReturn);
    assert_eq!(said(cx), ["Open in Reader", "Use Dark Appearance"]);
    // The next window starts on the canvas, whatever the one before it showed.
    cx.dispatch_action(commands::ReadOrReturn);
    assert_eq!(said(cx)[0], "Back to Canvas");
    let (_next, cx) = open(cx);
    assert_eq!(said(cx)[0], "Open in Reader");
}

#[gpui::test]
fn save_as_waits_for_a_place_and_needs_a_book(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let has = |cx: &mut VisualTestContext| cx.update(|window, cx| window.is_action_available(&commands::SaveAs, cx) && window.is_action_available(&commands::Save, cx));
    assert!(has(cx));
    // A window that exists only in memory has no panel, so nobody chooses a place.
    cx.simulate_keystrokes("cmd-shift-s");
    cx.run_until_parked();
    canvas.update(cx, |canvas, cx| {
        assert!(canvas.toasts.is_empty());
        canvas.book = None;
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!has(cx));
}

#[gpui::test]
fn command_s_saves_the_book_at_once_with_the_words_that_are_still_written(cx: &mut TestAppContext) {
    // The answer comes from the thread that saves.
    cx.executor().allow_parking();
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let saved = |node: &str| store.load(&id).unwrap().unwrap().node(node).unwrap().clone();
    let said = |words: &str, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.says(words)));
    let file = store.folder().join("Root.canvas.d/root.canvas");
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(file.clone(), window, cx).detach());
    cx.run_until_parked();
    assert!(said("Saved root.canvas.", cx));

    canvas.update_in(cx, |canvas, window, cx| canvas.write_on_card(canvas.index_of("placed").unwrap(), window, cx));
    cx.simulate_input(" and more");
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert_eq!(saved("placed").markdown, "Words of placed and more");
    assert!(said("Saved root.canvas.", cx) && std::fs::read_to_string(&file).unwrap().contains("Words of placed and more") && canvas.read_with(cx, |canvas, _| canvas.writing_in().is_none()));

    canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of("docked").unwrap(), true, true, window, cx));
    cx.simulate_input(" too");
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert_eq!(saved("docked").markdown, "Words of docked too");
    assert!(canvas.read_with(cx, |canvas, _| canvas.note.is_some()), "the note stays open");

    canvas.update_in(cx, |canvas, window, cx| canvas.rename(canvas.index_of("answer").unwrap(), window, cx));
    cx.simulate_input("Burrows");
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert_eq!(saved("answer").title, "Burrows");

    // The file of the book is gone.
    std::fs::remove_file(&file).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.rename(canvas.index_of("answer").unwrap(), window, cx));
    cx.simulate_input("Warrens");
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with("Your last change is not saved yet."))));
    std::fs::remove_dir_all(store.folder()).unwrap();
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
    let asked = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.last().unwrap().1.clone());
    assert_eq!((asked.title.as_str(), asked.is_pending, &asked.origin["selected_text"], &asked.origin["question"]), ("…", true, &json!("Rabbits"), &json!("")));
    let count = ids(&canvas, cx).len();
    canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(canvas.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter enter cmd-shift-enter");
    assert_eq!(ids(&canvas, cx).len(), count);
}

#[gpui::test]
fn the_display_timer_outlasts_painting_but_stops_after_a_long_pause(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.stay_awake(window, cx));
    let pause = |elapsed, cx: &mut VisualTestContext| {
        canvas.update(cx, |canvas, _| canvas.awake_until = Some(Instant::now() - elapsed));
        cx.update(|window, cx| window.simulate_next_frame(cx));
        canvas.read_with(cx, |canvas, _| canvas.awake_until.is_some())
    };
    assert!(pause(Duration::from_millis(400), cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.stay_awake(window, cx));
    cx.update(|window, cx| window.simulate_next_frame(cx));
    assert!(canvas.read_with(cx, |canvas, _| canvas.awake_until.unwrap() > Instant::now()));
    assert!(!pause(super::wake::AWAKE, cx));
}

#[gpui::test]
fn the_field_is_drawn_ahead_in_one_frame_when_nothing_moves(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let has_field = |since_input: Option<u64>, cx: &mut VisualTestContext| {
        canvas.update(cx, |canvas, cx| {
            canvas.awake_until = since_input.map(|ms| std::time::Instant::now() + super::wake::AWAKE - Duration::from_millis(ms));
            cx.notify();
        });
        cx.run_until_parked();
        cx.debug_bounds("ahead").is_some()
    };
    assert!(!has_field(Some(500), cx), "the fonts are not ready");
    canvas.update(cx, |canvas, _| canvas.needs_popup_ahead = true);
    assert!(!has_field(None, cx), "no other frame would take it away");
    assert!(!has_field(Some(0), cx), "something moves");
    assert!(has_field(Some(500), cx));
    assert!(!has_field(Some(500), cx), "it would take clicks");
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
fn a_new_note_is_noted_and_a_changed_one_is_saved(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(300.), px(700.)), window, cx));
    cx.simulate_input("New");
    cx.run_until_parked();
    assert_eq!(["Note", "Save", "Ask"].map(|label| cx.debug_bounds(label).is_some()), [true, false, true]);
    cx.simulate_keystrokes("escape");
    canvas.update_in(cx, |canvas, window, cx| canvas.write_on_card(canvas.index_of("placed").unwrap(), window, cx));
    cx.run_until_parked();
    assert_eq!(["Note", "Save", "Ask"].map(|label| cx.debug_bounds(label).is_some()), [false, true, true]);
}

#[gpui::test]
fn a_long_note_on_a_low_card_has_room_while_it_is_changed(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let card = canvas.index_of("placed").unwrap();
        canvas.cards[card].max_h = 160.;
        canvas.write_note(card, &["A line."; 10].join("\n"), cx);
        canvas.write_on_card(card, window, cx);
    });
    cx.run_until_parked();
    let height = canvas.read_with(cx, |canvas, cx| f32::from(canvas.writing_in().unwrap().read(cx).height));
    assert!(height > 10. * crate::composer::EDIT_LINE, "all ten lines are in sight: {height}");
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
    let text = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node("placed").unwrap().markdown.clone());
    assert_eq!(text, "# **x** **bold** [link](https://a.example)!");
}

#[gpui::test]
fn an_answer_keeps_its_provider_when_settings_change_mid_request(cx: &mut TestAppContext) {
    use crate::{ai::Part, settings::{choose, Choice}};
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        assert_eq!(canvas.cards[0].title_mark.as_ref().unwrap().0, "mark");
        assert!(canvas.cards[1].title_mark.is_none());
        for choice in crate::settings::CHOICES {
            choose(&canvas.store, choice).unwrap();
            canvas.ask(0, None, "Why?", None, window, cx);
            let id = canvas.cards.last().unwrap().id.clone();
            choose(&canvas.store, Choice::Custom).unwrap();
            canvas.receive(&id, Part::Text("Because.".into()), cx);
            canvas.receive(&id, Part::End(Ok("resolved-model".into())), cx);
            let expected = Some((choice.key(), "resolved-model".to_owned()));
            let card = canvas.cards.last().unwrap();
            assert_eq!(card.title_mark, expected);
            assert_eq!(card.title_left(), canvas.cards[0].title_left());
            let book = canvas.book.as_ref().unwrap();
            let restored = card::read_cards(book, cx.text_system());
            assert_eq!(restored.iter().find(|card| card.id == id).unwrap().title_mark, expected);
        }
    });
}
