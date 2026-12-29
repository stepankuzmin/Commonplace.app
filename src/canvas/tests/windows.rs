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
    canvas.update_in(cx, |canvas, window, cx| canvas.open_from_library("other", window, cx));
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.has_book(&own)), "this window keeps its book");
    assert_eq!(cx.update(|_, cx| window::front(cx).map(|window| window.window_id())), Some(second.window_id()), "the other one comes to the front");
    // A deleted book leaves the window that shows it, and can come back.
    canvas.update_in(cx, |canvas, window, cx| canvas.delete_book("other", "other", window, cx));
    cx.run_until_parked();
    assert_eq!((shown(second, cx), store_of(&canvas, cx).exists("other")), (None, false));
    let _ = cx.update(|_, cx| second.update(cx, |canvas, window, cx| {
        canvas.close(window, cx);
        window.remove_window();
    }));
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    assert!(store_of(&canvas, cx).exists("other"), "closing another window does not take the way back");
}

#[gpui::test]
fn a_file_is_changed_in_its_place_and_open_only_once(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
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
fn a_window_without_a_book_offers_the_list(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let second = another(&canvas, None, cx);
    let _ = cx.update(|_, cx| second.update(cx, |canvas, window, cx| canvas.show_books(window, cx)));
    cx.run_until_parked();
    assert!(cx.update(|_, cx| second.read(cx).unwrap().shown(cx).has_books));
    assert!(!canvas.read_with(cx, |canvas, cx| canvas.shown(cx).has_books), "the other window stays as it is");
}
