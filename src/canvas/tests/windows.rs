//! Several windows, each with its own book.

use super::*;
use crate::window;
use gpui::WindowHandle;

/// Another window of the same app, as `window::open` makes it, with a saved book or without one.
fn another(first: &Entity<Canvas>, book: Option<&str>, cx: &mut VisualTestContext) -> WindowHandle<Canvas> {
    let store = store_of(first, cx);
    let window = cx.add_window(|_, cx| Canvas::new(store.clone(), Saver::new(store, |_| {}), cx));
    if let Some(book) = book {
        let book = store_of(first, cx).load(book).unwrap().unwrap();
        let _ = cx.update(|_, cx| window.update(cx, |canvas, window, cx| {
            let cards = card::read_cards(&book, cx.text_system());
            canvas.show(book, cards, window, cx);
        }));
    }
    cx.run_until_parked();
    window
}

fn store_of_canvas(canvas: &Canvas) -> std::path::PathBuf {
    canvas.store.folder().join("Documents")
}

/// Saves a book that no window shows.
fn save(id: &str, canvas: &Entity<Canvas>, cx: &VisualTestContext) {
    let mut book = Book::new(id, "Text", None);
    book.id = id.to_string();
    store_of(canvas, cx).save(&book, &book.updated_at).unwrap();
}

fn shown(window: WindowHandle<Canvas>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| window.read(cx).unwrap().book.as_ref().map(|book| book.id.clone()))
}

#[gpui::test]
fn a_book_is_never_open_in_two_windows(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    save("other", &canvas, cx);
    let second = another(&canvas, Some("other"), cx);
    let own = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    canvas.update_in(cx, |canvas, window, cx| canvas.open_known("other", window, cx));
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.has_book(&own)), "this window keeps its book");
    assert_eq!(cx.update(|_, cx| window::front(cx).map(|window| window.window_id())), Some(second.window_id()), "the other one comes to the front");
    // Closing the window lets go of the book, so it can be opened here.
    let _ = cx.update(|_, cx| second.update(cx, |canvas, window, cx| {
        canvas.close(window, cx);
        window.remove_window();
    }));
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.save_book_to(store_of_canvas(canvas).join("own.canvas"), window, cx).detach();
    });
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_known("other", window, cx));
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.has_book("other")));
}

#[gpui::test]
fn a_file_is_changed_in_its_place_and_open_only_once(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("river.canvas.d/river.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"nodes":[{"id":"a","type":"text","text":"River","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.add_note(0, None, "Wet", true, cx);
        canvas.save_soon(false, cx);
        canvas.save_book(window, cx);
    });
    cx.run_until_parked();
    assert!(std::fs::read_to_string(&path).unwrap().contains("Wet"));
    // It is in the command palette of every window.
    TestAppContext::update(cx, crate::menu_bar::install);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("river");
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.found_commands()), ["Open river.canvas"]);
    cx.simulate_keystrokes("escape");
    // Another window does not open it a second time.
    let second = another(&canvas, None, cx);
    assert_eq!((store.book_at(&path).as_ref(), store.open_file(&path).unwrap().id.as_str()), (Some(&id), id.as_str()));
    let _ = TestAppContext::update(cx, |cx| second.update(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx)));
    cx.run_until_parked();
    assert_eq!((shown(second, cx), canvas.read_with(cx, |canvas, _| canvas.has_book(&id))), (None, true));
}

#[gpui::test]
fn agents_work_on_the_books_of_all_windows(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas, cx) = open(cx);
    save("other", &canvas, cx);
    let second = another(&canvas, Some("other"), cx);
    let own = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let (connection, _calls) = connection(1);
    for (id, book) in [(1, own.as_str()), (2, "other")] {
        let call = Message::Call { id, name: "open".into(), args: json!({ "book_id": book }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message: call }, cx));
        cx.run_until_parked();
    }
    let has_agent = |cx: &mut VisualTestContext| [cx.update(|_, cx| canvas.read(cx).pdfs.agent), cx.update(|_, cx| second.read(cx).unwrap().pdfs.agent)];
    assert_eq!(has_agent(cx), [Some(false); 2], "each window knows its agent");
    // The question goes to the agent in the window that is not in front, and both documents come back from every call.
    let _ = cx.update(|_, cx| second.update(cx, |canvas, window, cx| canvas.ask(0, None, "Why?", None, window, cx)));
    TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message: Message::Gone }, cx));
    cx.run_until_parked();
    assert_eq!(has_agent(cx), [None; 2]);
    assert_eq!((canvas.read_with(cx, |canvas, _| canvas.has_book(&own)), shown(second, cx).as_deref()), (true, Some("other")));
}

#[gpui::test]
fn a_setting_changes_every_window(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let second = another(&canvas, None, cx);
    let was_dark = |cx: &mut VisualTestContext| cx.update(|_, cx| second.read(cx).unwrap().shown(cx).is_dark);
    assert!(!was_dark(cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_theme(window, cx));
    assert!(was_dark(cx));
}

#[gpui::test]
fn a_book_without_a_file_is_not_left_without_a_word(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let own = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let store = store_of(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.save_soon(false, cx);
        canvas.save_book(window, cx);
    });
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    let path = store.folder().join("sea.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    std::fs::write(&path, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    let go = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx));
        cx.run_until_parked();
    };
    go(cx);
    assert_eq!(cx.pending_prompt().unwrap().0, "Do you want to keep “Root”?");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.has_book(&own)) && store.drafts() == [own.clone()]);
    go(cx);
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none() && canvas.book.as_ref().unwrap().nodes.contains_key("a")));
    assert!(store.drafts().is_empty());
    // So is a book whose file another app has taken away.
    std::fs::rename(&path, store.folder().join("away")).unwrap();
    std::fs::remove_file(store.folder().join("away")).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path("/nowhere.md".into(), window, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path.clone(), window, cx).detach());
    cx.run_until_parked();
    // A book with a file goes without a question and leaves no working copy.
    let sea = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    assert!(!cx.has_pending_prompt());
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    assert!(!store.folder().join(format!("books/{sea}.canvas")).exists() && path.exists());
}

#[gpui::test]
fn a_window_without_a_book_offers_the_last_files(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let path = store_of(&canvas, cx).folder().join("river.canvas");
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(path.clone(), window, cx).detach());
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    cx.run_until_parked();
    let names = canvas.read_with(cx, |canvas, cx| canvas.shown(cx).recent.iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>());
    assert_eq!(names, ["river.canvas"]);
    // The File menu and this list open it with the same words.
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().title.clone()), "Root");
}

#[gpui::test]
fn concurrent_windows(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let second = another(&canvas, None, cx);
    let store = store_of(&canvas, cx);
    let path = store.folder().join("river.canvas");
    std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
    let own = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx));
    TestAppContext::update(cx, |cx| second.update(cx, |canvas, window, cx| canvas.open_path(path.clone(), window, cx))).unwrap();
    cx.run_until_parked();
    let id = store.book_at(&path).unwrap();
    let first = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let other = shown(second, cx);
    assert!((first == id && other.is_none()) || (first == own && other.as_ref() == Some(&id)));
    assert!(TestAppContext::update(cx, |cx| window::front(cx).unwrap().read(cx).unwrap().has_book(&id)));
}

#[gpui::test]
fn failed_save_needs_answer(cx: &mut TestAppContext) {
    use std::{fs, os::unix::fs::PermissionsExt};
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.read_with(cx, |canvas, _| {
        let homes = canvas.store.folder().join("books/homes");
        let permissions = homes.metadata().unwrap().permissions();
        fs::set_permissions(&homes, fs::Permissions::from_mode(0o555)).unwrap();
        let mut book = canvas.book.clone().unwrap();
        book.title = "Unsaved".into();
        canvas.saver.save(book, false);
        assert!(canvas.saver.flush().is_some());
        let needs_answer = canvas.needs_answer();
        fs::set_permissions(homes, permissions).unwrap();
        assert!(needs_answer);
        assert!(!canvas.needs_answer());
    });
}

#[gpui::test]
fn the_question_on_closing_says_why_the_file_does_not_have_everything(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let file = store.folder().join("own.canvas");
    let ask = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.let_go(window, cx).detach());
        let detail = cx.pending_prompt().unwrap().1;
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        detail
    };
    // More files than a book can have, so it cannot be saved.
    let id = store.book_at(&file).unwrap();
    (0..201).for_each(|at| store.replace_asset(&id, &format!("{at}.png"), b"picture").unwrap());
    canvas.update(cx, |canvas, cx| canvas.save_soon(false, cx));
    assert!(ask(cx).starts_with("Its last changes could not be saved in its file."));
    std::fs::write(&file, "Theirs").unwrap();
    assert!(ask(cx).starts_with("Another app has changed, moved or deleted its file."));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn an_edit_after_save_as_reaches_the_chosen_file(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let path = store_of(&canvas, cx).folder().join("own.canvas");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.save_book_to(path.clone(), window, cx).detach();
        canvas.book.as_mut().unwrap().title = "Later".into();
        canvas.save_soon(false, cx);
        canvas.save();
        assert!(canvas.saver.flush().is_none());
    });
    cx.run_until_parked();
    assert_eq!(crate::book::portable::import(&std::fs::read_to_string(path).unwrap()).unwrap().0.title, "Later");
}

fn start_note_with_unsaved_picture(canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>) -> Entity<Composer> {
    canvas.start_note(point(px(20.), px(700.)), window, cx);
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas.store.put_asset(&canvas.book.as_ref().unwrap().id, &picture.name, b"taken").unwrap();
    let field = canvas.writing_in().unwrap();
    field.update(cx, |field, _| field.pictures.push(picture));
    field
}

#[gpui::test]
fn a_note_with_unsaved_pictures_keeps_the_window_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let field = start_note_with_unsaved_picture(canvas, window, cx);
        assert!(!futures::executor::block_on(canvas.let_go(window, cx)));
        assert!(!canvas.may_close(window, cx));
        assert_eq!(canvas.writing_in(), Some(field));
    });
}

#[gpui::test]
fn quitting_saves_the_book_even_when_a_picture_cannot_be_saved(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas.update_in(cx, |canvas, window, cx| {
        let id = canvas.book.as_ref().unwrap().id.clone();
        canvas.add_note(0, None, "Keep this", true, cx);
        canvas.start_note(point(px(300.), px(700.)), window, cx);
        // A picture with this name is already on disk.
        canvas.store.put_asset(&id, &picture.name, &picture.bytes).unwrap();
        canvas.writing_in().unwrap().update(cx, |field, _| field.pictures.push(picture));
        assert!(!canvas.may_close(window, cx));
        assert!(canvas.writing_in().is_some());
        canvas.close(window, cx);
        assert!(canvas.store.load(&id).unwrap().is_some_and(|book| book.nodes.values().any(|node| node.markdown == "Keep this")));
    });
}

#[gpui::test]
fn a_skipped_draft_opens_only_when_the_person_asks(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    save("draft", &canvas, cx);
    library::note_opening(&store, "draft").unwrap();
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        window::open(window::Source::Book("draft".into()), cx).detach();
    });
    cx.run_until_parked();
    let other = cx.update(|_, cx| window::front(cx).unwrap());
    assert_eq!(shown(other, cx), None);
    // Looking for books without a file offers it in the same window.
    let store = store_of(&canvas, cx);
    let looking = TestAppContext::update(cx, |cx| cx.spawn(async move |cx| window::open_drafts(&store, cx).await));
    cx.run_until_parked();
    drop(looking);
    assert_eq!(cx.update(|_, cx| window::all(cx).len()), 2);
    cx.update(|_, cx| other.update(cx, |canvas, window, cx| canvas.press_toast(window, cx)).unwrap());
    cx.run_until_parked();
    assert_eq!(shown(other, cx).as_deref(), Some("draft"));
}

/// The agent asks to see its book again. The cards are still being laid out when this returns.
fn show_again(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) -> Book {
    use crate::mcp::{Event, Message, connection};
    let (connection, _calls) = connection(1);
    let book = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    let ask = |id, cx: &mut VisualTestContext| {
        let message = Message::Call { id, name: "open".into(), args: json!({ "book_id": book.id, "focus": true }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message }, cx));
    };
    ask(1, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    ask(2, cx);
    book
}

#[gpui::test]
fn an_agent_uses_the_window_that_opened_its_book_during_layout(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let second = another(&canvas, None, cx);
    let book = show_again(&canvas, cx);
    let id = book.id.clone();
    TestAppContext::update(cx, |cx| second.update(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    })).unwrap();
    cx.run_until_parked();
    assert_eq!(shown(second, cx), Some(id));
    assert!(canvas.read_with(cx, |canvas, _| canvas.book.is_none()));
}

#[gpui::test]
fn an_agent_leaves_words_typed_during_layout_in_the_new_book_form(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    TestAppContext::update(cx, |cx| window::prepare(store, cx));
    let book = show_again(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Keep this", window, cx);
    });
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.library.has_entry() && canvas.book.is_none()));
    assert!(cx.update(|_, cx| window::showing(&book.id, cx).is_some()));
}

#[gpui::test]
fn an_agent_waits_for_another_window_while_a_question_is_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    TestAppContext::update(cx, |cx| window::prepare(store, cx));
    let book = show_again(&canvas, cx);
    canvas.update(cx, |canvas, _| canvas.is_asking = true);
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.book.is_none()));
    assert!(cx.update(|_, cx| window::showing(&book.id, cx).is_some()));
}

#[gpui::test]
fn the_new_book_form_keeps_its_words_until_the_person_discards_them(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Keep this", window, cx);
    });
    cx.simulate_keystrokes("cmd-n");
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(canvas.has_entry_text(cx));
        assert!(!canvas.may_close(window, cx));
    });
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(canvas.has_entry_text(cx));
        canvas.open_path(store_of_canvas(canvas).join("other.canvas"), window, cx);
    });
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(!canvas.read_with(cx, |canvas, cx| canvas.has_entry_text(cx)));
}

#[gpui::test]
fn the_canvas_commands_wait_until_the_form_is_closed(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.is_action_available(&commands::Tidy, cx));
        assert!(!window.is_action_available(&commands::NewNote, cx));
        assert!(!window.is_action_available(&commands::ZoomToFit, cx));
        assert!(window.is_action_available(&commands::Save, cx));
    });
}

#[gpui::test]
fn window_requests_open_in_order_and_skip_books_already_shown(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    save("first", &canvas, cx);
    save("second", &canvas, cx);
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        for id in ["first", "second", "first"] {
            window::open(window::Source::Book(id.into()), cx).detach();
        }
        // A click on the Dock icon while a window opens needs no other one.
        window::open(window::Source::Last, cx).detach();
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(window::showing("second", cx).is_some());
        assert_eq!(window::all(cx).len(), 3);
        assert!(window::front(cx).unwrap().read(cx).unwrap().has_book("first"));
    });
}

#[gpui::test]
fn a_save_leaves_the_file_alone_when_a_picture_cannot_be_kept(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        start_note_with_unsaved_picture(canvas, window, cx);
        canvas.toasts.clear();
        canvas.save_book(window, cx);
        canvas.save_book_as(window, cx);
        let path = canvas.store.folder().join("missing.canvas");
        canvas.save_book_to(path.clone(), window, cx).detach();
        canvas.saver.flush();
        assert!(!path.exists());
    });
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| !canvas.toasts.iter().any(|toast| toast.starts_with("Saved "))));
}

#[gpui::test]
fn words_typed_while_a_file_opens_still_need_an_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let path = store_of(&canvas, cx).folder().join("other.md");
    std::fs::write(&path, "Other").unwrap();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.open_path(path, window, cx);
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Keep this", window, cx);
    });
    cx.run_until_parked();
    assert!(cx.pending_prompt().is_some());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, cx| canvas.has_entry_text(cx)));
}

#[gpui::test]
fn quitting_checks_windows_opened_while_someone_answers(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let other = another(&canvas, None, cx);
    cx.update(|_, cx| other.update(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Later", window, cx);
    }).unwrap());
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("After answering", window, cx);
    });
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, cx| canvas.has_entry_text(cx)));
}

#[gpui::test]
fn logout_brings_the_form_back_once_until_it_is_discarded(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Remember me", window, cx);
        canvas.close(window, cx);
        window.remove_window();
    });
    TestAppContext::update(cx, |cx| window::prepare(store.clone(), cx));
    let restore = |cx: &mut VisualTestContext| {
        let store = store.clone();
        TestAppContext::update(cx, |cx| cx.spawn(async move |cx| window::open_drafts(&store, cx).await).detach());
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
    };
    restore(cx);
    restore(cx);
    TestAppContext::update(cx, |cx| {
        assert_eq!(window::all(cx).len(), 1);
        let other = window::front(cx).unwrap();
        other.update(cx, |canvas, window, cx| {
            assert!(canvas.has_entry_text(cx));
            canvas.close_entry(window, cx);
        }).unwrap();
    });
    TestAppContext::update(cx, |cx| window::prepare(store.clone(), cx));
    restore(cx);
    assert_eq!(TestAppContext::update(cx, |cx| window::all(cx).len()), 1);
    assert!(!TestAppContext::update(cx, |cx| window::front(cx).unwrap().read(cx).unwrap().has_entry_text(cx)));
}

#[gpui::test]
fn a_reader_behind_the_form_ignores_reader_commands(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.read_card_at_hand(window, cx);
        assert!(canvas.reader.is_shown);
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        assert!(!window.is_action_available(&commands::ReadOrReturn, cx));
        assert!(!window.is_action_available(&commands::Source, cx));
        assert!(!window.is_action_available(&commands::Alone, cx));
        assert!(!window.is_action_available(&commands::NextMark, cx));
        assert!(!window.is_action_available(&commands::LastMark, cx));
        assert!(window.is_action_available(&commands::SaveAs, cx));
    });
}

#[gpui::test]
fn a_window_opens_the_file_saved_after_the_cards_were_laid_out(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    let saver = Saver::new(store.clone(), |_| {});
    let mut book = Book::new("Before", "Text", None);
    saver.save_to(book.clone(), store.folder().join("another.canvas")).recv().unwrap().unwrap();
    let read = store.load(&book.id).unwrap().unwrap();
    let cards = cx.update(|_, cx| card::read_cards(&read, cx.text_system()));
    book.title = "Newer".into();
    store.save(&book, &book.updated_at).unwrap();
    saver.release(&book.id);
    assert!(saver.flush().is_none());
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        window::open(window::Source::Ready(Box::new((read, cards))), cx).detach();
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let other = window::showing(&book.id, cx).unwrap();
        assert_eq!(other.read(cx).unwrap().book.as_ref().unwrap().title, "Newer");
    });
}

#[gpui::test]
fn saving_without_edits_warns_when_the_file_is_gone(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    std::fs::remove_file(store_of(&canvas, cx).folder().join("own.canvas")).unwrap();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.toasts.clear();
        canvas.save_book(window, cx);
    });
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with("Your last change is not saved yet. own.canvas was moved or deleted. Choose Save As"))));
}

#[gpui::test]
fn a_form_from_the_last_run_comes_back_in_the_empty_window(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let store = store_of(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.book = None;
        canvas.setup.is_ready = Some(true);
        canvas.new_document(window, cx);
        canvas.paste_for_test("Half a thought", window, cx);
        canvas.keep_entry(cx);
        canvas.library = Default::default();
    });
    let looking = TestAppContext::update(cx, |cx| {
        window::prepare(store.clone(), cx);
        cx.spawn(async move |cx| window::open_drafts(&store, cx).await)
    });
    cx.run_until_parked();
    drop(looking);
    assert_eq!(cx.update(|_, cx| window::all(cx).len()), 1);
    assert!(canvas.read_with(cx, |canvas, cx| canvas.has_entry_text(cx)));
}

#[gpui::test]
fn an_edit_that_cannot_be_saved_gets_the_keyboard_back_after_search(cx: &mut TestAppContext) {
    for dialog in ["cmd-,", "cmd-n"] {
        let (canvas, cx) = open(cx);
        let field = canvas.update_in(cx, |canvas, window, cx| {
            canvas.setup.is_ready = Some(true);
            start_note_with_unsaved_picture(canvas, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_input("Keep these words");
        cx.simulate_keystrokes("cmd-f");
        assert!(canvas.read_with(cx, |canvas, _| canvas.palette.is_some()));
        cx.simulate_keystrokes(dialog);
        canvas.update_in(cx, |canvas, window, cx| {
            assert!(field.focus_handle(cx).contains_focused(window, cx));
            assert_eq!(field.read(cx).draft(cx), "Keep these words");
            assert!(!canvas.is_behind() && canvas.palette.is_none());
        });
    }
}

#[gpui::test]
fn command_s_finishes_a_save_that_failed_before(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let own = store.folder().join("own.canvas");
    let id = store.book_at(&own).unwrap();
    // A file is not a folder, so nothing can be saved in it.
    canvas.update_in(cx, |canvas, window, cx| canvas.save_book_to(own.join("x.canvas"), window, cx).detach());
    cx.run_until_parked();
    assert!(!store.is_safe(&id));
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.toasts.clear();
        canvas.save_book(window, cx);
    });
    cx.run_until_parked();
    assert!(store.is_safe(&id));
    assert!(canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with("Saved own.canvas"))));
}

#[gpui::test]
fn deleting_deletes_only_the_book_that_the_question_was_about(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    save("other", &canvas, cx);
    let store = store_of(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.let_go(window, cx).detach());
    assert!(cx.has_pending_prompt());
    canvas.update_in(cx, |canvas, window, cx| {
        let other = store.load("other").unwrap().unwrap();
        let cards = card::read_cards(&other, cx.text_system());
        canvas.show(other, cards, window, cx);
    });
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.has_book("other") && canvas.saver.flush().is_none()));
    assert!(store.exists("other"));
}

#[gpui::test]
fn a_book_saved_as_a_web_page_still_needs_an_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let folder = store_of(&canvas, cx).folder().to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    let mut leave = |name: &str| {
        let leaving = canvas.update_in(cx, |canvas, window, cx| {
            let id = canvas.book.as_ref().unwrap().id.clone();
            let saving = canvas.save_book_to(folder.join(name), window, cx);
            canvas.settled_after(saving, id, cx)
        });
        cx.run_until_parked();
        futures::FutureExt::now_or_never(leaving).unwrap()
    };
    assert_eq!(["page.html", "book.canvas"].map(&mut leave), [false, true]);
}

#[gpui::test]
fn a_book_that_leaves_the_screen_stays_for_its_agent(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let id = store.book_at(&store.folder().join("own.canvas")).unwrap();
    let copy = store.folder().join(format!("books/{id}.canvas"));
    let (connection, _calls) = connection(1);
    let message = Message::Call { id: 1, name: "open".into(), args: json!({ "book_id": id }) };
    TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.show_nothing(window, cx));
    canvas.read_with(cx, |canvas, _| assert!(canvas.book.is_none() && canvas.saver.flush().is_none()));
    assert!(copy.exists());
}

#[gpui::test]
fn cancel_ends_quitting(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt() && canvas.read_with(cx, |canvas, _| canvas.book.is_some()));
}

/// Opens a file, lets another app change it, and opens it again. Returns the file, the first id and the question.
fn open_after_a_change(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) -> (std::path::PathBuf, String, String) {
    give_file(canvas, cx);
    let file = store_of(canvas, cx).folder().join("sea.canvas");
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Ocean","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    (file, id, cx.pending_prompt().unwrap().0)
}

fn root_text(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> String {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes["a"].markdown.clone())
}

fn retitle(canvas: &mut Canvas, title: &str, cx: &mut Context<Canvas>) {
    canvas.book.as_mut().unwrap().title = title.into();
    canvas.save_soon(false, cx);
    canvas.save();
}

#[gpui::test]
fn opening_a_file_that_another_app_changed_asks_before_it_shows_the_new_version(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (file, first, question) = open_after_a_change(&canvas, cx);
    let store = store_of(&canvas, cx);
    assert_eq!(question, "Another app changed “sea.canvas”. Do you want to show the new version?");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!((root_text(&canvas, cx).as_str(), cx.has_pending_prompt()), ("Sea", false));
    // Words that could not reach the changed file go with the old version, because the person said so.
    canvas.update(cx, |canvas, cx| retitle(canvas, "Mine", cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Show New Version");
    cx.run_until_parked();
    assert_eq!((root_text(&canvas, cx).as_str(), cx.has_pending_prompt()), ("Ocean", false));
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    assert!(!store.exists(&first) && store.drafts().is_empty());
    // It is an ordinary open file from now on.
    canvas.update(cx, |canvas, cx| retitle(canvas, "Later", cx));
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    assert!(std::fs::read_to_string(file).unwrap().contains("Later"));
}

#[gpui::test]
fn words_written_while_the_new_version_is_read_still_need_an_answer(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.is_asking = false;
        canvas.show_new_version(file.clone(), window, cx);
        retitle(canvas, "Typed meanwhile", cx);
    });
    cx.run_until_parked();
    assert!(std::fs::read_to_string(&file).unwrap().contains("Ocean"), "the old version never gets into the changed file");
    canvas.read_with(cx, |canvas, _| assert!(canvas.has_book(&first)));
    assert_eq!((canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().title.clone()).as_str(), cx.has_pending_prompt()), ("Typed meanwhile", true));
}

#[gpui::test]
fn a_new_version_that_cannot_be_read_leaves_the_old_one_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas, cx);
    std::fs::write(&file, "Not a canvas").unwrap();
    cx.simulate_prompt_answer("Show New Version");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert!(canvas.has_book(&first) && canvas.saver.flush().is_none()));
    assert!(store_of(&canvas, cx).exists(&first));
    assert_eq!((root_text(&canvas, cx).as_str(), std::fs::read_to_string(file).unwrap().as_str()), ("Sea", "Not a canvas"));
}

#[gpui::test]
fn the_window_that_shows_a_changed_file_asks(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let second = another(&canvas, None, cx);
    let (file, first, _) = open_after_a_change(&canvas, cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    TestAppContext::update(cx, |cx| second.update(cx, |canvas, window, cx| canvas.open_path(file, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!((shown(second, cx), canvas.read_with(cx, |canvas, _| (canvas.has_book(&first), canvas.is_asking))), (None, (true, true)));
}

#[gpui::test]
fn a_book_that_arrives_leaves_the_keyboard_in_the_settings(cx: &mut TestAppContext) {
    for palette in [false, true] {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        let path = store_of(&canvas, cx).folder().join("other.md");
        std::fs::write(&path, "Other").unwrap();
        cx.simulate_keystrokes("cmd-, tab");
        let field = cx.update(|window, cx| window.focused(cx));
        canvas.update_in(cx, |canvas, window, cx| assert!(!canvas.setup.sheet().unwrap().focus_handle(cx).is_focused(window)));
        if palette {
            cx.simulate_keystrokes("cmd-shift-p");
        }
        canvas.update_in(cx, |canvas, window, cx| canvas.open_path(path, window, cx));
        cx.run_until_parked();
        canvas.update_in(cx, |canvas, window, cx| {
            assert_eq!(canvas.book.as_ref().unwrap().title, "other");
            assert_eq!(window.focused(cx), field, "the same field has it");
            // So does the sheet itself if that field is gone.
            for lost in [|canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>| canvas.give_back(None, window, cx), Canvas::keep_keyboard] {
                window.focus(&canvas.focus, cx);
                lost(canvas, window, cx);
                assert!(canvas.setup.sheet().unwrap().focus_handle(cx).is_focused(window));
            }
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!canvas.read_with(cx, |canvas, _| canvas.setup.is_open()));
    }
}

#[gpui::test]
fn the_new_version_of_a_file_without_changes_here_belongs_to_the_file(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas, cx);
    let store = store_of(&canvas, cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    // Moving the canvas while the file is read changes no words, so nobody is asked again.
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.show_new_version(file.clone(), window, cx);
        canvas.camera.x += 40.;
        canvas.save_soon(true, cx);
        canvas.save();
    });
    cx.run_until_parked();
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    assert_eq!((root_text(&canvas, cx).as_str(), cx.has_pending_prompt()), ("Ocean", false));
    canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
    assert_eq!((store.file_of(&id), store.is_safe(&id), store.exists(&first)), (Some(file.canonicalize().unwrap()), true, false));
}

#[gpui::test]
fn changes_that_cannot_be_read_any_more_are_told_once(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let file = store.folder().join("sea.canvas");
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    let id = store.open_file(&file).unwrap().id;
    let home = store.folder().join(format!("books/homes/{id}.json"));
    std::fs::write(&home, std::fs::read_to_string(&home).unwrap().replace(r#""is_behind":false"#, r#""is_behind":true"#)).unwrap();
    std::fs::write(store.folder().join(format!("books/{id}.canvas")), "{").unwrap();
    let mut told = || {
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.toasts.clear();
            canvas.show_nothing(window, cx);
            canvas.open_path(file.clone(), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(root_text(&canvas, cx), "Sea");
        canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with("Your last changes to this book could not be read.")))
    };
    assert_eq!([told(), told()], [true, false]);
}

#[gpui::test]
fn words_typed_in_the_form_during_a_slow_save_still_need_an_answer(cx: &mut TestAppContext) {
    for types in [false, true] {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        let (done, saved) = futures::channel::oneshot::channel();
        let leaving = canvas.update_in(cx, |canvas, window, cx| {
            canvas.setup.is_ready = Some(true);
            // The words that someone has sent are there while the old book is saved.
            canvas.new_document(window, cx);
            canvas.paste_for_test("Sent", window, cx);
            let saving = cx.spawn(async move |_, _| saved.await.unwrap());
            canvas.settled_after(saving, canvas.book.as_ref().unwrap().id.clone(), cx)
        });
        if types {
            canvas.update_in(cx, |canvas, window, cx| canvas.paste_for_test("Another question", window, cx));
        }
        done.send(true).unwrap();
        cx.run_until_parked();
        assert_eq!(futures::FutureExt::now_or_never(leaving).unwrap(), !types);
    }
}

#[gpui::test]
fn a_picture_that_does_not_fit_in_the_file_leaves_the_note_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    let id = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    (store.files(&id).unwrap().len()..200).for_each(|at| store.replace_asset(&id, &format!("{at}.png"), b"picture").unwrap());
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.toasts.clear();
        canvas.start_note_in_the_middle(window, cx);
        assert!(!canvas.save_pictures(&[picture], cx) && canvas.writing_in().is_some());
        assert!(canvas.toasts.iter().any(|toast| toast.starts_with("Couldn't save those images. A book can have at most 200 pictures")));
    });
    assert_eq!(store.files(&id).unwrap().len(), 200);
}

#[gpui::test]
fn a_card_added_at_any_moment_of_an_agents_opening_stays(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    for moment in 0.. {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        let store = store_of(&canvas, cx);
        let file = store.folder().join("river.canvas");
        // The windows of the moments before are still there.
        std::fs::write(&file, include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas").replace("corpus-empty", &format!("river-{moment}"))).unwrap();
        let id = store.open_file(&file).unwrap().id;
        store.tidy();
        let (connection, _calls) = connection(1);
        let message = Message::Call { id: 1, name: "open".into(), args: json!({ "book_id": id, "changes": { "title": "Renamed" } }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
        (0..moment).for_each(|_| _ = cx.executor().tick());
        // Another agent takes its turn, hears that nobody has the book, and adds a card to the file.
        let turn = store.turn_now();
        let is_open = cx.update(|_, cx| cx.global::<agent::Agents>().has(&id));
        let adds = turn.filter(|_| !is_open);
        let is_added = adds.is_some();
        if let Some(_turn) = adds {
            let mut book = store.load(&id).unwrap().unwrap();
            book.create(New { id: "card".into(), parent_id: Some(book.root_id.clone()), markdown: "Wet".into(), is_note: true, ..Default::default() }, "1").unwrap();
            store.save(&book, &book.updated_at).unwrap();
        }
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| assert!(canvas.saver.flush().is_none()));
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("Renamed"));
        assert_eq!(saved.contains("Wet"), is_added, "moment {moment}");
        if is_open {
            break;
        }
    }
}

/// Someone who holds the turn until the app has answered, as an agent does. The app answers on its main thread.
fn hold_turn(store: &Store) -> (std::sync::mpsc::Sender<()>, std::thread::JoinHandle<()>) {
    let (answer, answered) = std::sync::mpsc::channel();
    let (hold, held) = std::sync::mpsc::channel();
    let store = store.clone();
    let agent = std::thread::spawn(move || {
        let _turn = store.wait_for_turn().unwrap();
        hold.send(()).unwrap();
        let _ = answered.recv();
    });
    held.recv().unwrap();
    (answer, agent)
}

#[gpui::test]
fn closing_a_window_does_not_wait_for_an_agent(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let (answer, agent) = hold_turn(&store_of(&canvas, cx));
    let start = Instant::now();
    canvas.update_in(cx, |canvas, window, cx| canvas.close(window, cx));
    assert!(start.elapsed() < Duration::from_millis(1900));
    drop(answer);
    agent.join().unwrap();
}

#[gpui::test]
fn a_new_window_does_not_wait_for_an_agent(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    give_file(&canvas, cx);
    let store = store_of(&canvas, cx);
    cx.update(|_, cx| window::prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx));
    let file = store.folder().join("river.canvas");
    std::fs::write(&file, include_str!("../../../tests/fixtures/corpus/12-very-wide.canvas")).unwrap();
    let id = store.open_file(&file).unwrap().id;
    // The agent takes its turn while the window lays out the cards, and keeps it until the window is there.
    let (own, own_id) = (store.clone(), id.clone());
    let (answer, answered) = std::sync::mpsc::channel::<()>();
    let agent = std::thread::spawn(move || {
        while own.preferences().get(library::OPENING).is_none_or(|opening| *opening != *own_id) {
            std::thread::yield_now();
        }
        let _turn = own.wait_for_turn().unwrap();
        let _ = answered.recv();
    });
    cx.update(|_, cx| window::open(window::Source::Book(id.clone()), cx).detach());
    // The test runs the background on the same thread, so only the opening of the window itself counts.
    while cx.update(|_, cx| window::all(cx).len()) < 2 {
        let start = Instant::now();
        cx.executor().tick();
        // It would wait two seconds.
        assert!(start.elapsed() < Duration::from_millis(1900));
    }
    drop(answer);
    cx.run_until_parked();
    agent.join().unwrap();
    assert!(cx.update(|_, cx| window::showing(&id, cx).is_some()));
}

#[gpui::test]
fn a_book_that_opens_right_after_a_window_left_it_keeps_its_pictures(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    for by_agent in [true, false] {
        let (canvas, cx) = open(cx);
        give_file(&canvas, cx);
        let store = store_of(&canvas, cx);
        let saver = canvas.read_with(cx, |canvas, _| canvas.saver.clone());
        cx.update(|_, cx| window::prepare_windows(store.clone(), saver.clone(), cx));
        let (file, id) = (store.folder().join("river.canvas"), format!("river-{by_agent}"));
        std::fs::write(&file, include_str!("../../../tests/fixtures/corpus/04-assets-png-svg.canvas").replace("corpus-assets", &id)).unwrap();
        canvas.update_in(cx, |canvas, window, cx| canvas.open_path(file.clone(), window, cx));
        cx.run_until_parked();
        // The saver is still busy with something large when the window lets go of the book.
        let large = Book::new("Large", &"Many words. ".repeat(3_000_000), None);
        canvas.update_in(cx, |canvas, window, cx| {
            saver.save(large, false);
            canvas.show_nothing(window, cx);
        });
        let (connection, _calls) = connection(1);
        if by_agent {
            let message = Message::Call { id: 1, name: "open".into(), args: json!({ "book_id": id, "changes": { "title": "Renamed" } }) };
            TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
        } else {
            cx.update(|_, cx| window::open(window::Source::Book(id.clone()), cx).detach());
        }
        cx.run_until_parked();
        assert!(saver.flush().is_none());
        let (book, pictures) = crate::book::portable::import(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((book.title == "Renamed", pictures.len(), store.files(&id).unwrap().len()), (by_agent, 2, 2));
    }
}
