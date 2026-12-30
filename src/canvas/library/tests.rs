//! The list, the empty canvas and the dialog in a window that exists only in memory.

use super::*;
use crate::{
    canvas::tests::{give_file, open, store_of},
    book::ids,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn title(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Option<String> {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| book.title.clone()))
}

#[gpui::test]
fn a_book_that_was_closed_is_the_first_one_at_the_next_start(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    assert_eq!((title(&canvas, cx).as_deref(), first(&store)), (Some("Root"), None));
    give_file(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    assert_eq!((store.drafts(), store.file_of(&id).is_some()), (vec![], true));
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    assert_eq!((title(&canvas, cx), first(&store)), (None, Some(id.clone())));
    canvas.update_in(cx, |canvas, window, cx| canvas.open_known(&id, window, cx));
    cx.run_until_parked();
    assert_eq!(title(&canvas, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn pasted_text_and_files_open_as_new_books_and_problems_stay_in_the_dialog(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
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
    store.delete("old").unwrap();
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
        canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path.clone(), window, cx).detach());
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
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to("/dev/null/a.canvas".into(), window, cx).detach());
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
    give_file(&canvas, cx);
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
    assert_eq!(store.preferences()[OPENING], id);
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    assert!(!store.preferences().contains_key(OPENING));
    note_opening(&store, &id).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.close(window, cx));
    assert!(!store.preferences().contains_key(OPENING));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn opening_a_file_never_sends_its_first_question(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("question.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    let book = ingest::ask("Why?").unwrap();
    std::fs::write(&path, crate::book::portable::export(&book, &Default::default()).unwrap()).unwrap();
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
    give_file(&canvas, cx);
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
    give_file(&canvas, cx);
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
    give_file(&canvas, cx);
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

#[gpui::test]
fn a_change_after_reading_reaches_the_screen(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.load("Opening…", Origin::Known, |store, _| {
            let mut book = ingest::save(store, Book::new("Before", "Text", None))?;
            let read = open_saved(store, &book.id)?;
            book.title = "After publication".into();
            store.save(&book, &book.updated_at)?;
            Ok(read)
        }, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(title(&canvas, cx).as_deref(), Some("After publication"));
}

#[gpui::test]
fn a_book_that_loses_its_file_while_another_opens_can_stay(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.load("Opening…", Origin::File, |store, _| {
            std::fs::remove_file(store.folder().join("own.canvas"))?;
            ingest::save(store, Book::new("Other", "Text", None))
        }, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(title(&canvas, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn words_added_after_submission_stay_when_the_person_keeps_writing(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.open_entry(window, cx);
        canvas.paste_for_test("Original", window, cx);
        canvas.submit(window, cx);
        canvas.paste_for_test("Original and more", window, cx);
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, cx| canvas.has_entry_text(cx)));
    assert_eq!(title(&canvas, cx).as_deref(), Some("Root"));
    canvas.read_with(cx, |canvas, _| canvas.saver.flush());
    assert_eq!(store_of(&canvas, cx).drafts(), Vec::<String>::new(), "the book that was not wanted does not come back at the next start");
}

#[gpui::test]
fn a_new_import_can_change_before_it_is_shown(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.load("Opening…", Origin::File, |store, _| {
            let book = ingest::save(store, Book::new("Before", "Text", None))?;
            let mut changed = book.clone();
            changed.title = "After publication".into();
            store.save(&changed, &changed.updated_at)?;
            Ok(book)
        }, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(title(&canvas, cx).as_deref(), Some("After publication"));
}

#[gpui::test]
fn backspace_after_settings_edits_the_new_book_and_keeps_the_selected_card(
    cx: &mut TestAppContext,
) {
    let (canvas, cx) = open(cx);
    canvas.update(cx, |canvas, _| {
        canvas.active = Some("placed".into());
        canvas.setup.is_ready = Some(true);
    });
    cx.simulate_keystrokes("cmd-n");
    canvas.update_in(cx, |canvas, window, cx| canvas.paste_for_test("", window, cx));
    cx.run_until_parked();
    cx.simulate_input("Text");
    cx.simulate_keystrokes("cmd-,");
    canvas.read_with(cx, |canvas, cx| {
        assert!(canvas.setup.is_open());
        assert_eq!(canvas.entry_text(cx), "Text");
    });
    cx.simulate_keystrokes("escape backspace");
    canvas.read_with(cx, |canvas, cx| {
        assert!(canvas.index_of("placed").is_some());
        assert_eq!(canvas.entry_text(cx), "Tex");
    });
}

#[gpui::test]
fn delete_cannot_reach_a_card_behind_the_new_book_form(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.active = Some("placed".into());
        canvas.open_entry(window, cx);
        window.focus(&canvas.focus, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    canvas.read_with(cx, |canvas, _| assert!(canvas.index_of("placed").is_some()));
}

#[gpui::test]
fn closing_the_share_menu_leaves_the_new_book_ready_to_type_in(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.toggle_menu(Menu::Share, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-n");
    let form = cx.update(|window, cx| window.focused(cx).unwrap());
    cx.simulate_mouse_down(
        gpui::point(gpui::px(10.), gpui::px(60.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    canvas.update_in(cx, |canvas, window, _| {
        assert!(canvas.library.has_entry() && canvas.menu.is_none());
        assert!(form.is_focused(window));
    });
}

#[gpui::test]
fn the_new_book_gets_the_keyboard_back_when_a_focused_control_disappears(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.open_entry(window, cx);
        canvas.paste_for_test("", window, cx);
    });
    cx.run_until_parked();
    let field = cx.update(|window, cx| window.focused(cx).unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.keep_keyboard(window, cx));
    assert!(cx.update(|window, _| field.is_focused(window)));
}

#[gpui::test]
fn dialogs_replace_search_and_shortcuts_and_get_the_keyboard_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    canvas.update(cx, |canvas, _| canvas.active = Some("placed".into()));
    for dialog in ["cmd-,", "cmd-n"] {
        for panel in ["cmd-f", "cmd-/"] {
            canvas.update(cx, |canvas, _| canvas.setup.is_ready = Some(true));
            cx.simulate_keystrokes(panel);
            if panel == "cmd-f" {
                cx.simulate_input("words");
            }
            cx.simulate_keystrokes(dialog);
            canvas.read_with(cx, |canvas, _| {
                assert!(canvas.palette.is_none() && canvas.shortcuts.is_none(), "{panel} stayed over {dialog}");
                assert!(if dialog == "cmd-," { canvas.setup.is_open() } else { canvas.library.has_entry() });
            });
            let focus = cx.update(|window, cx| window.focused(cx).unwrap());
            for keys in ["cmd-shift-p", "cmd-/ cmd-shift-p", "cmd-shift-p cmd-/"] {
                cx.simulate_keystrokes(keys);
                assert!(canvas.read_with(cx, |canvas, _| canvas.palette.is_some() ^ canvas.shortcuts.is_some()));
                cx.simulate_keystrokes("escape");
                assert!(cx.update(|window, _| focus.is_focused(window)), "{keys} over {dialog}");
            }
            cx.simulate_keystrokes("escape");
            assert!(canvas.read_with(cx, |canvas, _| !canvas.is_behind() && canvas.palette.is_none() && canvas.shortcuts.is_none()));
        }
    }
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("Settings");
    cx.simulate_keystrokes("enter");
    assert!(canvas.read_with(cx, |canvas, _| canvas.setup.is_open() && canvas.palette.is_none()));
}

#[gpui::test]
fn a_new_book_is_forgotten_when_its_window_closes_before_it_is_shown(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("late.md");
    std::fs::write(&path, "Late").unwrap();
    let count = || std::fs::read_dir(store.folder().join("books")).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|ending| ending == "canvas")).count();
    let before = count();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
    // The file is read and laid out, and the canvas has not taken it yet.
    while count() == before {
        assert!(cx.executor().tick());
    }
    canvas.update(cx, |canvas, _| canvas.library.end());
    cx.run_until_parked();
    assert_eq!((count(), store.drafts()), (before, vec![]));
    assert!(store.preferences().get(OPENING).is_none());
}

#[gpui::test]
fn a_book_that_is_not_wanted_any_more_while_it_is_read_is_forgotten(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    std::fs::write(store.folder().join("river.canvas"), include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    type Make = fn(&Store) -> Result<Book>;
    let new: Make = |store| ingest::save(store, Book::new("Title", "Text", None));
    let file: Make = |store| store.open_file(&store.folder().join("river.canvas"));
    // Something else is opened while the book is read, or not.
    let mut left = |from: Origin, make: Make, is_left: bool| {
        let (wanted, made) = (Arc::new(std::sync::Mutex::new(None::<Arc<()>>)), Arc::new(std::sync::Mutex::new(String::new())));
        let (held, id) = (wanted.clone(), made.clone());
        canvas.update_in(cx, |canvas, window, cx| {
            let read = move |store: &Store, _: &dyn Fn(String)| {
                let book = make(store)?;
                *id.lock().unwrap() = book.id.clone();
                if is_left {
                    held.lock().unwrap().take();
                }
                Ok(book)
            };
            canvas.load_now("Opening…", from, read, window, cx);
            let loading = canvas.library.loading.as_mut().unwrap();
            *wanted.lock().unwrap() = Some(std::mem::replace(&mut loading.1, Arc::new(())));
        });
        cx.run_until_parked();
        let id = made.lock().unwrap().clone();
        let is_shown = canvas.read_with(cx, |canvas, _| canvas.has_book(&id));
        if is_shown {
            give_file(&canvas, cx);
        }
        (is_shown, store.exists(&id))
    };
    assert_eq!(left(Origin::File, new, true), (false, false));
    assert_eq!(left(Origin::Known, new, true), (false, true), "the app had it before");
    assert_eq!(left(Origin::File, file, true), (false, true));
    assert_eq!(left(Origin::File, new, false), (true, true));
}

#[test]
fn a_person_sees_the_file_even_if_another_book_took_its_place() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(&path, include_bytes!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let old = store.open_file(&path).unwrap().id;
    store.tidy();
    std::fs::write(&path, include_str!("../../../tests/fixtures/corpus/05-deep-lineage.canvas")).unwrap();
    assert_eq!(open_saved(&store, &old).unwrap().title, "Deep lineage");
    assert!(open_saved(&store, "nobody").is_err());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_book_opens_with_the_card_that_an_agent_is_still_saving() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(&path, include_bytes!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let mut book = store.open_file(&path).unwrap();
    for by_path in [true, false] {
        let turn = store.wait_for_turn().unwrap();
        let (own, file, id) = (store.clone(), path.clone(), book.id.clone());
        let opening = std::thread::spawn(move || if by_path { ingest::open(&own, &file, &|_| {}) } else { open_saved(&own, &id) }.unwrap());
        std::thread::sleep(std::time::Duration::from_millis(100));
        book.title = format!("By path {by_path}");
        store.save(&book, &ids::now().into()).unwrap();
        drop(turn);
        assert_eq!(opening.join().unwrap().title, book.title);
    }
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_book_shows_the_card_that_an_agent_adds_while_it_is_laid_out(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let (turn, agent) = (Arc::new(std::sync::Mutex::new(None)), store.clone());
    let held = turn.clone();
    // The agent has heard that nobody has the book, and is still writing when its cards are ready.
    let read = move |store: &Store, _: &dyn Fn(String)| {
        let book = store.open_file(&path)?;
        let own_turn = store.wait_for_turn()?;
        let mut newer = book.clone();
        newer.title = "Newer".into();
        *held.lock().unwrap() = Some(std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            agent.save(&newer, &ids::now().into()).unwrap();
            drop(own_turn);
        }));
        Ok(book)
    };
    canvas.update_in(cx, |canvas, window, cx| canvas.load_now("Opening…", Origin::File, read, window, cx));
    cx.run_until_parked();
    turn.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(title(&canvas, cx).as_deref(), Some("Newer"));
}

#[gpui::test]
fn words_typed_at_any_moment_of_the_opening_stay_in_the_form(cx: &mut TestAppContext) {
    for moment in 0.. {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.setup.is_ready = Some(true);
            canvas.new_document(window, cx);
            canvas.paste_for_test("# Mills", window, cx);
            canvas.submit(window, cx);
        });
        (0..moment).for_each(|_| _ = cx.executor().tick());
        if title(&canvas, cx).as_deref() == Some("Mills") {
            assert!(moment > 3, "there were moments to type in");
            break;
        }
        canvas.update_in(cx, |canvas, window, cx| canvas.paste_for_test("Another thought", window, cx));
        cx.run_until_parked();
        assert!(canvas.read_with(cx, |canvas, cx| canvas.entry_text(cx) == "Another thought"), "moment {moment}");
    }
}

#[gpui::test]
fn opening_a_shared_file_again_does_not_ask_its_question(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let asked = ingest::save(&store, ingest::ask("Why is the sea salty?").unwrap()).unwrap();
    let path = store.folder().join("shared.canvas");
    std::fs::write(&path, store.export(&asked.id).unwrap()).unwrap();
    store.delete(&asked.id).unwrap();
    let id = store.open_file(&path).unwrap().id;
    canvas.update_in(cx, |canvas, window, cx| canvas.open_known(&id, window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.has_book(&id) && canvas.running.is_empty()));
}
