//! Pinned windows, the keyboard and the search.

use super::*;

fn show_all_cards(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.update_in(cx, |canvas, _, cx| canvas.show_all(true, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn a_pinned_card_keeps_its_window_and_returns_to_its_place(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let pin = |canvas: &Canvas| canvas.hole.as_ref().unwrap().node("answer").unwrap().extension("canvas")["pin"].clone();
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of("answer").unwrap());
    canvas.update_in(cx, |canvas, window, cx| canvas.set_pinned(card, true, window, cx));
    cx.run_until_parked();
    let (camera, before) = canvas.read_with(cx, |canvas, _| (canvas.camera_of(card), canvas.camera));
    let head = camera.place(60., 15.);
    cx.simulate_mouse_down(head, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(head + point(px(-40.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(head + point(px(-40.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    canvas.update_in(cx, |canvas, _, cx| canvas.zoom(point(px(5.), px(5.)), 0.8, cx));
    let moved = canvas.read_with(cx, |canvas, _| canvas.camera_of(card));
    assert!((moved.x - camera.x + 40.).abs() < 0.1 && (moved.y - camera.y - 90.).abs() < 0.1 && moved.scale == camera.scale, "{moved:?} {camera:?}");
    canvas.read_with(cx, |canvas, _| {
        assert_ne!(canvas.camera, before);
        assert_eq!(pin(canvas)["x"].as_f64().unwrap() as f32, moved.x);
        let node = canvas.hole.as_ref().unwrap().node("answer").unwrap();
        assert_eq!(node.position, (600., 0.), "its place on the canvas stays");
    });
    // The corner changes only the window.
    let corner = canvas.read_with(cx, |canvas, _| {
        let frame = canvas.cards[card].live().frame();
        moved.place(frame.right() - 5., frame.bottom() - 5.)
    });
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(corner + point(px(50.), px(20.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner + point(px(50.), px(20.)), gpui::MouseButton::Left, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert!((canvas.cards[card].live().w - 420. - 50. / moved.scale).abs() < 0.1 && canvas.cards[card].w == 420.));
    // The document opens again with its window.
    canvas.update_in(cx, |canvas, window, cx| {
        let hole = canvas.hole.clone().unwrap();
        let cards = card::read_cards(&hole, cx.text_system());
        canvas.show(hole, cards, window, cx);
        assert_eq!((canvas.pins.len(), canvas.camera_of(card)), (1, moved));
    });
    let badge = moved.place(20., 17.);
    cx.run_until_parked();
    cx.simulate_click(badge, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert!(canvas.pins.is_empty() && pin(canvas).is_null()));
}

#[gpui::test]
fn tab_goes_from_card_to_card_and_enter_presses_what_it_reached(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let keyed = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| (0..canvas.cards.len()).find(|card| canvas.is_keyed(*card)).map(|card| canvas.cards[card].id.clone()));
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    assert_eq!(keyed(cx).as_deref(), Some("answer"), "it starts where the person was last");
    cx.simulate_keystrokes("tab enter");
    // A button is pressed when the key comes up.
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas.read_with(cx, |canvas, _| assert!(canvas.hole.as_ref().unwrap().nodes["answer"].collapsed, "the first button folds the card"));
    for _ in 0..12 {
        cx.simulate_keystrokes("tab");
        if keyed(cx).as_deref() == Some("placed") {
            break;
        }
    }
    assert_eq!(keyed(cx).as_deref(), Some("placed"));
    cx.simulate_keystrokes("shift-tab");
    assert_eq!(keyed(cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("escape space");
    canvas.read_with(cx, |canvas, _| assert!(canvas.reader.is_shown && canvas.keyed.is_none()));
}

#[gpui::test]
fn the_search_unfolds_a_card_and_starts_a_note(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, _, cx| canvas.fold(canvas.index_of("answer").unwrap(), fold::Scope::Card, cx));
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input("words of ans");
    cx.simulate_keystrokes("down up enter");
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.palette.is_none() && !canvas.hole.as_ref().unwrap().nodes["answer"].collapsed);
        assert!(canvas.glide.is_none(), "the keyboard is there at once");
        assert_eq!(canvas.flash.unwrap().0, canvas.index_of("answer").unwrap());
    });
    cx.simulate_keystrokes("cmd-k");
    cx.simulate_input("new no");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Hello");
    cx.simulate_keystrokes("enter");
    assert_eq!(ids(&canvas, cx).len(), 4);
}
