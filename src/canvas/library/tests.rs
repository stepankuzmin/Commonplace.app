//! The list, the empty canvas view and the dialog in a window that exists only in memory.

use super::*;
use crate::{
    canvas::tests::{give_file, open, store_of},
    book::ids,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn title(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Option<String> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().map(|canvas| canvas.title.clone()))
}

#[gpui::test]
fn a_canvas_that_was_closed_is_the_first_one_at_the_next_start(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    assert_eq!((title(&canvas_view, cx).as_deref(), first(&store)), (Some("Root"), None));
    give_file(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    assert_eq!((store.drafts(), store.file_of(&id).is_some()), (vec![], true));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.saver.flush().is_none()));
    assert_eq!((title(&canvas_view, cx), first(&store)), (None, Some(id.clone())));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_known(&id, window, cx));
    cx.run_until_parked();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn pasted_text_and_files_open_as_new_canvases_and_problems_stay_in_the_dialog(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.open_path("/nowhere/a.md".into(), window, cx);
    });
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.library.entry.is_some() && matches!(&canvas_view.library.status, Some(Status::Failed(words)) if words.contains("/nowhere/a.md"))));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.paste_for_test("# Mills\n\nWater turns the wheel.", window, cx));
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Mills"));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.library.entry.is_none() && canvas_view.library.status.is_none()));
    assert_eq!(first(&store_of(&canvas_view, cx)), canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().map(|canvas| canvas.id.clone())));
}

#[gpui::test]
fn nobody_starts_a_canvas_before_somebody_can_answer(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.library.entry.is_none() && canvas_view.setup.is_open()));
    cx.simulate_keystrokes("escape");
    canvas_view.read_with(cx, |canvas_view, _| assert!(!canvas_view.setup.is_open()));
}

#[test]
fn the_app_starts_with_the_last_canvas_or_the_newest_one() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    assert_eq!(first(&store), None);
    for (id, at) in [("old", "2026-01-01T00:00:00.000Z"), ("new", "2026-02-01T00:00:00.000Z")] {
        let mut canvas = Canvas::new("Title", "Text", None);
        canvas.id = id.into();
        store.save(&canvas, &at.into()).unwrap();
    }
    assert_eq!(first(&store).as_deref(), Some("new"));
    store.set_preference(LAST, Some("old")).unwrap();
    assert_eq!(first(&store).as_deref(), Some("old"));
    store.set_preference("close-on-quit", Some("on")).unwrap();
    assert_eq!(first(&store), None);
    store.set_preference("close-on-quit", None).unwrap();
    assert_eq!(first(&store).as_deref(), Some("old"));
    store.delete("old").unwrap();
    assert_eq!(first(&store).as_deref(), Some("new"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_canvas_file_is_the_canvas_itself_and_a_snapshot_opens_as_a_copy(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    store.save(&canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap()), &ids::now().into()).unwrap();
    let before = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    for name in ["root.canvas", "root.html"] {
        let path = store.folder().join(name);
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.save_canvas_to(path.clone(), window, cx).detach());
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.toasts.iter().any(|toast| toast.says(&format!("Saved {name}.")))));
        assert_eq!(std::fs::read_to_string(&path).unwrap().starts_with('<'), name == "root.html");
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
        cx.run_until_parked();
        let after = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
        assert_eq!(after.id == before.id, name == "root.canvas");
        assert_eq!(after.documents.keys().collect::<Vec<_>>(), before.documents.keys().collect::<Vec<_>>());
        assert_eq!(after.documents["answer"].markdown, before.documents["answer"].markdown);
    }
}

#[gpui::test]
fn a_copy_that_cannot_be_written_says_so(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.save_canvas_to("/dev/null/a.canvas".into(), window, cx).detach());
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.toasts.iter().any(|toast| toast.starts_with("Couldn't save the file. "))));
}

#[gpui::test]
fn the_share_menu_copies_the_trail_from_the_keyboard(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_menu(Menu::Share, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("down enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.menu.is_none()));
    let copied = cx.read_from_clipboard().unwrap().text().unwrap();
    assert!(copied.contains("# Root") && copied.contains("Words of answer"), "{copied}");
}

#[gpui::test]
fn a_file_that_nobody_can_read_says_what_can_be_opened(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    std::fs::create_dir_all(store.folder()).unwrap();
    for (name, words) in [("a.docx", "Choose a Markdown, PDF, .canvas, or snapshot HTML file."), ("a.html", "Snapshot import failed: portable payload is missing."), ("a.canvas", "Import failed: .canvas must be valid JSON.")] {
        let path = store.folder().join(name);
        std::fs::write(&path, "hello").unwrap();
        if name == "a.html" {
            std::fs::write(&path, "<p>hello</p>").unwrap();
        }
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.library.status, Some(Status::Failed(words.into()))));
    }
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn a_document_that_is_shown_for_a_while_or_closed_opens_again_at_the_next_start(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let store = store_of(&canvas_view, cx);
    let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    note_opening(&store, &id).unwrap();
    cx.executor().advance_clock(SETTLED / 2);
    cx.run_until_parked();
    assert_eq!(store.preferences()[OPENING], id);
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    assert!(!store.preferences().contains_key(OPENING));
    note_opening(&store, &id).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.close(window, cx));
    assert!(!store.preferences().contains_key(OPENING));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn saving_an_old_file_without_edits_moves_the_partial_answer_into_the_app(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    give_file(&view, cx);
    let store = store_of(&view, cx);
    let path = store.folder().join("partial.canvas");
    std::fs::write(&path, include_bytes!("../../../tests/fixtures/corpus/06-browser-pending-partial.canvas")).unwrap();
    view.update_in(cx, |view, window, cx| view.open_path(path.clone(), window, cx));
    cx.run_until_parked();
    view.update_in(cx, |view, window, cx| view.save_canvas(window, cx));
    cx.run_until_parked();
    let file = std::fs::read_to_string(&path).unwrap();
    assert!(!file.contains("A partial answer") && !file.contains("view_state"));
    assert!(store.open_file(&path).unwrap().documents["ask"].markdown.starts_with("A partial answer"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn opening_a_file_never_sends_its_first_question(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("question.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    let canvas = ingest::ask("Why?").unwrap();
    crate::store::Saver::new(store.clone(), |_| {}).save_to(canvas.clone(), path.clone()).recv().unwrap().unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents[&canvas.root_id].whole_question(), "Why?");
        assert!(canvas_view.running.is_empty());
        assert!(canvas_view.can_try(&canvas.root_id) && canvas_view.cards[0].tail_button().is_some(), "the person can still ask it");
    });
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn an_empty_canvas_view_opens_without_a_starting_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("empty.canvas");
    std::fs::create_dir_all(store.folder()).unwrap();
    std::fs::write(&path, "{}").unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.canvas.as_ref().unwrap().documents.is_empty());
        assert!(canvas_view.cards.is_empty());
    });
}

#[gpui::test]
fn a_question_in_an_empty_canvas_view_starts_the_canvas(cx: &mut TestAppContext) {
    use crate::ai::Part;
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let path = store_of(&canvas_view, cx).folder().join("empty.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"nodes":[],"edges":[]}"#).unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_note_in_the_middle(window, cx));
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("cmd-enter");
    canvas_view.update_in(cx, |canvas_view, _, cx| {
        let root = canvas_view.canvas.as_ref().unwrap().root_id.clone();
        let document = canvas_view.canvas.as_ref().unwrap().document(&root).expect("the question is the first card");
        assert!(document.is_pending && document.origin["web_root_question"] == "Why?");
        assert!(canvas_view.cards[0].is_root && canvas_view.current == root);
        canvas_view.receive(&root, Part::Text("# Because\n\nIt is so.".into()), cx);
        canvas_view.receive(&root, Part::End(Ok("test-model".into())), cx);
    });
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Because"));
}

#[gpui::test]
fn a_first_answer_without_a_heading_keeps_the_title_from_the_model(cx: &mut TestAppContext) {
    use crate::ai::Part;
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let path = store_of(&canvas_view, cx).folder().join("empty.canvas");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{}").unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, _, cx| {
        let ask = crate::book::Ask { document_id: "q".into(), question: "What is this?".into(), attachments: vec!["paste-1.png".into()], ..Default::default() };
        canvas_view.canvas.as_mut().unwrap().ask(ask, "now").unwrap();
        canvas_view.add_card("q", cx);
        canvas_view.start_answer("q", cx);
        for part in [Part::Title("A red fox".into()), Part::Text("It is a fox.".into()), Part::End(Ok("test-model".into()))] {
            canvas_view.receive("q", part, cx);
        }
        let canvas = canvas_view.canvas.as_ref().unwrap();
        assert_eq!(canvas_view.cards[0].title_mark, Some(("openrouter", "test-model".into())));
        assert_eq!((canvas.title.as_str(), canvas.documents["q"].title.as_str()), ("A red fox", "A red fox"));
    });
}

#[gpui::test]
fn a_change_after_reading_reaches_the_screen(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.load("Opening…", Origin::Known, |store, _| {
            let mut canvas = ingest::save(store, Canvas::new("Before", "Text", None))?;
            let read = open_saved(store, &canvas.id)?;
            canvas.title = "After publication".into();
            store.save(&canvas, &canvas.updated_at)?;
            Ok(read)
        }, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("After publication"));
}

#[gpui::test]
fn a_canvas_that_loses_its_file_while_another_opens_can_stay(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.load("Opening…", Origin::File, |store, _| {
            std::fs::remove_file(store.folder().join("own.canvas"))?;
            ingest::save(store, Canvas::new("Other", "Text", None))
        }, window, cx);
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Root"));
}

#[gpui::test]
fn words_added_after_submission_stay_when_the_person_keeps_writing(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_entry(window, cx);
        canvas_view.paste_for_test("Original", window, cx);
        canvas_view.submit(window, cx);
        canvas_view.paste_for_test("Original and more", window, cx);
    });
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep Writing");
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Root"));
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.flush());
    assert_eq!(store_of(&canvas_view, cx).drafts(), Vec::<String>::new(), "the canvas that was not wanted does not come back at the next start");
}

#[gpui::test]
fn a_new_import_can_change_before_it_is_shown(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.load("Opening…", Origin::File, |store, _| {
            let canvas = ingest::save(store, Canvas::new("Before", "Text", None))?;
            let mut changed = canvas.clone();
            changed.title = "After publication".into();
            store.save(&changed, &changed.updated_at)?;
            Ok(canvas)
        }, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("After publication"));
}

#[gpui::test]
fn backspace_after_settings_edits_the_new_canvas_and_keeps_the_selected_card(
    cx: &mut TestAppContext,
) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update(cx, |canvas_view, _| {
        canvas_view.selected_card = Some("placed".into());
        canvas_view.setup.is_ready = Some(true);
    });
    cx.simulate_keystrokes("cmd-n");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.paste_for_test("", window, cx));
    cx.run_until_parked();
    cx.simulate_input("Text");
    cx.simulate_keystrokes("cmd-,");
    canvas_view.read_with(cx, |canvas_view, cx| {
        assert!(canvas_view.setup.is_open());
        assert_eq!(canvas_view.entry_text(cx), "Text");
    });
    cx.simulate_keystrokes("escape backspace");
    canvas_view.read_with(cx, |canvas_view, cx| {
        assert!(canvas_view.index_of("placed").is_some());
        assert_eq!(canvas_view.entry_text(cx), "Tex");
    });
}

#[gpui::test]
fn delete_cannot_reach_a_card_behind_the_new_canvas_form(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.selected_card = Some("placed".into());
        canvas_view.open_entry(window, cx);
        window.focus(&canvas_view.focus, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("delete");
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.index_of("placed").is_some()));
}

#[gpui::test]
fn closing_the_share_menu_leaves_the_new_canvas_ready_to_type_in(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.toggle_menu(Menu::Share, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-n");
    let form = cx.update(|window, cx| window.focused(cx).unwrap());
    cx.simulate_mouse_down(
        gpui::point(gpui::px(10.), gpui::px(60.)),
        gpui::MouseButton::Left,
        gpui::Modifiers::none(),
    );
    canvas_view.update_in(cx, |canvas_view, window, _| {
        assert!(canvas_view.library.has_entry() && canvas_view.menu.is_none());
        assert!(form.is_focused(window));
    });
}

#[gpui::test]
fn the_new_canvas_gets_the_keyboard_back_when_a_focused_control_disappears(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_entry(window, cx);
        canvas_view.paste_for_test("", window, cx);
    });
    cx.run_until_parked();
    let field = cx.update(|window, cx| window.focused(cx).unwrap());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.keep_keyboard(window, cx));
    assert!(cx.update(|window, _| field.is_focused(window)));
}

#[gpui::test]
fn dialogs_replace_search_and_shortcuts_and_get_the_keyboard_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("placed".into()));
    for dialog in ["cmd-,", "cmd-n"] {
        for panel in ["cmd-f", "cmd-/"] {
            canvas_view.update(cx, |canvas_view, _| canvas_view.setup.is_ready = Some(true));
            cx.simulate_keystrokes(panel);
            if panel == "cmd-f" {
                cx.simulate_input("words");
            }
            cx.simulate_keystrokes(dialog);
            canvas_view.read_with(cx, |canvas_view, _| {
                assert!(canvas_view.palette.is_none() && canvas_view.shortcuts.is_none(), "{panel} stayed over {dialog}");
                assert!(if dialog == "cmd-," { canvas_view.setup.is_open() } else { canvas_view.library.has_entry() });
            });
            let focus = cx.update(|window, cx| window.focused(cx).unwrap());
            for keys in ["cmd-shift-p", "cmd-/ cmd-shift-p", "cmd-shift-p cmd-/"] {
                cx.simulate_keystrokes(keys);
                assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_some() ^ canvas_view.shortcuts.is_some()));
                cx.simulate_keystrokes("escape");
                assert!(cx.update(|window, _| focus.is_focused(window)), "{keys} over {dialog}");
            }
            cx.simulate_keystrokes("escape");
            assert!(canvas_view.read_with(cx, |canvas_view, _| !canvas_view.is_behind() && canvas_view.palette.is_none() && canvas_view.shortcuts.is_none()));
        }
    }
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("Settings");
    cx.simulate_keystrokes("enter");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.setup.is_open() && canvas_view.palette.is_none()));
}

#[gpui::test]
fn a_new_canvas_is_forgotten_when_its_window_closes_before_it_is_shown(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("late.md");
    std::fs::write(&path, "Late").unwrap();
    let count = || std::fs::read_dir(store.folder().join("books")).unwrap().flatten().filter(|file| file.path().extension().is_some_and(|ending| ending == "canvas")).count();
    let before = count();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_path(path, window, cx));
    // The file is read and laid out, and the canvas view has not taken it yet.
    while count() == before {
        assert!(cx.executor().tick());
    }
    canvas_view.update(cx, |canvas_view, _| canvas_view.library.end());
    cx.run_until_parked();
    assert_eq!((count(), store.drafts()), (before, vec![]));
    assert!(store.preferences().get(OPENING).is_none());
}

#[gpui::test]
fn a_canvas_that_is_not_wanted_any_more_while_it_is_read_is_forgotten(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    std::fs::write(store.folder().join("river.canvas"), include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    type Make = fn(&Store) -> Result<Canvas>;
    let new: Make = |store| ingest::save(store, Canvas::new("Title", "Text", None));
    let file: Make = |store| store.open_file(&store.folder().join("river.canvas"));
    // Something else is opened while the canvas is read, or not.
    let mut left = |from: Origin, make: Make, is_left: bool| {
        let (wanted, made) = (Arc::new(std::sync::Mutex::new(None::<Arc<()>>)), Arc::new(std::sync::Mutex::new(String::new())));
        let (held, id) = (wanted.clone(), made.clone());
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let read = move |store: &Store, _: &dyn Fn(String)| {
                let canvas = make(store)?;
                *id.lock().unwrap() = canvas.id.clone();
                if is_left {
                    held.lock().unwrap().take();
                }
                Ok(canvas)
            };
            canvas_view.load_now("Opening…", from, read, window, cx);
            let loading = canvas_view.library.loading.as_mut().unwrap();
            *wanted.lock().unwrap() = Some(std::mem::replace(&mut loading.1, Arc::new(())));
        });
        cx.run_until_parked();
        let id = made.lock().unwrap().clone();
        let is_shown = canvas_view.read_with(cx, |canvas_view, _| canvas_view.has_canvas(&id));
        if is_shown {
            give_file(&canvas_view, cx);
        }
        (is_shown, store.exists(&id))
    };
    assert_eq!(left(Origin::File, new, true), (false, false));
    assert_eq!(left(Origin::Known, new, true), (false, true), "the app had it before");
    assert_eq!(left(Origin::File, file, true), (false, true));
    assert_eq!(left(Origin::File, new, false), (true, true));
}

#[test]
fn a_person_sees_the_file_even_if_another_canvas_took_its_place() {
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
fn a_canvas_opens_with_the_card_that_an_agent_is_still_saving() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let path = store.folder().join("river.canvas");
    crate::store::write(&path, include_bytes!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let mut canvas = store.open_file(&path).unwrap();
    for by_path in [true, false] {
        let turn = store.wait_for_turn().unwrap();
        let (own, file, id) = (store.clone(), path.clone(), canvas.id.clone());
        let opening = std::thread::spawn(move || if by_path { ingest::open(&own, &file, &|_| {}) } else { open_saved(&own, &id) }.unwrap());
        std::thread::sleep(std::time::Duration::from_millis(100));
        canvas.title = format!("By path {by_path}");
        store.save(&canvas, &ids::now().into()).unwrap();
        drop(turn);
        assert_eq!(opening.join().unwrap().title, canvas.title);
    }
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_canvas_shows_the_card_that_an_agent_adds_while_it_is_laid_out(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let path = store.folder().join("river.canvas");
    std::fs::write(&path, include_str!("../../../tests/fixtures/corpus/01-empty-root.canvas")).unwrap();
    let (turn, agent) = (Arc::new(std::sync::Mutex::new(None)), store.clone());
    let held = turn.clone();
    // The agent has heard that nobody has the canvas, and is still writing when its cards are ready.
    let read = move |store: &Store, _: &dyn Fn(String)| {
        let canvas = store.open_file(&path)?;
        let own_turn = store.wait_for_turn()?;
        let mut newer = canvas.clone();
        newer.title = "Newer".into();
        *held.lock().unwrap() = Some(std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            agent.save(&newer, &ids::now().into()).unwrap();
            drop(own_turn);
        }));
        Ok(canvas)
    };
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.load_now("Opening…", Origin::File, read, window, cx));
    cx.run_until_parked();
    turn.lock().unwrap().take().unwrap().join().unwrap();
    assert_eq!(title(&canvas_view, cx).as_deref(), Some("Newer"));
}

#[gpui::test]
fn words_typed_at_any_moment_of_the_opening_stay_in_the_form(cx: &mut TestAppContext) {
    for moment in 0.. {
        let (canvas_view, cx) = open(cx);
        give_file(&canvas_view, cx);
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.setup.is_ready = Some(true);
            canvas_view.new_canvas(window, cx);
            canvas_view.paste_for_test("# Mills", window, cx);
            canvas_view.submit(window, cx);
        });
        (0..moment).for_each(|_| _ = cx.executor().tick());
        if title(&canvas_view, cx).as_deref() == Some("Mills") {
            assert!(moment > 3, "there were moments to type in");
            break;
        }
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.paste_for_test("Another thought", window, cx));
        cx.run_until_parked();
        assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.entry_text(cx) == "Another thought"), "moment {moment}");
    }
}

#[gpui::test]
fn opening_a_shared_file_again_does_not_ask_its_question(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    give_file(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    let asked = ingest::save(&store, ingest::ask("Why is the sea salty?").unwrap()).unwrap();
    let path = store.folder().join("shared.canvas");
    std::fs::write(&path, store.export(&asked.id).unwrap()).unwrap();
    store.delete(&asked.id).unwrap();
    let id = store.open_file(&path).unwrap().id;
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_known(&id, window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.has_canvas(&id) && canvas_view.running.is_empty()));
}
