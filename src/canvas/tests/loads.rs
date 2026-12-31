//! Pictures from the web wait in every text, whoever wrote it, until the person loads them.

use super::*;
use crate::{
    book::json_canvas,
    settings::access::{self, Kind},
    text::{figure::Web, layout::Allow},
};
use gpui::WindowHandle;

const CAT: &str = "![a cat](https://127.0.0.1:9/cat.png)";
const DOG: &str = "![a dog](https://127.0.0.1:9/dog.png)";

fn last(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> String {
    ids(canvas_view, cx).pop().unwrap()
}

/// How many pictures of a document wait.
fn waiting(canvas_view: &CanvasView, id: &str) -> usize {
    canvas_view.cards[canvas_view.index_of(id).unwrap()].parsed.figures.iter().filter(|figure| figure.web == Web::Blocked).count()
}

fn waits(canvas_view: &Entity<CanvasView>, id: &str, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| waiting(canvas_view, id))
}

fn note(canvas_view: &Entity<CanvasView>, text: &str, cx: &mut VisualTestContext) -> String {
    canvas_view.update(cx, |canvas_view, cx| canvas_view.add_note(1, None, text, true, cx));
    last(canvas_view, cx)
}

/// Shows a canvas with this text in another window.
fn another(canvas_view: &Entity<CanvasView>, text: &str, cx: &mut VisualTestContext) -> (WindowHandle<CanvasView>, String) {
    let store = store_of(canvas_view, cx);
    let window = cx.add_window(|_, cx| CanvasView::new(store.clone(), Saver::new(store, |_| {}), cx));
    let canvas = Canvas::new("Other", text, None);
    let root = canvas.root_id.clone();
    let _ = cx.update(|_, cx| window.update(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &canvas_view.loads, cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    }));
    cx.run_until_parked();
    (window, root)
}

fn waits_there(window: WindowHandle<CanvasView>, id: &str, cx: &mut VisualTestContext) -> usize {
    cx.run_until_parked();
    cx.update(|_, cx| waiting(window.read(cx).unwrap(), id))
}

#[gpui::test]
fn pictures_of_an_own_note_wait_too(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_note(point(px(300.), px(700.)), window, cx));
    cx.simulate_input(CAT);
    cx.simulate_keystrokes("enter");
    let id = last(&canvas_view, cx);
    assert_eq!(waits(&canvas_view, &id, cx), 1);
}

#[gpui::test]
fn a_loaded_picture_shows_everywhere_and_another_one_waits(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let id = note(&canvas_view, CAT, cx);
    let (window, root) = another(&canvas_view, &format!("{CAT} and {DOG}"), cx);
    assert_eq!((waits(&canvas_view, &id, cx), waits_there(window, &root, cx)), (1, 2));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.load_pictures(canvas_view.index_of(&id).unwrap(), cx));
    assert_eq!((waits(&canvas_view, &id, cx), waits_there(window, &root, cx)), (0, 1));
    // An agent puts other words into the address.
    canvas_view.update(cx, |canvas_view, cx| canvas_view.write_note(canvas_view.index_of(&id).unwrap(), &format!("{CAT} ![](https://127.0.0.1:9/cat.png?said=secret)"), cx));
    assert_eq!(waits(&canvas_view, &id, cx), 1);
}

#[gpui::test]
fn every_picture_loads_until_the_person_wants_to_be_asked_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let id = note(&canvas_view, CAT, cx);
    let (window, root) = another(&canvas_view, DOG, cx);
    let button = canvas_view.read_with(cx, |canvas_view, _| canvas_view.allow_button(canvas_view.index_of(&id).unwrap(), Allow::AllImages));
    assert!(button.is_some());
    cx.update(|_, cx| access::set(Kind::Images, true, cx));
    assert_eq!((waits(&canvas_view, &id, cx), waits_there(window, &root, cx)), (0, 0));
    // Also in a text that comes later.
    let later = note(&canvas_view, DOG, cx);
    assert_eq!(waits(&canvas_view, &later, cx), 0);
    cx.update(|_, cx| access::set(Kind::Images, false, cx));
    assert_eq!((waits(&canvas_view, &id, cx), waits_there(window, &root, cx)), (1, 1));
}

#[gpui::test]
fn a_canvas_follows_what_the_person_allowed_while_it_was_read(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    for is_allowed in [true, false] {
        let canvas = Canvas::new("Slow", CAT, None);
        let root = canvas.root_id.clone();
        let cards = canvas_view.update(cx, |canvas_view, cx| card::read_cards(&canvas, &canvas_view.loads, cx.text_system()));
        cx.update(|_, cx| access::set(Kind::Images, is_allowed, cx));
        // Before the first frame, which would load the picture.
        let waits = canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.show(canvas, cards, window, cx);
            waiting(canvas_view, &root)
        });
        assert_eq!(waits, usize::from(!is_allowed));
    }
}

#[gpui::test]
fn nothing_on_the_disk_says_what_was_loaded(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let id = note(&canvas_view, CAT, cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let before = json_canvas::write(canvas_view.canvas.as_ref().unwrap(), &json!("2"));
        canvas_view.load_pictures(canvas_view.index_of(&id).unwrap(), cx);
        assert_eq!(json_canvas::write(canvas_view.canvas.as_ref().unwrap(), &json!("2")), before);
        canvas_view.save_soon(false, cx);
        canvas_view.save();
        assert!(canvas_view.saver.flush().is_none());
    });
    let folder = store_of(&canvas_view, cx).folder().join("books");
    assert!(!folder.join("loads").exists());
    // The next start reads the canvas without anything that was allowed.
    let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.store.load(&canvas_view.canvas.as_ref().unwrap().id)).unwrap().unwrap();
    let cards = cx.update(|_, cx| card::read_cards(&canvas, &Default::default(), cx.text_system()));
    let card = cards.iter().find(|card| card.id == id).unwrap();
    assert_eq!(card.parsed.blocked().count(), 1);
}
