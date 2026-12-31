//! What a person does on the pages of a PDF, in a window that exists only in memory.

use super::*;
use crate::{canvas::{agent, card, keys}, ingest, settings::questions::Questions, store::{Saver, Store}};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use std::path::Path;

/// Opens a PDF from the fixtures in the reader and waits for the text of its first page.
fn read<'a>(name: &str, cx: &'a mut TestAppContext) -> (Entity<CanvasView>, Store, &'a mut VisualTestContext) {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    let canvas = ingest::open(&store, &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdfs").join(name), &|_| {}).unwrap();
    cx.update(|cx| {
        cx.set_global(Theme::light());
        cx.set_global(Questions::default());
        gpui_base::init(cx);
        cx.bind_keys(crate::composer::keys());
        cx.bind_keys(keys());
        agent::prepare(&store, cx);
    });
    let saver = Saver::new(store.clone(), |_| {});
    let own = store.clone();
    let (canvas_view, cx) = cx.add_window_view(|_, cx| CanvasView::new(own, saver, cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        window.activate_window();
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
        canvas_view.open_in_reader(&canvas_view.current.clone(), window, cx);
        canvas_view.reader.flight = None;
    });
    cx.executor().allow_parking();
    let has_text = |canvas_view: &CanvasView| canvas_view.pdfs.open.values().any(|pdf| pdf.text(0).is_some());
    for _ in 0..500 {
        cx.run_until_parked();
        if canvas_view.read_with(cx, |canvas_view, _| has_text(canvas_view)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
        canvas_view.update(cx, |_, cx| cx.notify());
    }
    assert!(canvas_view.read_with(cx, |canvas_view, _| has_text(canvas_view)), "the text of the page is read");
    (canvas_view, store, cx)
}

/// Where a place of the first page is in the window.
fn at(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext, place: PagePoint) -> Point<Pixels> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.pdf_ground(0, Surface::Reader).unwrap().place(canvas_view.pdf_view(0, Surface::Reader).unwrap().on_view(0, place)))
}

fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>) {
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.simulate_mouse_down(from, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::none());
}

fn last(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> crate::book::Document {
    canvas_view.read_with(cx, |canvas_view, _| (**canvas_view.canvas.as_ref().unwrap().documents.values().last().unwrap()).clone())
}

#[gpui::test]
fn a_note_on_selected_text_and_a_note_on_an_area_keep_their_places(cx: &mut TestAppContext) {
    let (canvas_view, store, cx) = read("mixed.pdf", cx);
    let (from, to) = (at(&canvas_view, cx, [115.4, 725.]), at(&canvas_view, cx, [189.7, 725.]));
    drag(cx, from, to);
    cx.simulate_input("A note");
    cx.simulate_keystrokes("enter");
    let note = last(&canvas_view, cx);
    assert_eq!((note.markdown.as_str(), note.is_docked(), note.origin["selected_text"].as_str()), ("A note", true, Some("columns")));
    let anchor = &note.origin["anchor"];
    assert_eq!((&anchor["offset_start"], &anchor["pdf"]["kind"], &anchor["pdf"]["fragments"][0]["page"]), (&json!(0), &json!("text"), &json!(1)));
    let bounds = crate::pdf::bounds_of(&anchor["pdf"], 1).unwrap();
    assert!((bounds[0] - 115.34).abs() < 0.01 && (bounds[2] - 189.8).abs() < 0.01, "{bounds:?}");

    canvas_view.update(cx, |canvas_view, cx| canvas_view.press_pdf(0, Surface::Reader, Press::Area, cx));
    let (from, to) = (at(&canvas_view, cx, [190., 350.]), at(&canvas_view, cx, [430., 180.]));
    drag(cx, from, to);
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.popup.is_some() && canvas_view.pdfs.open.values().all(|pdf| pdf.draws_area.is_none())));
    cx.simulate_input("The box");
    cx.simulate_keystrokes("enter");
    let area = last(&canvas_view, cx);
    assert_eq!((&area.origin["anchor"]["pdf"]["kind"], area.origin["selected_text"].as_str()), (&json!("region"), Some("Figure 1: A red box")));
    let bounds = crate::pdf::bounds_of(&area.origin["anchor"]["pdf"], 1).unwrap();
    assert!([190., 180., 430., 350.].iter().zip(bounds).all(|(a, b)| (a - b).abs() < 0.5), "{bounds:?}");
    // The marks are in the order of the page, and each can be found at its place.
    let place = at(&canvas_view, cx, [150., 725.]);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.pdf_marks(0), canvas_view.pdf_mark_at(0, place)), (vec![1, 2], Some(1))));
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("columns");
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.found_cards(), [note.id.as_str(), canvas_view.cards[0].id.as_str()], "the words of a PDF can be found"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn escape_and_a_slip_draw_no_area_and_the_place_is_saved(cx: &mut TestAppContext) {
    let (canvas_view, store, cx) = read("mixed.pdf", cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.press_pdf(0, Surface::Reader, Press::Area, cx));
    let from = at(&canvas_view, cx, [190., 350.]);
    drag(cx, from, from + point(px(5.), px(60.)));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.popup.is_none(), "it is too narrow"));
    cx.simulate_keystrokes("escape");
    canvas_view.read_with(cx, |canvas_view, _| assert!(!canvas_view.reader.is_shown && canvas_view.pdfs.open.values().all(|pdf| pdf.draws_area.is_none()), "Escape puts the tool away and returns to the canvas view"));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader(&canvas_view.current.clone(), window, cx));
    cx.run_until_parked();
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.press_pdf(0, Surface::Reader, Press::Larger, cx);
        canvas_view.pdf_scrolled(0, Surface::Reader, (0., -300.), cx);
    });
    let state = canvas_view.read_with(cx, |canvas_view, _| canvas_view.view_state());
    let place = &state["pdf"][place_key(&canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone()), Surface::Reader)];
    assert_eq!((&place["page"], &place["zoom"]), (&json!(1), &json!(1.25)));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_pinch_zooms_the_pages_of_a_card_only_after_a_click_on_it(cx: &mut TestAppContext) {
    let (canvas_view, store, cx) = read("mixed.pdf", cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.close_reader(window, cx);
        canvas_view.reader.flight = None;
        canvas_view.camera = canvas_view.camera_for(0);
        cx.notify();
    });
    cx.run_until_parked();
    let zooms = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| (canvas_view.camera.scale, canvas_view.pdf_view(0, Surface::Card).unwrap().zoom));
    let at = canvas_view.read_with(cx, |canvas_view, _| canvas_view.pdf_ground(0, Surface::Card).unwrap().area.center());
    let before = zooms(cx);
    cx.simulate_event(gpui::PinchEvent { position: at, delta: 0.1, ..Default::default() });
    let after = zooms(cx);
    assert!(after.0 > before.0 && after.1 == before.1, "{before:?} {after:?}");
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_event(gpui::PinchEvent { position: at, delta: 0.1, ..Default::default() });
    let last = zooms(cx);
    assert!(last.0 == after.0 && last.1 > after.1, "{after:?} {last:?}");
    std::fs::remove_dir_all(store.folder()).unwrap();
}
