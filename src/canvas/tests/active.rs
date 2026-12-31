//! What the pointer moves before and after a click makes a card the selected one.

use super::*;
use gpui::{MouseButton, PinchEvent, Pixels, Point};

/// A short card at the left and one at the right with more text than it shows.
fn open_two(cx: &mut TestAppContext) -> (Entity<CanvasView>, &mut VisualTestContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let mut canvas = Canvas::new("Root", "Short words.", None);
        let markdown = "A paragraph of the long text.\n\n".repeat(60);
        canvas.create(New { id: "long".into(), parent_id: Some(canvas.root_id.clone()), markdown, position: (600., 0.), ..Default::default() }, "now").unwrap();
        canvas.set_view_state(&json!({ "view": { "x": 20, "y": 100, "scale": 1 }, "mode": "canvas", "node_id": canvas.root_id }));
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas_view, cx)
}

const LONG: usize = 1;

/// A place on a card, from its top left corner.
fn on(canvas_view: &Entity<CanvasView>, card: usize, x: f32, y: f32, cx: &VisualTestContext) -> Point<Pixels> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.place(canvas_view.cards[card].x + x, canvas_view.cards[card].y + y))
}

/// Canvas below the short card.
fn empty() -> Point<Pixels> {
    point(px(300.), px(740.))
}

fn camera(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Camera {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.camera)
}

fn scrolled(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> f32 {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].scroll)
}

fn drag(from: Point<Pixels>, cx: &mut VisualTestContext) {
    let to = from + point(px(50.), px(30.));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

fn double_click(at: Point<Pixels>, cx: &mut VisualTestContext) {
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
        cx.simulate_event(MouseUpEvent { button: MouseButton::Left, position: at, click_count, ..Default::default() });
    }
}

/// Two fingers that touch the trackpad anew.
fn swipe(at: Point<Pixels>, y: f32, cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Pixels(point(px(0.), px(y))), touch_phase: TouchPhase::Started, ..Default::default() });
}

/// One step of a wheel that has rested.
fn wheel(canvas_view: &Entity<CanvasView>, at: Point<Pixels>, lines: f32, cx: &mut VisualTestContext) {
    canvas_view.update(cx, |canvas_view, _| canvas_view.scroll.end());
    cx.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Lines(point(0., lines)), ..Default::default() });
}

#[gpui::test]
fn a_drag_of_the_text_moves_the_canvas_view_until_a_click_selects_the_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let before = camera(&canvas_view, cx);
    drag(on(&canvas_view, LONG, 60., 120., cx), cx);
    let after = camera(&canvas_view, cx);
    assert_eq!((after.x - before.x, after.y - before.y), (50., 30.));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.cards[LONG].x == 600. && canvas_view.selection.is_none(), "neither the card nor its text was dragged"));

    cx.simulate_click(on(&canvas_view, LONG, 60., 120., cx), Modifiers::none());
    drag(on(&canvas_view, LONG, 60., 120., cx), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.selection.as_ref().is_some_and(|selection| selection.card == LONG && !selection.range.is_empty())));
    assert_eq!(camera(&canvas_view, cx), after, "the canvas view stays under a selected card");
}

#[gpui::test]
fn a_drag_of_the_title_moves_the_card_without_a_click_first(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let before = camera(&canvas_view, cx);
    drag(on(&canvas_view, LONG, 60., 15., cx), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.cards[LONG].x, canvas_view.cards[LONG].y), (650., 30.)));
    drag(on(&canvas_view, LONG, 60., 15., cx), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.cards[LONG].x, canvas_view.cards[LONG].y), (700., 60.)));
    assert_eq!(camera(&canvas_view, cx), before, "the canvas view stays");
}

#[gpui::test]
fn a_hand_that_shakes_during_a_click_does_not_move_the_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let at = on(&canvas_view, LONG, 60., 15., cx);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at + point(px(2.), px(1.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at + point(px(2.), px(1.)), MouseButton::Left, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.cards[LONG].x, canvas_view.selected_card.as_deref()), (600., Some("long"))));
}

#[gpui::test]
fn a_hand_that_shakes_during_a_click_does_not_move_the_canvas_view(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let (before, at) = (camera(&canvas_view, cx), on(&canvas_view, LONG, 60., 120., cx));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at + point(px(2.), px(1.)), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at + point(px(2.), px(1.)), MouseButton::Left, Modifiers::none());
    swipe(at, -40., cx);
    assert_eq!((camera(&canvas_view, cx), scrolled(&canvas_view, cx)), (before, 40.));
}

#[gpui::test]
fn two_fingers_scroll_only_the_selected_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let before = camera(&canvas_view, cx);
    swipe(on(&canvas_view, LONG, 60., 120., cx), -30., cx);
    let after = camera(&canvas_view, cx);
    assert_eq!((after.y - before.y, scrolled(&canvas_view, cx)), (-60., 0.));

    cx.simulate_click(on(&canvas_view, LONG, 60., 120., cx), Modifiers::none());
    swipe(on(&canvas_view, LONG, 60., 120., cx), -30., cx);
    assert_eq!((camera(&canvas_view, cx), scrolled(&canvas_view, cx)), (after, 30.));
    swipe(on(&canvas_view, LONG, 60., 120., cx), -90_000., cx);
    swipe(on(&canvas_view, LONG, 60., 120., cx), -30., cx);
    assert_eq!(camera(&canvas_view, cx), after, "the canvas view stays at the end of the text");
    swipe(empty(), -30., cx);
    assert_eq!(camera(&canvas_view, cx).y - after.y, -60., "beside the card the canvas view moves");
}

#[gpui::test]
fn a_selected_card_that_shows_all_its_text_lets_the_canvas_view_move(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let at = on(&canvas_view, 0, 60., 50., cx);
    cx.simulate_click(at, Modifiers::none());
    let before = camera(&canvas_view, cx);
    swipe(at, -30., cx);
    assert_eq!(camera(&canvas_view, cx).y - before.y, -60.);
}

#[gpui::test]
fn a_wheel_zooms_the_canvas_view_and_scrolls_the_selected_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    for at in [empty(), on(&canvas_view, LONG, 60., 120., cx)] {
        let (before, under) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.camera.scale, canvas_view.to_canvas_view(at)));
        wheel(&canvas_view, at, 1., cx);
        let (after, still) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.camera.scale, canvas_view.to_canvas_view(at)));
        assert!((after / before - 0.1_f32.exp()).abs() < 0.001, "one step zooms by about a tenth");
        assert!((under.0 - still.0).abs() < 0.01 && (under.1 - still.1).abs() < 0.01, "the place under the pointer stays");
        wheel(&canvas_view, at, -1., cx);
    }
    let at = on(&canvas_view, LONG, 60., 120., cx);
    cx.simulate_click(at, Modifiers::none());
    let before = camera(&canvas_view, cx);
    wheel(&canvas_view, at, -1., cx);
    assert_eq!(camera(&canvas_view, cx), before);
    assert!((scrolled(&canvas_view, cx) - 40. / before.scale).abs() < 0.01);
}

#[gpui::test]
fn escape_or_a_click_in_the_canvas_view_leaves_the_selected_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let is_active = |cx: &mut VisualTestContext| {
        let before = scrolled(&canvas_view, cx);
        swipe(on(&canvas_view, LONG, 60., 120., cx), -10., cx);
        scrolled(&canvas_view, cx) != before
    };
    cx.simulate_click(on(&canvas_view, LONG, 60., 120., cx), Modifiers::none());
    drag(empty(), cx);
    assert!(is_active(cx), "moving the canvas view keeps the card selected");
    cx.simulate_keystrokes("escape");
    assert!(!is_active(cx));
    cx.simulate_click(on(&canvas_view, LONG, 60., 120., cx), Modifiers::none());
    assert!(is_active(cx));
    cx.simulate_click(empty(), Modifiers::none());
    assert!(!is_active(cx));
}

#[gpui::test]
fn the_first_click_already_presses_a_button_and_two_open_the_reader(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let fold = |cx: &VisualTestContext| {
        let from_right = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].buttons().find(|(part, ..)| *part == Part::Collapse).unwrap().2);
        let w = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].w);
        on(&canvas_view, LONG, w - from_right + 12., 17., cx)
    };
    cx.simulate_click(fold(cx), Modifiers::none());
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].is_collapsed));
    cx.simulate_click(fold(cx), Modifiers::none());
    cx.simulate_click(empty(), Modifiers::none());
    double_click(on(&canvas_view, LONG, 250., 15., cx), cx);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.reader.is_shown));
}

#[gpui::test]
fn two_clicks_on_the_words_of_a_title_open_the_reader(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let words = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].title_left() + 5.);
    double_click(on(&canvas_view, LONG, words, 15., cx), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.reader.is_shown && canvas_view.current == "long" && canvas_view.renaming.is_none()));
}

/// Rests the pointer for longer than a tip needs to appear.
fn rest(at: Point<Pixels>, cx: &mut VisualTestContext) {
    // The first move lays the clear elements over the card, and the next one is on them.
    for step in [0., 1.] {
        cx.simulate_mouse_move(at + point(px(step), px(0.)), None, Modifiers::none());
        cx.run_until_parked();
    }
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

#[gpui::test]
fn the_tip_about_dragging_never_covers_another_tip(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let beside = on(&canvas_view, LONG, 250., 15., cx);
    rest(beside, cx);
    assert!(cx.debug_bounds("tip: Click, then drag to move card").is_none() && cx.debug_bounds("tip: Drag to move card · Shift-drag to move branch").is_none());
    cx.simulate_click(beside, Modifiers::none());
    rest(beside, cx);
    assert!(cx.debug_bounds("tip: Drag to move card · Shift-drag to move branch").is_some());
    // The pointer goes on to a button, whose tip needs a moment. Until then no other tip is there.
    let button = canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[LONG].w - canvas_view.cards[LONG].buttons().find(|(part, ..)| *part == Part::Collapse).unwrap().2 + 12.);
    let button = on(&canvas_view, LONG, button, 17., cx);
    cx.simulate_mouse_move(button, None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_move(button + point(px(1.), px(0.)), None, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("tip: Drag to move card · Shift-drag to move branch").is_none());
    rest(button, cx);
    assert!(cx.debug_bounds("tip: Collapse card · Right-click toggles branch").is_some());
    let (w, h) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.cards[LONG].w, canvas_view.cards[LONG].height()));
    rest(on(&canvas_view, LONG, w - 6., h - 6., cx), cx);
    assert!(cx.debug_bounds("tip: Drag to resize · double-click to reset").is_some());
}

#[gpui::test]
fn a_card_does_not_notice_the_pointer_under_a_window(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let at = on(&canvas_view, LONG, 60., 120., cx);
    let hovers = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(empty(), None, Modifiers::none());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        canvas_view.read_with(cx, |canvas_view, _| canvas_view.hovered == Some(LONG))
    };
    assert!(hovers(cx));
    // The settings, the shortcuts and the search.
    for keys in ["cmd-,", "cmd-/", "cmd-f"] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert!(!hovers(cx), "{keys} opens a window over the card");
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(hovers(cx), "the window of {keys} is closed");
    }
    // A window that opens where the pointer rests.
    cx.simulate_keystrokes("cmd-/");
    cx.run_until_parked();
    cx.simulate_mouse_move(at + point(px(1.), px(0.)), None, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.hovered, None));
}

#[gpui::test]
fn nothing_below_a_card_opens_a_field(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let (x, y) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.cards[LONG].w / 2., canvas_view.cards[LONG].height()));
    cx.simulate_mouse_move(on(&canvas_view, LONG, x, y - 5., cx), None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_click(on(&canvas_view, LONG, x, y + 12., cx), Modifiers::none());
    canvas_view.update_in(cx, |canvas_view, window, _| assert!(canvas_view.writing.is_none() && canvas_view.focus.is_focused(window)));
}

#[gpui::test]
fn a_pinch_zooms_the_canvas_view_over_any_card_with_text(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_two(cx);
    let at = on(&canvas_view, LONG, 60., 120., cx);
    for _ in 0..2 {
        let before = camera(&canvas_view, cx).scale;
        cx.simulate_event(PinchEvent { position: at, delta: 0.1, ..Default::default() });
        assert!((camera(&canvas_view, cx).scale / before - 1.1).abs() < 0.001);
        cx.simulate_click(at, Modifiers::none());
    }
}
