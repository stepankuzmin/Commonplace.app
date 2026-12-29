//! The list, the empty canvas and the dialog in a window that exists only in memory.

use super::*;
use crate::{
    canvas::tests::{open, store_of},
    book::ids,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn title(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Option<String> {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| book.title.clone()))
}

fn titles(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Vec<String> {
    store_of(canvas, cx).list().into_iter().map(|row| row.title).collect()
}

/// Two saved books, of which the newer one is open.
fn library(cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    for (name, at) in [("Older", "2026-01-01T00:00:00.000Z"), ("Newer", "2026-02-01T00:00:00.000Z")] {
        let mut book = Book::new(name, "Text", None);
        book.id = name.to_lowercase();
        store.save(&book, &at.into()).unwrap();
    }
    canvas.update_in(cx, |canvas, window, cx| canvas.open_from_library("newer", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-/");
    cx.run_until_parked();
    (canvas, cx)
}

#[gpui::test]
fn deleting_the_open_book_shows_the_next_one_and_undo_brings_it_back(cx: &mut TestAppContext) {
    let (canvas, cx) = library(cx);
    assert_eq!((title(&canvas, cx).as_deref(), titles(&canvas, cx)), (Some("Newer"), vec!["Newer".to_string(), "Older".to_string()]));
    canvas.update_in(cx, |canvas, window, cx| canvas.delete_book("newer", "Newer", window, cx));
    cx.run_until_parked();
    assert_eq!((title(&canvas, cx).as_deref(), titles(&canvas, cx)), (Some("Older"), vec!["Older".to_string()]));
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_eq!(titles(&canvas, cx), ["Newer", "Older"]);
    for id in ["newer", "older"] {
        canvas.update_in(cx, |canvas, window, cx| canvas.delete_book(id, id, window, cx));
        cx.run_until_parked();
    }
    assert_eq!((title(&canvas, cx), first(&store_of(&canvas, cx))), (None, None));
}

#[gpui::test]
fn pasted_text_and_files_open_as_new_books_and_problems_stay_in_the_dialog(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.open_path("/nowhere/a.md".into(), window, cx);
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.library.entry.is_some() && matches!(&canvas.library.status, Some(Status::Failed(words)) if words.contains("/nowhere/a.md"))));
    canvas.update_in(cx, |canvas, window, cx| canvas.paste_for_test("# Mills\n\nWater turns the wheel.", window, cx));
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(title(&canvas, cx).as_deref(), Some("Mills"));
    canvas.read_with(cx, |canvas, _| assert!(canvas.library.entry.is_none() && canvas.library.status.is_none()));
    assert_eq!(first(&store_of(&canvas, cx)), canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| book.id.clone())));
}

#[gpui::test]
fn nobody_starts_a_book_before_somebody_can_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.library.entry.is_none() && canvas.setup.is_open()));
    cx.simulate_keystrokes("escape");
    canvas.read_with(cx, |canvas, _| assert!(!canvas.setup.is_open()));
}

#[test]
fn the_app_starts_with_the_last_book_or_the_newest_one() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    assert_eq!(first(&store), None);
    for (id, at) in [("old", "2026-01-01T00:00:00.000Z"), ("new", "2026-02-01T00:00:00.000Z")] {
        let mut book = Book::new("Title", "Text", None);
        book.id = id.into();
        store.save(&book, &at.into()).unwrap();
    }
    assert_eq!(first(&store).as_deref(), Some("new"));
    store.set_preference(LAST, Some("old")).unwrap();
    assert_eq!(first(&store).as_deref(), Some("old"));
    store.set_aside("old").unwrap();
    assert_eq!(first(&store).as_deref(), Some("new"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_saved_canvas_is_the_book_itself_and_a_page_opens_as_a_copy(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    store.save(&canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap()), &ids::now().into()).unwrap();
    let before = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    for name in ["root.canvas", "root.html"] {
        let path = store.folder().join(name);
        canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path.clone(), window, cx));
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| assert!(canvas.toasts.iter().any(|toast| toast.says(&format!("Saved {name}.")))));
        assert_eq!(std::fs::read_to_string(&path).unwrap().starts_with('<'), name == "root.html");
        canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
        cx.run_until_parked();
        let after = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
        assert_eq!(after.id == before.id, name == "root.canvas");
        assert_eq!(after.nodes.keys().collect::<Vec<_>>(), before.nodes.keys().collect::<Vec<_>>());
        assert_eq!(after.nodes["answer"].markdown, before.nodes["answer"].markdown);
    }
}

#[gpui::test]
fn a_copy_that_cannot_be_written_says_so(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to("/dev/null/a.canvas".into(), window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.toasts.iter().any(|toast| toast.starts_with("Couldn't save the file. "))));
}

#[gpui::test]
fn the_share_menu_copies_the_trail_from_the_keyboard(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_menu(Menu::Share, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.menu.is_none()));
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(copied.contains("# Root") && copied.contains("Words of answer"), "{copied}");
}

#[gpui::test]
fn a_file_that_nobody_can_read_says_what_can_be_opened(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    std::fs::create_dir_all(store.folder()).unwrap();
    for (name, words) in [("a.docx", "Choose a Markdown, PDF, .canvas, or snapshot HTML file."), ("a.html", "Snapshot import failed: portable payload is missing."), ("a.canvas", "Import failed: .canvas must be valid JSON.")] {
        let path = store.folder().join(name);
        std::fs::write(&path, "hello").unwrap();
        if name == "a.html" {
            std::fs::write(&path, "<p>hello</p>").unwrap();
        }
        canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| assert_eq!(canvas.library.status, Some(Status::Failed(words.into()))));
    }
    assert_eq!(title(&canvas, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn a_document_that_is_shown_for_a_while_or_closed_opens_again_at_the_next_start(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    note_opening(&store, &id).unwrap();
    cx.executor().advance_clock(SETTLED / 2);
    cx.run_until_parked();
    assert!(has_ended_app(&store, &id));
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    assert!(!has_ended_app(&store, &id));
    note_opening(&store, &id).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.close(window, cx));
    assert!(!has_ended_app(&store, &id));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn opening_a_file_never_sends_its_first_question(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("question.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    let book = ingest::ask("Why?").unwrap();
    std::fs::write(&path, crate::book::portable::export(&book, &Default::default())).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.book.as_ref().unwrap().nodes[&book.root_id].whole_question(), "Why?");
        assert!(canvas.running.is_empty());
        assert!(canvas.can_try(&book.root_id) && canvas.cards[0].tail_button().is_some(), "the person can still ask it");
    });
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn an_empty_canvas_opens_without_a_starting_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("empty.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    std::fs::write(&path, "{}").unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.book.as_ref().unwrap().nodes.is_empty());
        assert!(canvas.cards.is_empty());
    });
}

#[gpui::test]
fn a_question_on_an_empty_canvas_starts_the_book(cx: &mut TestAppContext) {
    use crate::ai::Part;
    let (canvas, cx) = open(cx);
    let path = store_of(&canvas, cx).folder().join("empty.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"nodes":[],"edges":[]}"#).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note_in_the_middle(window, cx));
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("cmd-enter");
    canvas.update_in(cx, |canvas, _, cx| {
        let root = canvas.book.as_ref().unwrap().root_id.clone();
        let node = canvas.book.as_ref().unwrap().node(&root).expect("the question is the first card");
        assert!(node.is_pending && node.origin["web_root_question"] == "Why?");
        assert!(canvas.cards[0].is_root && canvas.current == root);
        canvas.receive(&root, Part::Text("# Because\n\nIt is so.".into()), cx);
        canvas.receive(&root, Part::End(Ok("test-model".into())), cx);
    });
    assert_eq!(title(&canvas, cx).as_deref(), Some("Because"));
}

#[gpui::test]
fn a_first_answer_without_a_heading_keeps_the_title_from_the_model(cx: &mut TestAppContext) {
    use crate::ai::Part;
    let (canvas, cx) = open(cx);
    let path = store_of(&canvas, cx).folder().join("empty.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{}").unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, _, cx| {
        let ask = crate::book::Ask { node_id: "q".into(), question: "What is this?".into(), attachments: vec!["paste-1.png".into()], ..Default::default() };
        canvas.book.as_mut().unwrap().ask(ask, "now").unwrap();
        canvas.add_card("q", cx);
        canvas.start_answer("q", cx);
        for part in [Part::Title("A red fox".into()), Part::Text("It is a fox.".into()), Part::End(Ok("test-model".into()))] {
            canvas.receive("q", part, cx);
        }
        let book = canvas.book.as_ref().unwrap();
        assert_eq!(canvas.cards[0].title_mark, Some(("openrouter", "test-model".into())));
        assert_eq!((book.title.as_str(), book.nodes["q"].title.as_str()), ("A red fox", "A red fox"));
    });
}
