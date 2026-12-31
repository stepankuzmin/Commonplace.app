//! Several windows, each with its own canvas.

use super::*;
use crate::window;
use gpui::WindowHandle;

/// Another window of the same app, as `window::open` makes it, with a saved canvas or without one.
fn another(first: &Entity<CanvasView>, canvas: Option<&str>, cx: &mut VisualTestContext) -> WindowHandle<CanvasView> {
    let store = store_of(first, cx);
    let window = cx.add_window(|_, cx| CanvasView::new(store.clone(), Saver::new(store, |_| {}), cx));
    if let Some(canvas) = canvas {
        let canvas = store_of(first, cx).load(canvas).unwrap().unwrap();
        let _ = cx.update(|_, cx| window.update(cx, |canvas_view, window, cx| {
            let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
            canvas_view.show(canvas, cards, window, cx);
        }));
    }
    cx.run_until_parked();
    window
}

fn store_of_canvas_view(canvas_view: &CanvasView) -> std::path::PathBuf {
    canvas_view.store.folder().join("Documents")
}

/// Saves a canvas that no window shows.
fn save(id: &str, canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) {
    let mut canvas = Canvas::new(id, "Text", None);
    canvas.id = id.to_string();
    store_of(canvas_view, cx).save(&canvas, &canvas.updated_at).unwrap();
}

fn shown(window: WindowHandle<CanvasView>, cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| window.read(cx).unwrap().canvas.as_ref().map(|canvas| canvas.id.clone()))
}

#[gpui::test]
fn a_canvas_is_never_open_in_two_windows(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    save("other", &canvas_view, cx);
    let second = another(&canvas_view, Some("other"), cx);
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_known("other", window, cx));
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&own)), "this window keeps its canvas");
    assert_eq!(cx.update(|_, cx| window::front(cx).map(|window| window.window_id())), Some(second.window_id()), "the other one comes to the front");
    // Closing the window lets go of the canvas, so it can be opened here.
    let _ = cx.update(|_, cx| second.update(cx, |canvas_view, window, cx| {
        canvas_view.close(window, cx);
        window.remove_window();
    }));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_canvas_to(store_of_canvas_view(canvas_view).join("own.canvas"), window, cx).detach();
    });
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_known("other", window, cx));
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas("other")));
}

#[gpui::test]
fn a_file_is_changed_in_its_place_and_open_only_once(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("river.canvas.d/river.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"nodes":[{"id":"a","type":"text","text":"River","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.add_note(0, None, "Wet", true, cx);
        canvas_view.save_soon(false, cx);
        canvas_view.save_canvas(window, cx);
    });
    cx.run_until_parked();
    assert!(std::fs::read_to_string(&path).unwrap().contains("Wet"));
    // It is in the command palette of every window.
    TestAppContext::update(cx, crate::menu_bar::install);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("river");
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands()), ["Open river.canvas"]);
    cx.simulate_keystrokes("escape");
    // Another window does not open it a second time.
    let second = another(&canvas_view, None, cx);
    assert_eq!((store.canvas_at(&path).as_ref(), store.open_file(&path).unwrap().id.as_str()), (Some(&id), id.as_str()));
    let _ = TestAppContext::update(cx, |cx| second.update(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx)));
    cx.run_until_parked();
    assert_eq!((shown(second, cx), canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&id))), (None, true));
}

#[gpui::test]
fn agents_work_on_the_canvases_of_all_windows(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas_view, cx) = open(cx);
    save("other", &canvas_view, cx);
    let second = another(&canvas_view, Some("other"), cx);
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let (connection, _calls) = connection(1);
    for (id, canvas) in [(1, own.as_str()), (2, "other")] {
        let call = Message::Call { id, name: "open".into(), args: json!({ "canvas": canvas }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message: call }, cx));
        cx.run_until_parked();
    }
    let has_agent = |cx: &mut VisualTestContext| [cx.update(|_, cx| canvas_view.read(cx).pdfs.agent), cx.update(|_, cx| second.read(cx).unwrap().pdfs.agent)];
    assert_eq!(has_agent(cx), [Some(false); 2], "each window knows its agent");
    // The question goes to the agent in the window that is not in front, and both documents come back from every call.
    let _ = cx.update(|_, cx| second.update(cx, |canvas_view, window, cx| canvas_view.ask(0, None, "Why?", None, window, cx)));
    TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message: Message::Gone }, cx));
    cx.run_until_parked();
    assert_eq!(has_agent(cx), [None; 2]);
    assert_eq!((canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&own)), shown(second, cx).as_deref()), (true, Some("other")));
}

#[gpui::test]
fn a_setting_changes_every_window(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let second = another(&canvas_view, None, cx);
    let was_dark = |cx: &mut VisualTestContext| cx.update(|_, cx| second.read(cx).unwrap().shown(cx).is_dark);
    assert!(!was_dark(cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_theme(window, cx));
    assert!(was_dark(cx));
}

#[gpui::test]
fn a_canvas_without_a_file_is_not_left_without_a_word(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let store = store_of(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_soon(false, cx);
        canvas_view.save_canvas(window, cx);
    });
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    let path = store.folder().join("sea.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    std::fs::write(&path, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    let go = |cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx));
        cx.run_until_parked();
    };
    go(cx);
    assert_eq!(cx.pending_prompt().unwrap().0, "Do you want to keep “Root”?");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&own)) && store.drafts() == [own.clone()]);
    go(cx);
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none() && canvas_view.canvas.as_ref().unwrap().documents.contains_key("a")));
    assert!(store.drafts().is_empty());
    // So is a canvas whose file another app has taken away.
    std::fs::rename(&path, store.folder().join("away")).unwrap();
    std::fs::remove_file(store.folder().join("away")).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path("/nowhere.md".into(), window, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.save_canvas_to(path.clone(), window, cx).detach());
    cx.run_until_parked();
    // A canvas with a file goes without a question and leaves no working copy.
    let sea = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    assert!(!cx.has_pending_prompt());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    assert!(!store.folder().join(format!("books/{sea}.canvas")).exists() && path.exists());
}

#[gpui::test]
fn a_window_without_a_canvas_offers_the_last_files(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let path = store_of(&canvas_view, cx).folder().join("river.canvas");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.save_canvas_to(path.clone(), window, cx).detach());
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    cx.run_until_parked();
    let names = canvas_view.read_with(cx, |canvas_view, cx| canvas_view.shown(cx).recent.iter().map(|path| path.file_name().unwrap().to_string_lossy().into_owned()).collect::<Vec<_>>());
    assert_eq!(names, ["river.canvas"]);
    // The File menu and this list open it with the same words.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().title.clone()), "Root");
}

#[gpui::test]
fn concurrent_windows(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let second = another(&canvas_view, None, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("river.canvas");
    std::fs::copy("tests/fixtures/corpus/01-empty-root.canvas", &path).unwrap();
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx));
    TestAppContext::update(cx, |cx| second.update(cx, |canvas_view, window, cx| canvas_view.open_path(path.clone(), window, cx))).unwrap();
    cx.run_until_parked();
    let id = store.canvas_at(&path).unwrap();
    let first = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let other = shown(second, cx);
    assert!((first == id && other.is_none()) || (first == own && other.as_ref() == Some(&id)));
    assert!(TestAppContext::update(cx, |cx| window::front(cx).unwrap().read(cx).unwrap().has_canvas(&id)));
}

#[gpui::test]
fn failed_save_needs_answer(cx: &mut TestAppContext) {
    use std::{fs, os::unix::fs::PermissionsExt};
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        let homes = canvas_view.store.folder().join("books/homes");
        let permissions = homes.metadata().unwrap().permissions();
        fs::set_permissions(&homes, fs::Permissions::from_mode(0o555)).unwrap();
        let mut canvas = canvas_view.canvas.clone().unwrap();
        canvas.title = "Unsaved".into();
        canvas_view.saver.save(canvas, false);
        assert!(canvas_view.saver.flush().is_some());
        let needs_answer = canvas_view.needs_answer();
        fs::set_permissions(homes, permissions).unwrap();
        assert!(needs_answer);
        assert!(!canvas_view.needs_answer());
    });
}

#[gpui::test]
fn the_question_on_closing_says_why_the_file_does_not_have_everything(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let file = store.folder().join("own.canvas");
    let ask = |cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.let_go(window, cx).detach());
        let detail = cx.pending_prompt().unwrap().1;
        cx.simulate_prompt_answer("Cancel");
        cx.run_until_parked();
        detail
    };
    // More files than a canvas can have, so it cannot be saved.
    let id = store.canvas_at(&file).unwrap();
    (0..201).for_each(|at| store.replace_asset(&id, &format!("{at}.png"), b"picture").unwrap());
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.canvas.as_mut().unwrap().state.attachments.extend((0..201).map(|at| format!("{at}.png")));
        canvas_view.save_soon(false, cx);
    });
    assert!(ask(cx).starts_with("The last changes are not in its file."));
    std::fs::write(&file, "Theirs").unwrap();
    assert!(ask(cx).starts_with("Another app changed, moved or deleted its file."));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn an_edit_after_save_as_reaches_the_chosen_file(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let path = store_of(&canvas_view, cx).folder().join("own.canvas");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.save_canvas_to(path.clone(), window, cx).detach();
        canvas_view.canvas.as_mut().unwrap().title = "Later".into();
        canvas_view.save_soon(false, cx);
        canvas_view.save();
        assert!(canvas_view.saver.flush().is_none());
    });
    cx.run_until_parked();
    assert_eq!(crate::book::portable::import(&std::fs::read_to_string(path).unwrap()).unwrap().0.title, "Later");
}

fn start_note_with_unsaved_picture(canvas_view: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>) -> Entity<Composer> {
    canvas_view.start_note(point(px(20.), px(700.)), window, cx);
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas_view.store.put_asset(&canvas_view.canvas.as_ref().unwrap().id, &picture.name, b"taken").unwrap();
    let field = canvas_view.writing_in().unwrap();
    field.update(cx, |field, _| field.pictures.push(picture));
    field
}

#[gpui::test]
fn a_note_with_unsaved_pictures_keeps_the_window_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let field = start_note_with_unsaved_picture(canvas_view, window, cx);
        assert!(!futures::executor::block_on(canvas_view.let_go(window, cx)));
        assert!(!canvas_view.may_close(window, cx));
        assert_eq!(canvas_view.writing_in(), Some(field));
    });
}

#[gpui::test]
fn quitting_saves_the_canvas_even_when_a_picture_cannot_be_saved(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let id = canvas_view.canvas.as_ref().unwrap().id.clone();
        canvas_view.add_note(0, None, "Keep this", true, cx);
        canvas_view.start_note(point(px(300.), px(700.)), window, cx);
        // A picture with this name is already on disk.
        canvas_view.store.put_asset(&id, &picture.name, &picture.bytes).unwrap();
        canvas_view.writing_in().unwrap().update(cx, |field, _| field.pictures.push(picture));
        assert!(!canvas_view.may_close(window, cx));
        assert!(canvas_view.writing_in().is_some());
        canvas_view.close(window, cx);
        assert!(canvas_view.store.load(&id).unwrap().is_some_and(|canvas| canvas.documents.values().any(|document| document.markdown == "Keep this")));
    });
}

#[gpui::test]
fn a_skipped_draft_opens_only_when_the_person_asks(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    save("draft", &canvas_view, cx);
    library::note_opening(&store, "draft").unwrap();
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        window::open(window::Source::Canvas("draft".into()), cx).detach();
    });
    cx.run_until_parked();
    let other = cx.update(|_, cx| window::front(cx).unwrap());
    assert_eq!(shown(other, cx), None);
    // Looking for canvases without a file offers it in the same window.
    let store = store_of(&canvas_view, cx);
    let looking = TestAppContext::update(cx, |cx| cx.spawn(async move |cx| window::open_drafts(&store, cx).await));
    cx.run_until_parked();
    drop(looking);
    assert_eq!(cx.update(|_, cx| window::all(cx).len()), 2);
    cx.update(|_, cx| other.update(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx)).unwrap());
    cx.run_until_parked();
    assert_eq!(shown(other, cx).as_deref(), Some("draft"));
}

/// The agent asks to see its canvas again. The cards are still being laid out when this returns.
fn show_again(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Canvas {
    use crate::mcp::{Event, Message, connection};
    let (connection, _calls) = connection(1);
    let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    let ask = |id, cx: &mut VisualTestContext| {
        let message = Message::Call { id, name: "open".into(), args: json!({ "canvas": canvas.id, "focus": true }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection: connection.clone(), message }, cx));
    };
    ask(1, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    ask(2, cx);
    canvas
}

#[gpui::test]
fn an_agent_uses_the_window_that_opened_its_canvas_during_layout(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let second = another(&canvas_view, None, cx);
    let canvas = show_again(&canvas_view, cx);
    let id = canvas.id.clone();
    TestAppContext::update(cx, |cx| second.update(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    })).unwrap();
    cx.run_until_parked();
    assert_eq!(shown(second, cx), Some(id));
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.is_none()));
}

#[gpui::test]
fn an_agent_leaves_words_typed_during_layout_in_the_new_canvas_form(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    TestAppContext::update(cx, |cx| window::prepare(store, cx));
    let canvas = show_again(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Keep this", window, cx);
    });
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.library.has_entry() && canvas_view.canvas.is_none()));
    assert!(cx.update(|_, cx| window::showing(&canvas.id, cx).is_some()));
}

#[gpui::test]
fn an_agent_waits_for_another_window_while_a_question_is_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    TestAppContext::update(cx, |cx| window::prepare(store, cx));
    let canvas = show_again(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.is_asking = true);
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.is_none()));
    assert!(cx.update(|_, cx| window::showing(&canvas.id, cx).is_some()));
}

#[gpui::test]
fn the_new_canvas_form_keeps_its_words_until_the_person_discards_them(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Keep this", window, cx);
    });
    cx.simulate_keystrokes("cmd-n");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(canvas_view.has_entry_text(cx));
        assert!(!canvas_view.may_close(window, cx));
    });
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(canvas_view.has_entry_text(cx));
        canvas_view.open_path(store_of_canvas_view(canvas_view).join("other.canvas"), window, cx);
    });
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(!canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
}

#[gpui::test]
fn the_canvas_view_commands_wait_until_the_form_is_closed(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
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
fn window_requests_open_in_order_and_skip_canvases_already_shown(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    save("first", &canvas_view, cx);
    save("second", &canvas_view, cx);
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        for id in ["first", "second", "first"] {
            window::open(window::Source::Canvas(id.into()), cx).detach();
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
        assert!(window::front(cx).unwrap().read(cx).unwrap().has_canvas("first"));
    });
}

#[gpui::test]
fn a_save_leaves_the_file_alone_when_a_picture_cannot_be_kept(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        start_note_with_unsaved_picture(canvas_view, window, cx);
        canvas_view.toasts.clear();
        canvas_view.save_canvas(window, cx);
        canvas_view.save_canvas_as(window, cx);
        let path = canvas_view.store.folder().join("missing.canvas");
        canvas_view.save_canvas_to(path.clone(), window, cx).detach();
        canvas_view.saver.flush();
        assert!(!path.exists());
    });
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| !canvas_view.toasts.iter().any(|toast| toast.starts_with("Saved "))));
}

#[gpui::test]
fn words_typed_while_a_file_opens_still_need_an_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let path = store_of(&canvas_view, cx).folder().join("other.md");
    std::fs::write(&path, "Other").unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_path(path, window, cx);
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Keep this", window, cx);
    });
    cx.run_until_parked();
    assert!(cx.pending_prompt().is_some());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
}

#[gpui::test]
fn quitting_checks_windows_opened_while_someone_answers(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    let other = another(&canvas_view, None, cx);
    cx.update(|_, cx| other.update(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Later", window, cx);
    }).unwrap());
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("After answering", window, cx);
    });
    cx.simulate_prompt_answer("Discard");
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
}

#[gpui::test]
fn logout_brings_the_form_back_once_until_it_is_discarded(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Remember me", window, cx);
        canvas_view.close(window, cx);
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
    store.set_preference("close-on-quit", Some("on")).unwrap();
    restore(cx);
    TestAppContext::update(cx, |cx| assert!(window::all(cx).is_empty()));
    store.set_preference("close-on-quit", None).unwrap();
    restore(cx);
    restore(cx);
    TestAppContext::update(cx, |cx| {
        assert_eq!(window::all(cx).len(), 1);
        let other = window::front(cx).unwrap();
        other.update(cx, |canvas_view, window, cx| {
            assert!(canvas_view.has_entry_text(cx));
            canvas_view.close_entry(window, cx);
        }).unwrap();
    });
    TestAppContext::update(cx, |cx| window::prepare(store.clone(), cx));
    restore(cx);
    assert_eq!(TestAppContext::update(cx, |cx| window::all(cx).len()), 1);
    assert!(!TestAppContext::update(cx, |cx| window::front(cx).unwrap().read(cx).unwrap().has_entry_text(cx)));
}

#[gpui::test]
fn a_reader_behind_the_form_ignores_reader_commands(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.read_card_at_hand(window, cx);
        assert!(canvas_view.reader.is_shown);
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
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
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    let saver = Saver::new(store.clone(), |_| {});
    let mut canvas = Canvas::new("Before", "Text", None);
    saver.save_to(canvas.clone(), store.folder().join("another.canvas")).recv().unwrap().unwrap();
    let read = store.load(&canvas.id).unwrap().unwrap();
    let cards = cx.update(|_, cx| card::read_cards(&read, &Default::default(), cx.text_system()));
    canvas.title = "Newer".into();
    store.save(&canvas, &canvas.updated_at).unwrap();
    saver.release(&canvas.id);
    assert!(saver.flush().is_none());
    TestAppContext::update(cx, |cx| {
        window::prepare(store, cx);
        window::open(window::Source::Ready(Box::new((read, cards))), cx).detach();
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let other = window::showing(&canvas.id, cx).unwrap();
        assert_eq!(other.read(cx).unwrap().canvas.as_ref().unwrap().title, "Newer");
    });
}

#[gpui::test]
fn saving_without_edits_warns_when_the_file_is_gone(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    std::fs::remove_file(store_of(&canvas_view, cx).folder().join("own.canvas")).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.toasts.clear();
        canvas_view.save_canvas(window, cx);
    });
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with("Your last change is not saved yet. own.canvas was moved or deleted. Choose Save As"))));
}

#[gpui::test]
fn a_form_from_the_last_run_comes_back_in_the_empty_window(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.canvas = None;
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("Half a thought", window, cx);
        canvas_view.keep_entry(cx);
        canvas_view.library = Default::default();
    });
    let looking = TestAppContext::update(cx, |cx| {
        window::prepare(store.clone(), cx);
        cx.spawn(async move |cx| window::open_drafts(&store, cx).await)
    });
    cx.run_until_parked();
    drop(looking);
    assert_eq!(cx.update(|_, cx| window::all(cx).len()), 1);
    assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
}

#[gpui::test]
fn an_edit_that_cannot_be_saved_gets_the_keyboard_back_after_search(cx: &mut TestAppContext) {
    for dialog in ["cmd-,", "cmd-n"] {
        let (canvas_view, cx) = open(cx);
        let field = canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.setup.is_ready = Some(true);
            start_note_with_unsaved_picture(canvas_view, window, cx)
        });
        cx.run_until_parked();
        cx.simulate_input("Keep these words");
        cx.simulate_keystrokes("cmd-f");
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_some()));
        cx.simulate_keystrokes(dialog);
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            assert!(field.focus_handle(cx).contains_focused(window, cx));
            assert_eq!(field.read(cx).draft(cx), "Keep these words");
            assert!(!canvas_view.is_behind() && canvas_view.palette.is_none());
        });
    }
}

#[gpui::test]
fn command_s_finishes_a_save_that_failed_before(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let own = store.folder().join("own.canvas");
    let id = store.canvas_at(&own).unwrap();
    canvas_view.update(cx, |view, _| view.canvas.as_mut().unwrap().title = "Unsaved".into());
    // A file is not a folder, so nothing can be saved in it.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.save_canvas_to(own.join("x.canvas"), window, cx).detach());
    cx.run_until_parked();
    assert!(!store.is_safe(&id));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.toasts.clear();
        canvas_view.save_canvas(window, cx);
    });
    cx.run_until_parked();
    assert!(store.is_safe(&id));
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with("Saved own.canvas"))));
}

#[gpui::test]
fn deleting_deletes_only_the_canvas_that_the_question_was_about(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    save("other", &canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.let_go(window, cx).detach());
    assert!(cx.has_pending_prompt());
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let other = store.load("other").unwrap().unwrap();
        let cards = card::read_cards(&other, &Default::default(), cx.text_system());
        canvas_view.show(other, cards, window, cx);
    });
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.has_canvas("other") && canvas_view.saver.flush().is_none()));
    assert!(store.exists("other"));
}

#[gpui::test]
fn a_canvas_saved_as_a_snapshot_still_needs_an_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let folder = store_of(&canvas_view, cx).folder().to_path_buf();
    std::fs::create_dir_all(&folder).unwrap();
    let mut leave = |name: &str| {
        let leaving = canvas_view.update_in(cx, |canvas_view, window, cx| {
            let id = canvas_view.canvas.as_ref().unwrap().id.clone();
            let saving = canvas_view.save_canvas_to(folder.join(name), window, cx);
            canvas_view.settled_after(saving, id, cx)
        });
        cx.run_until_parked();
        futures::FutureExt::now_or_never(leaving).unwrap()
    };
    assert_eq!(["page.html", "book.canvas"].map(&mut leave), [false, true]);
}

#[gpui::test]
fn a_canvas_that_leaves_the_screen_stays_for_its_agent(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let id = store.canvas_at(&store.folder().join("own.canvas")).unwrap();
    let copy = store.folder().join(format!("books/{id}.canvas"));
    let (connection, _calls) = connection(1);
    let message = Message::Call { id: 1, name: "open".into(), args: json!({ "canvas": id }) };
    TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.canvas.is_none() && canvas_view.saver.flush().is_none()));
    assert!(copy.exists());
}

#[gpui::test]
fn cancel_ends_quitting(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    TestAppContext::update(cx, window::quit);
    cx.run_until_parked();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt() && canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.is_some()));
}

/// Opens a file, lets another app change it, and opens it again. Returns the file, the first id and the question.
fn open_after_a_change(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> (std::path::PathBuf, String, String) {
    give_file(canvas_view, cx);
    let file = store_of(canvas_view, cx).folder().join("sea.canvas");
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Ocean","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    (file, id, cx.pending_prompt().unwrap().0)
}

fn root_text(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> String {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents["a"].markdown.clone())
}

fn retitle(canvas_view: &mut CanvasView, title: &str, cx: &mut Context<CanvasView>) {
    canvas_view.canvas.as_mut().unwrap().title = title.into();
    canvas_view.save_soon(false, cx);
    canvas_view.save();
}

#[gpui::test]
fn opening_a_file_that_another_app_changed_asks_before_it_shows_the_new_version(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (file, first, question) = open_after_a_change(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    assert_eq!(question, "Another app changed “sea.canvas”. Do you want to show the new version?");
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!((root_text(&canvas_view, cx).as_str(), cx.has_pending_prompt()), ("Sea", false));
    // Words that could not reach the changed file go with the old version, because the person said so.
    canvas_view.update(cx, |canvas_view, cx| retitle(canvas_view, "Mine", cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(file.clone(), window, cx));
    cx.run_until_parked();
    cx.simulate_prompt_answer("Show New Version");
    cx.run_until_parked();
    assert_eq!((root_text(&canvas_view, cx).as_str(), cx.has_pending_prompt()), ("Ocean", false));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    assert!(!store.exists(&first) && store.drafts().is_empty());
    // It is an ordinary open file from now on.
    canvas_view.update(cx, |canvas_view, cx| retitle(canvas_view, "Later", cx));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    assert!(std::fs::read_to_string(file).unwrap().contains("Later"));
}

#[gpui::test]
fn words_written_while_the_new_version_is_read_still_need_an_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.is_asking = false;
        canvas_view.show_new_version(file.clone(), window, cx);
        retitle(canvas_view, "Typed meanwhile", cx);
    });
    cx.run_until_parked();
    assert!(std::fs::read_to_string(&file).unwrap().contains("Ocean"), "the old version never gets into the changed file");
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.has_canvas(&first)));
    assert_eq!((canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().title.clone()).as_str(), cx.has_pending_prompt()), ("Typed meanwhile", true));
}

#[gpui::test]
fn a_new_version_that_cannot_be_read_leaves_the_old_one_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas_view, cx);
    std::fs::write(&file, "Not a canvas").unwrap();
    cx.simulate_prompt_answer("Show New Version");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.has_canvas(&first) && canvas_view.saver.flush().is_none()));
    assert!(store_of(&canvas_view, cx).exists(&first));
    assert_eq!((root_text(&canvas_view, cx).as_str(), std::fs::read_to_string(file).unwrap().as_str()), ("Sea", "Not a canvas"));
}

#[gpui::test]
fn the_window_that_shows_a_changed_file_asks(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let second = another(&canvas_view, None, cx);
    let (file, first, _) = open_after_a_change(&canvas_view, cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    TestAppContext::update(cx, |cx| second.update(cx, |canvas_view, window, cx| canvas_view.open_path(file, window, cx))).unwrap();
    cx.run_until_parked();
    assert_eq!((shown(second, cx), canvas_view.read_with(cx, |canvas_view, _| (canvas_view.has_canvas(&first), canvas_view.is_asking))), (None, (true, true)));
}

#[gpui::test]
fn a_canvas_that_arrives_leaves_the_keyboard_in_the_settings(cx: &mut TestAppContext) {
    for palette in [false, true] {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        let path = store_of(&canvas_view, cx).folder().join("other.md");
        std::fs::write(&path, "Other").unwrap();
        cx.simulate_keystrokes("cmd-, tab");
        let field = cx.update(|window, cx| window.focused(cx));
        canvas_view.update_in(cx, |canvas_view, window, cx| assert!(!canvas_view.setup.sheet().unwrap().focus_handle(cx).is_focused(window)));
        if palette {
            cx.simulate_keystrokes("cmd-shift-p");
        }
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
        cx.run_until_parked();
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            assert_eq!(canvas_view.canvas.as_ref().unwrap().title, "other");
            assert_eq!(window.focused(cx), field, "the same field has it");
            // So does the sheet itself if that field is gone.
            for lost in [|canvas_view: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>| canvas_view.give_back(None, window, cx), CanvasView::keep_keyboard] {
                window.focus(&canvas_view.focus, cx);
                lost(canvas_view, window, cx);
                assert!(canvas_view.setup.sheet().unwrap().focus_handle(cx).is_focused(window));
            }
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(!canvas_view.read_with(cx, |canvas_view, _| canvas_view.setup.is_open()));
    }
}

#[gpui::test]
fn the_new_version_of_a_file_without_changes_here_belongs_to_the_file(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (file, first, _) = open_after_a_change(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    // Moving the canvas view while the file is read changes no words, so nobody is asked again.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.show_new_version(file.clone(), window, cx);
        canvas_view.camera.x += 40.;
        canvas_view.save_soon(true, cx);
        canvas_view.save();
    });
    cx.run_until_parked();
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    assert_eq!((root_text(&canvas_view, cx).as_str(), cx.has_pending_prompt()), ("Ocean", false));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    assert_eq!((store.file_of(&id), store.is_safe(&id), store.exists(&first)), (Some(file.canonicalize().unwrap()), true, false));
}

#[gpui::test]
fn changes_that_cannot_be_read_any_more_are_told_once(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let file = store.folder().join("sea.canvas");
    std::fs::write(&file, r#"{"nodes":[{"id":"a","type":"text","text":"Sea","x":0,"y":0,"width":300,"height":200}],"edges":[]}"#).unwrap();
    let id = store.open_file(&file).unwrap().id;
    let home = store.folder().join(format!("books/homes/{id}.json"));
    std::fs::write(&home, std::fs::read_to_string(&home).unwrap().replace(r#""is_behind":false"#, r#""is_behind":true"#)).unwrap();
    std::fs::write(store.folder().join(format!("books/{id}.canvas")), "{").unwrap();
    let mut told = || {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.toasts.clear();
            canvas_view.show_nothing(window, cx);
            canvas_view.open_path(file.clone(), window, cx);
        });
        cx.run_until_parked();
        assert_eq!(root_text(&canvas_view, cx), "Sea");
        canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with("Your last changes could not be read.")))
    };
    assert_eq!([told(), told()], [true, false]);
}

#[gpui::test]
fn words_typed_in_the_form_during_a_slow_save_still_need_an_answer(cx: &mut TestAppContext) {
    for types in [false, true] {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        let (done, saved) = futures::channel::oneshot::channel();
        let leaving = canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.setup.is_ready = Some(true);
            // The words that someone has sent are there while the old canvas is saved.
            canvas_view.new_canvas(window, cx);
            canvas_view.paste_for_test("Sent", window, cx);
            let saving = cx.spawn(async move |_, _| saved.await.unwrap());
            canvas_view.settled_after(saving, canvas_view.canvas.as_ref().unwrap().id.clone(), cx)
        });
        if types {
            canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.paste_for_test("Another question", window, cx));
        }
        done.send(true).unwrap();
        cx.run_until_parked();
        assert_eq!(futures::FutureExt::now_or_never(leaving).unwrap(), !types);
    }
}

#[gpui::test]
fn a_picture_that_does_not_fit_in_the_file_leaves_the_note_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    (store.files(&id).unwrap().len()..200).for_each(|at| store.replace_asset(&id, &format!("{at}.png"), b"picture").unwrap());
    let mut bytes = vec![];
    image::DynamicImage::new_rgba8(8, 8).write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    let picture = pictures::prepare(&pictures::Raw::Bytes(bytes, false)).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.toasts.clear();
        canvas_view.start_note_in_the_middle(window, cx);
        assert!(!canvas_view.save_pictures(&[picture], cx) && canvas_view.writing_in().is_some());
        assert!(canvas_view.toasts.iter().any(|toast| toast.starts_with("Couldn't save those images. A canvas can have at most 200 pictures")));
    });
    assert_eq!(store.files(&id).unwrap().len(), 200);
}

#[gpui::test]
fn a_card_added_at_any_moment_of_an_agents_opening_stays(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    for moment in 0.. {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        let store = store_of(&canvas_view, cx);
        let file = store.folder().join("river.canvas");
        // The windows of the moments before are still there.
        std::fs::write(&file, include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas").replace("corpus-empty", &format!("river-{moment}"))).unwrap();
        let id = store.open_file(&file).unwrap().id;
        store.tidy();
        let (connection, _calls) = connection(1);
        let message = Message::Call { id: 1, name: "open".into(), args: json!({ "canvas": id, "changes": { "title": "Renamed" } }) };
        TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
        (0..moment).for_each(|_| _ = cx.executor().tick());
        // Another agent takes its turn, hears that nobody has the canvas, and adds a card to the file.
        let turn = store.turn_now();
        let is_open = cx.update(|_, cx| cx.global::<agent::Agents>().has(&id));
        let adds = turn.filter(|_| !is_open);
        let is_added = adds.is_some();
        if let Some(_turn) = adds {
            let mut canvas = store.load(&id).unwrap().unwrap();
            canvas.create(New { id: "card".into(), parent_id: Some(canvas.root_id.clone()), markdown: "Wet".into(), is_note: true, ..Default::default() }, "1").unwrap();
            store.save(&canvas, &canvas.updated_at).unwrap();
        }
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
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
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let (answer, agent) = hold_turn(&store_of(&canvas_view, cx));
    let start = Instant::now();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.close(window, cx));
    assert!(start.elapsed() < Duration::from_millis(1900));
    drop(answer);
    agent.join().unwrap();
}

#[gpui::test]
fn a_new_window_does_not_wait_for_an_agent(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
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
    cx.update(|_, cx| window::open(window::Source::Canvas(id.clone()), cx).detach());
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
fn a_canvas_that_opens_right_after_a_window_left_it_keeps_its_pictures(cx: &mut TestAppContext) {
    use crate::mcp::{Event, Message, connection};
    for by_agent in [true, false] {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        let store = store_of(&canvas_view, cx);
        let saver = canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.clone());
        cx.update(|_, cx| window::prepare_windows(store.clone(), saver.clone(), cx));
        let (file, id) = (store.folder().join("river.canvas"), format!("river-{by_agent}"));
        std::fs::write(&file, include_str!("../../../tests/fixtures/corpus/04-assets-png-svg.canvas").replace("corpus-assets", &id)).unwrap();
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(file.clone(), window, cx));
        cx.run_until_parked();
        // The saver is still busy with something large when the window lets go of the canvas.
        let large = Canvas::new("Large", &"Many words. ".repeat(3_000_000), None);
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            saver.save(large, false);
            canvas_view.show_nothing(window, cx);
        });
        let (connection, _calls) = connection(1);
        if by_agent {
            let message = Message::Call { id: 1, name: "open".into(), args: json!({ "canvas": id, "changes": { "title": "Renamed" } }) };
            TestAppContext::update(cx, |cx| agent::receive(Event { connection, message }, cx));
        } else {
            cx.update(|_, cx| window::open(window::Source::Canvas(id.clone()), cx).detach());
        }
        cx.run_until_parked();
        assert!(saver.flush().is_none());
        let (canvas, pictures) = crate::book::portable::import(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!((canvas.title == "Renamed", pictures.len(), store.files(&id).unwrap().len()), (by_agent, 2, 2));
    }
}

#[gpui::test]
fn the_window_title_follows_the_canvas(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    assert_eq!(cx.window_title().as_deref(), Some("Root"));
    view.update(cx, |view, cx| {
        view.canvas.as_mut().unwrap().title = "Renamed".into();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(cx.window_title().as_deref(), Some("Renamed"));
    view.update_in(cx, |view, window, cx| view.show_nothing(window, cx));
    cx.run_until_parked();
    assert_eq!(cx.window_title().as_deref(), Some("Commonplace"));
}

#[gpui::test]
fn closing_after_autosave_can_keep_cancel_or_revert(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let store = store_of(&view, cx);
    let path = store.folder().join("own.canvas");
    give_file(&view, cx);
    store.set_preference("ask-on-close", Some("on")).unwrap();
    let original = std::fs::read(&path).unwrap();
    let id = store.canvas_at(&path).unwrap();
    let ask = |cx: &mut VisualTestContext, answer| {
        view.update_in(cx, |view, window, cx| view.let_go(window, cx).detach());
        assert!(cx.has_pending_prompt());
        cx.simulate_prompt_answer(answer);
        cx.run_until_parked();
    };
    assert!(!view.read_with(cx, |view, _| view.needs_answer()));
    for title in ["First", "Second"] {
        view.update(cx, |view, cx| {
            view.canvas.as_mut().unwrap().title = title.into();
            view.save_soon(false, cx);
            view.save();
            assert!(view.saver.flush().is_none());
        });
        assert!(std::fs::read_to_string(&path).unwrap().contains(title));
    }
    ask(cx, "Cancel");
    assert!(view.read_with(cx, |view, _| view.has_canvas(&id) && view.needs_answer()));
    library::note_opening(&store, &id).unwrap();
    ask(cx, "Revert");
    assert!(!store.preferences().contains_key(library::OPENING));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    let canvas = store.open_file(&path).unwrap();
    assert_eq!(canvas.title, "Root");
    view.update_in(cx, |view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        view.show(canvas, cards, window, cx);
        view.canvas.as_mut().unwrap().title = "Keep this".into();
        view.save_soon(false, cx);
    });
    ask(cx, "Keep");
    assert!(!view.read_with(cx, |view, _| view.needs_answer()));
    assert!(std::fs::read_to_string(&path).unwrap().contains("Keep this"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn closing_after_a_failed_autosave_never_offers_to_keep_a_change_that_is_not_saved(cx: &mut TestAppContext) {
    use std::{fs, os::unix::fs::PermissionsExt};
    let (view, cx) = open(cx);
    give_file(&view, cx);
    let store = store_of(&view, cx);
    let homes = store.folder().join("books/homes");
    let permissions = homes.metadata().unwrap().permissions();
    fs::set_permissions(&homes, fs::Permissions::from_mode(0o555)).unwrap();
    view.update_in(cx, |view, window, cx| {
        view.canvas.as_mut().unwrap().title = "Unsaved".into();
        view.save_soon(false, cx);
        view.let_go(window, cx).detach();
    });
    fs::set_permissions(homes, permissions).unwrap();
    assert!(cx.pending_prompt().unwrap().1.starts_with("The last changes are not in its file."));
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn reverting_cannot_overwrite_an_external_edit_while_the_prompt_is_open(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    give_file(&view, cx);
    let store = store_of(&view, cx);
    let path = store.folder().join("own.canvas");
    store.set_preference("ask-on-close", Some("on")).unwrap();
    view.update_in(cx, |view, window, cx| {
        view.canvas.as_mut().unwrap().title = "Local".into();
        view.save_soon(false, cx);
        view.let_go(window, cx).detach();
    });
    assert!(cx.has_pending_prompt());
    std::fs::write(&path, "External").unwrap();
    cx.simulate_prompt_answer("Revert");
    cx.run_until_parked();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "External");
    assert!(view.read_with(cx, |view, _| view.needs_answer()));
    std::fs::remove_dir_all(store.folder()).unwrap();
}
