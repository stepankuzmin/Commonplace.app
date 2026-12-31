//! Pinned windows, the keyboard and the search.

use super::*;

fn show_all_cards(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    canvas_view.update_in(cx, |canvas_view, _, cx| canvas_view.show_all(true, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn reduced_motion_opens_the_reader_without_a_flight(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes("enter");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.reader.is_shown);
        assert!(canvas_view.reader.flight.is_none());
    });
}

#[gpui::test]
fn a_pinned_card_keeps_its_window_and_returns_to_its_place(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let pin = |canvas_view: &CanvasView| canvas_view.canvas.as_ref().unwrap().document("answer").unwrap().extension("canvas")["pin"].clone();
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("answer").unwrap());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.set_pinned(card, true, window, cx));
    cx.run_until_parked();
    let (camera, before) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.camera_of(card), canvas_view.camera));
    let head = camera.place(60., 15.);
    cx.simulate_mouse_down(head, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(head + point(px(-40.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(head + point(px(-40.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    canvas_view.update_in(cx, |canvas_view, _, cx| canvas_view.zoom(point(px(5.), px(5.)), 0.8, cx));
    let moved = canvas_view.read_with(cx, |canvas_view, _| canvas_view.camera_of(card));
    assert!((moved.x - camera.x + 40.).abs() < 0.1 && (moved.y - camera.y - 90.).abs() < 0.1 && moved.scale == camera.scale, "{moved:?} {camera:?}");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_ne!(canvas_view.camera, before);
        assert_eq!(pin(canvas_view)["x"].as_f64().unwrap() as f32, moved.x);
        let document = canvas_view.canvas.as_ref().unwrap().document("answer").unwrap();
        assert_eq!(document.position, (600., 0.), "its place in the canvas view stays");
    });
    // The corner changes only the window.
    let corner = canvas_view.read_with(cx, |canvas_view, _| {
        let frame = canvas_view.cards[card].live().frame();
        moved.place(frame.right() - 5., frame.bottom() - 5.)
    });
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(corner + point(px(50.), px(20.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner + point(px(50.), px(20.)), gpui::MouseButton::Left, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert!((canvas_view.cards[card].live().w - 420. - 50. / moved.scale).abs() < 0.1 && canvas_view.cards[card].w == 420.));
    // The document opens again with its window.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let canvas = canvas_view.canvas.clone().unwrap();
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
        assert_eq!((canvas_view.pins.len(), canvas_view.camera_of(card)), (1, moved));
    });
    let badge = moved.place(20., 17.);
    cx.run_until_parked();
    cx.simulate_click(badge, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.pins.is_empty() && pin(canvas_view).is_null()));
}

#[gpui::test]
fn control_tab_goes_from_card_to_card_and_enter_presses_what_it_reached(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let keyed = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| (0..canvas_view.cards.len()).find(|card| canvas_view.is_keyed(*card)).map(|card| canvas_view.cards[card].id.clone()));
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(keyed(cx).as_deref(), Some("answer"), "it starts where the person was last");
    cx.simulate_keystrokes("ctrl-tab enter");
    // A button is pressed when the key comes up.
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.canvas.as_ref().unwrap().documents["answer"].collapsed, "the first button collapses the card"));
    for _ in 0..12 {
        cx.simulate_keystrokes("ctrl-tab");
        if keyed(cx).as_deref() == Some("placed") {
            break;
        }
    }
    assert_eq!(keyed(cx).as_deref(), Some("placed"));
    cx.simulate_keystrokes("ctrl-shift-tab");
    assert_eq!(keyed(cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("escape enter");
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.reader.is_shown && canvas_view.keyed.is_none()));
}

#[gpui::test]
fn the_keys_work_after_a_click_on_a_button_at_the_top(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    cx.run_until_parked();
    let click = |button: &'static str, cx: &mut VisualTestContext| {
        let place = cx.debug_bounds(button).expect("the button is there").center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    };
    click("zoom-in", cx);
    cx.simulate_keystrokes("cmd-/");
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.shortcuts.is_some(), "Command-Slash opens the shortcuts"));
    cx.simulate_keystrokes("cmd-/");
    for button in ["larger", "smaller", "theme"] {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let first = canvas_view.canvas.as_ref().unwrap().root_id.clone();
            canvas_view.open_in_reader(&first, window, cx);
        });
        cx.run_until_parked();
        click(button, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| assert!(!canvas_view.reader.is_shown, "Escape closes the reader after {button}"));
    }
}

#[gpui::test]
fn the_search_expands_a_card_and_starts_a_note(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, _, cx| canvas_view.collapse(canvas_view.index_of("answer").unwrap(), fold::Scope::Card, cx));
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("words of ans");
    cx.simulate_keystrokes("down up enter");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.palette.is_none() && !canvas_view.canvas.as_ref().unwrap().documents["answer"].collapsed);
        assert!(canvas_view.glide.is_none(), "the keyboard is there at once");
        assert_eq!(canvas_view.flash.unwrap().0, canvas_view.index_of("answer").unwrap());
    });
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("new no");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Hello");
    cx.simulate_keystrokes("enter");
    assert_eq!(ids(&canvas_view, cx).len(), 4);
}

#[gpui::test]
fn a_card_at_the_edge_of_the_window_carries_the_canvas_view_along(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("placed").unwrap());
    let (head, right, before) = canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[card];
        (canvas_view.camera.place(card.x + 60., card.y + 15.), canvas_view.area.right(), canvas_view.camera)
    });
    let edge = point(right - px(1.), head.y);
    cx.simulate_click(head, Modifiers::none());
    cx.simulate_mouse_down(head, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(edge, gpui::MouseButton::Left, Modifiers::none());
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(10));
        canvas_view.update_in(cx, |canvas_view, window, cx| assert!(canvas_view.step(window, cx)));
    }
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.camera.x < before.x - 3., "the canvas view moves to the left");
        let grabbed = canvas_view.camera.place(canvas_view.cards[card].x + 60., canvas_view.cards[card].y + 15.);
        assert!((grabbed.x - edge.x).abs() < px(0.1), "the card stays under the pointer");
    });
    cx.simulate_mouse_up(edge, gpui::MouseButton::Left, Modifiers::none());
    canvas_view.update_in(cx, |canvas_view, window, cx| assert!(!canvas_view.step_edge_scroll(window, cx)));
}

#[gpui::test]
fn a_branch_that_was_read_and_left_collapses_and_opens_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let is_collapsed = |id: &'static str, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[id].collapsed);
    let wait = |cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, _, _| canvas_view.auto_collapse.age(Duration::from_secs(200)));
        cx.executor().advance_clock(Duration::from_secs(6));
        cx.run_until_parked();
    };
    canvas_view.update_in(cx, |canvas_view, _, cx| {
        canvas_view.store.set_preference("auto-tidy", Some("on")).unwrap();
        canvas_view.read_auto_collapse(cx);
        canvas_view.engage(canvas_view.index_of("placed").unwrap(), cx);
    });
    wait(cx);
    assert!(!is_collapsed("answer", cx), "nobody has read it");
    canvas_view.update_in(cx, |canvas_view, _, cx| {
        canvas_view.engage(canvas_view.index_of("answer").unwrap(), cx);
        canvas_view.engage(canvas_view.index_of("placed").unwrap(), cx);
    });
    canvas_view.update_in(cx, |canvas_view, _, _| canvas_view.hovered = canvas_view.index_of("answer"));
    wait(cx);
    assert!(!is_collapsed("answer", cx), "the pointer is over it");
    canvas_view.update_in(cx, |canvas_view, _, _| canvas_view.hovered = None);
    wait(cx);
    assert!(is_collapsed("answer", cx));
    canvas_view.update_in(cx, |canvas_view, _, cx| canvas_view.collapse(canvas_view.index_of("answer").unwrap(), fold::Scope::Card, cx));
    assert!(!is_collapsed("answer", cx) && !is_collapsed("placed", cx));
}

#[gpui::test]
fn the_reader_gives_back_the_card_and_a_pinned_card_shows_its_place(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let (answer, root) = (canvas_view.index_of("answer").unwrap(), canvas_view.cards.iter().position(|card| card.is_root).unwrap());
        canvas_view.open_in_reader("answer", window, cx);
        // Somebody moved the canvas view far away. The card must be there when the reader goes.
        canvas_view.camera.x = -90_000.;
        canvas_view.close_reader(window, cx);
        assert_eq!(canvas_view.camera, canvas_view.camera_for(answer));
        assert!(canvas_view.flash.is_some_and(|(card, at)| card == answer && at > Instant::now()), "the card stands out when the reader is gone");

        canvas_view.set_pinned(answer, true, window, cx);
        canvas_view.collapse(root, fold::Scope::Card, cx);
        canvas_view.camera.x = -90_000.;
        canvas_view.show_origin(answer, true, cx);
        assert!(!canvas_view.cards[root].is_collapsed, "what is above the card opens");
        assert_eq!(canvas_view.camera, canvas_view.camera_for(answer));

        canvas_view.set_text_size(answer, 1.4, cx);
        let document = canvas_view.canvas.as_ref().unwrap().document("answer").unwrap();
        assert_eq!((document.font_scale, document.extension("canvas")["pin"]["fontScale"].as_f64()), (1., Some(1.4)), "the size belongs to the window");
    });
}

#[gpui::test]
fn a_sideways_swipe_over_the_field_moves_the_trail(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("answer", window, cx));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(210));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.step(window, cx));
    cx.run_until_parked();
    let field = canvas_view.read_with(cx, |canvas_view, _| {
        let index = canvas_view.reader.index_of("answer").unwrap();
        let area = canvas_view.pane_area(&canvas_view.reader.stage.frames()[index]);
        point(area.center().x, area.top() + px(canvas_view.foot_top(index) + 20.))
    });
    for _ in 0..3 {
        cx.simulate_event(ScrollEvent { position: field, delta: ScrollDelta::Pixels(point(px(40.), px(0.))), ..Default::default() });
    }
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.reader.stage.is_moving()));
}

#[gpui::test]
fn the_other_button_collapses_the_branch_and_the_search_opens_a_docked_note(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let button = canvas_view.read_with(cx, |canvas_view, _| {
        let card = canvas_view.cards.iter().find(|card| card.is_root).unwrap();
        let (.., from_right) = card.buttons().find(|(part, ..)| *part == Part::Collapse).unwrap();
        canvas_view.camera.place(card.x + card.w - from_right + 12., card.y + 17.)
    });
    let folded = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents.values().filter(|document| document.collapsed).count());
    cx.simulate_mouse_down(button, gpui::MouseButton::Right, Modifiers::none());
    assert_eq!(folded(cx), 3, "the starting document, its answer and the placed note");
    cx.simulate_mouse_down(button, gpui::MouseButton::Right, Modifiers::none());
    assert_eq!(folded(cx), 0);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("docked");
    let row = canvas_view.read_with(cx, |canvas_view, _| point(canvas_view.area.center().x, canvas_view.area.size.height * 0.13 + px(75.)));
    cx.simulate_mouse_move(row, None, Modifiers::none());
    cx.simulate_click(row, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.palette.is_none() && canvas_view.note.is_some(), "the note is open on its card"));
}

#[gpui::test]
fn the_question_lights_up_and_leads_to_its_source(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let answer = canvas_view.index_of("answer").unwrap();
        canvas_view.ask(answer, Some(asking::Passage::Text(0..5)), "Which words?", None, window, cx);
        let id = canvas_view.cards.last().unwrap().id.clone();
        canvas_view.stop_all_answers();
        canvas_view.open_in_reader(&id, window, cx);
        canvas_view.reader.flight = None;
    });
    cx.run_until_parked();
    let (last, strip) = canvas_view.read_with(cx, |canvas_view, _| {
        let last = canvas_view.reader.panes.len() - 1;
        (last, reader::strip_place(&canvas_view.reader.panes[last], &canvas_view.pane_view(last)).unwrap().0.center())
    });
    cx.simulate_mouse_move(strip, None, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.reader.hovered_strip, Some(last)));
    cx.simulate_click(strip, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.current, "answer"));
}

#[gpui::test]
fn the_question_above_an_answer_names_its_quick_question(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let root = canvas_view.index_of(&canvas_view.current).map(|card| canvas_view.parents[card].unwrap()).unwrap();
        canvas_view.ask(root, Some(crate::canvas::asking::Passage::Text(0..7)), "Really?", Some("eli5"), window, cx);
        canvas_view.ask(root, None, "Really?", Some("eli5"), window, cx);
        let strips: Vec<String> = canvas_view.cards[canvas_view.cards.len() - 2..].iter().map(|card| card.id.clone()).collect::<Vec<_>>().iter().map(|id| {
            canvas_view.open_in_reader(id, window, cx);
            canvas_view.reader.panes.last().unwrap().strip.as_ref().unwrap().parsed.text.split_whitespace().collect::<Vec<_>>().join(" ")
        }).collect();
        let name = cx.global::<Questions>().find(true, "eli5").unwrap().label.to_uppercase();
        assert_eq!(strips, [format!("FROM “Rabbits” — {name} →"), format!("FOLLOW-UP {name} Really?")]);
    });
}

#[gpui::test]
fn the_keyboard_opens_a_note_from_its_dot(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    cx.run_until_parked();
    // The card, its three buttons, and then the dot.
    cx.simulate_keystrokes("ctrl-tab ctrl-tab ctrl-tab ctrl-tab ctrl-tab enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.note.is_some(), "the note is open"));
}

#[gpui::test]
fn passages_inside_each_other_light_up_together(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let place = canvas_view.update_in(cx, |canvas_view, window, cx| {
        for range in [0..12, 8..12] {
            canvas_view.ask(0, Some(crate::canvas::asking::Passage::Text(range)), "?", None, window, cx);
        }
        canvas_view.text_view(0).passage(&(9..11)).unwrap().center()
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(place, None, gpui::Modifiers::default());
    canvas_view.read_with(cx, |canvas_view, _| {
        let (outer, inner) = (canvas_view.cards.len() - 2, canvas_view.cards.len() - 1);
        assert_eq!((canvas_view.pointed.unwrap().child, &canvas_view.around), (inner, &vec![outer]));
        assert!(canvas_view.glows.contains_key(&outer) && canvas_view.glows.contains_key(&inner));
    });
}

#[gpui::test]
fn home_and_end_reach_the_ends_of_a_menu(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_card_menu(1, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("end enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.index_of("answer").is_none(), "the last line deletes the branch"));
}

#[gpui::test]
fn two_fingers_move_the_canvas_view_twice_as_far(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let before = canvas_view.read_with(cx, |canvas_view, _| canvas_view.camera);
    cx.simulate_event(ScrollEvent { position: point(px(20.), px(720.)), delta: ScrollDelta::Pixels(point(px(10.), px(-30.))), ..Default::default() });
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.camera.x - before.x, canvas_view.camera.y - before.y), (20., -60.)));
}

/// The starting document with two answers beside it that stand below each other, and a follow-up below the second one.
fn column(cx: &mut TestAppContext) -> (Entity<CanvasView>, &mut VisualTestContext) {
    let mut canvas = Canvas::new("Root", "Imported words.", None);
    let root = canvas.root_id.clone();
    for (id, parent, position) in [("upper", &*root, (550., 0.)), ("lower", &*root, (550., 200.)), ("below", "lower", (550., 420.))] {
        let ask = crate::book::Ask { document_id: id.into(), parent_id: Some(parent.into()), question: "Why?".into(), is_followup: id == "below", position, ..Default::default() };
        canvas.ask(ask, "1").unwrap();
        canvas.answer(id, Some(id), Some("Short."), None);
    }
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas_view, cx)
}

fn write(canvas_view: &Entity<CanvasView>, id: &str, text: &str, cx: &mut VisualTestContext) {
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer(id, text, cx));
    cx.run_until_parked();
    canvas_view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// The space between the lower edge of one card and the upper edge of another.
fn gap(canvas_view: &Entity<CanvasView>, above: &str, below: &str, cx: &VisualTestContext) -> f32 {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of(below).unwrap()].y - canvas_view.cards[canvas_view.index_of(above).unwrap()].frame().bottom())
}

fn long() -> String {
    "One paragraph.\n\n".repeat(8)
}

#[gpui::test]
fn a_card_that_grows_moves_the_cards_below_it_and_their_branches(cx: &mut TestAppContext) {
    let (canvas_view, cx) = column(cx);
    let before = gap(&canvas_view, "lower", "below", cx);
    write(&canvas_view, "upper", &long(), cx);
    assert!((gap(&canvas_view, "upper", "lower", cx) - place::BETWEEN).abs() < 0.1);
    assert!((gap(&canvas_view, "lower", "below", cx) - before).abs() < 0.1, "the branch comes along");
    // The document has the new places.
    canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        canvas_view.cards.iter().for_each(|card| assert_eq!(canvas.document(&card.id).unwrap().position, (card.x.into(), card.y.into())));
    });
}

#[gpui::test]
fn cards_that_the_person_put_on_top_of_each_other_stay_there(cx: &mut TestAppContext) {
    let (canvas_view, cx) = column(cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let lower = canvas_view.index_of("lower").unwrap();
        let from = (lower, canvas_view.cards[lower].x, canvas_view.cards[lower].y);
        canvas_view.cards[lower].y = 40.;
        canvas_view.keep_positions(&[from], cx);
    });
    write(&canvas_view, "upper", &long(), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.cards[canvas_view.index_of("lower").unwrap()].y, 40.));
}

#[gpui::test]
fn a_question_that_is_changed_and_a_message_below_an_answer_get_room(cx: &mut TestAppContext) {
    let (canvas_view, cx) = column(cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let (upper, lower) = (canvas_view.index_of("upper").unwrap(), canvas_view.index_of("lower").unwrap());
        let from = (lower, canvas_view.cards[lower].x, canvas_view.cards[lower].y);
        canvas_view.cards[lower].y = canvas_view.cards[upper].frame().bottom() + place::BETWEEN;
        canvas_view.keep_positions(&[from], cx);
    });
    canvas_view.update_in(cx, |canvas_view, window, cx| assert!(canvas_view.edit_question(canvas_view.index_of("upper").unwrap(), window, cx)));
    cx.run_until_parked();
    assert!((gap(&canvas_view, "upper", "lower", cx) - place::BETWEEN).abs() < 0.6, "{}", gap(&canvas_view, "upper", "lower", cx));
}

#[gpui::test]
fn a_new_card_does_not_touch_the_cards_of_another_branch(cx: &mut TestAppContext) {
    let (canvas_view, cx) = column(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        // The place below this card belongs to a card of another branch.
        canvas_view.ask(canvas_view.index_of("upper").unwrap(), None, "And?", None, window, cx);
        let new = canvas_view.cards.last().unwrap().frame().grown(place::BETWEEN - 1.);
        assert!(canvas_view.cards[..canvas_view.cards.len() - 1].iter().all(|card| !card.frame().intersects(&new)));
    });
}

/// Presses the lower right corner of a card, moves the pointer and lets go.
fn drag_corner(canvas_view: &Entity<CanvasView>, id: &str, (dx, dy): (f32, f32), cx: &mut VisualTestContext) {
    let corner = canvas_view.read_with(cx, |canvas_view, _| {
        let card = canvas_view.index_of(id).unwrap();
        let frame = canvas_view.cards[card].live().frame();
        canvas_view.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
    });
    // The first click makes the card the selected one.
    cx.simulate_click(corner, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(corner + point(px(dx), px(dy)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner + point(px(dx), px(dy)), gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

/// Asks a question, answers it and shows all cards. Returns the new card and its id.
fn answered(canvas_view: &Entity<CanvasView>, question: &str, answer: &str, cx: &mut VisualTestContext) -> (usize, String) {
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(0, None, question, None, window, cx));
    let (card, id) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.cards.len() - 1, canvas_view.cards.last().unwrap().id.clone()));
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.receive(&id, crate::ai::Part::Text(answer.into()), cx);
        canvas_view.receive(&id, crate::ai::Part::End(Ok("model".into())), cx);
    });
    cx.run_until_parked();
    show_all_cards(canvas_view, cx);
    (card, id)
}

#[gpui::test]
fn a_card_has_the_size_that_was_dragged_whatever_is_in_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (card, id) = answered(&canvas_view, "Why?", "They dig.", cx);
    let size = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| (canvas_view.cards[card].w, canvas_view.cards[card].height()));
    let (scale, before) = (canvas_view.read_with(cx, |canvas_view, _| canvas_view.camera.scale), size(cx));
    let is_about = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5;

    drag_corner(&canvas_view, &id, (0., 200. * scale), cx);
    let tall = size(cx);
    assert!(is_about(tall, (before.0, before.1 + 200.)), "a few words do not hold it back: {before:?} {tall:?}");

    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let canvas = canvas_view.canvas.clone().unwrap();
        let cards = card::read_cards(&canvas, &Default::default(), cx.text_system());
        canvas_view.show(canvas, cards, window, cx);
    });
    cx.run_until_parked();
    assert!(is_about(size(cx), tall), "it is the same after opening the canvas again");

    let long = "Rabbits dig.\n\n".repeat(80);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.keep_answer(&id, &long, cx));
    cx.run_until_parked();
    assert!(is_about(size(cx), tall), "nor does a long text make it grow: {:?}", size(cx));
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.cards[card].overflow() > 500., "the rest of it scrolls"));
}

#[gpui::test]
fn a_click_on_the_corner_leaves_the_size_to_the_text(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    drag_corner(&canvas_view, "answer", (1., 1.), cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of("answer").unwrap()];
        assert!(!canvas_view.canvas.as_ref().unwrap().documents["answer"].has_fixed_height());
        assert_eq!(card.height(), card.full_height());
    });
}

#[gpui::test]
fn a_card_can_be_smaller_than_its_text_and_still_shows_a_question_that_is_changed(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (card, id) = answered(&canvas_view, &"Why do rabbits dig? ".repeat(12), &"They dig.\n\n".repeat(80), cx);
    drag_corner(&canvas_view, &id, (-2000., -2000.), cx);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.cards[card].w, canvas_view.cards[card].height()), SMALLEST));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.edit_question(card, window, cx));
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[card];
        assert!(card.body().h >= card.question_height().unwrap() + 2. * card::INSET.2, "{:?}", card.body());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.cards[card].height(), SMALLEST.1));
}

#[gpui::test]
fn the_reason_of_a_failure_fits_into_a_card_that_gets_narrower(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let reason = "The provider did not answer in time, so there is nothing to show here yet.";
    for tail in [|system: &_, reason: &str| card::unanswered(reason, 420., system), |system: &_, reason: &str| card::failed(reason, true, 420., system)] {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let card = canvas_view.index_of("answer").unwrap();
            let system = canvas_view.system(cx);
            canvas_view.cards[card].change(|card| card.tail = tail(&system, reason));
            for width in [420., 200.] {
                canvas_view.resize(card, (width, 300.), window);
                let (card::Tail::Unanswered(shown) | card::Tail::Failed { reason: shown, .. }) = &canvas_view.cards[card].tail else { panic!("it still says why") };
                assert_eq!(shown.parsed.text, reason);
                assert!(shown.lines.iter().all(|line| line.width <= card::text_width(width)), "{width}: {:?}", shown.lines);
            }
            // A pinned window has a width of its own.
            canvas_view.resize(card, (420., 300.), window);
            canvas_view.canvas.as_mut().unwrap().set_extension("answer", "canvas", json!({ "pin": { "x": 0, "y": 0, "scale": 1, "w": 200, "h": 300 } }));
            let pin = pins::Pin::read(canvas_view.canvas.as_ref().unwrap().document("answer").unwrap(), &canvas_view.cards[card], &system).unwrap();
            let (card::Tail::Unanswered(shown) | card::Tail::Failed { reason: shown, .. }) = &pin.card.tail else { panic!("it says why too") };
            assert!(shown.lines.iter().all(|line| line.width <= card::text_width(200.)), "in the window: {:?}", shown.lines);
        });
    }
}

#[gpui::test]
fn a_double_click_on_the_corner_leaves_the_size_to_the_text_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (_, answer) = answered(&canvas_view, "Why?", "They dig.", cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_note(point(px(900.), px(900.)), window, cx));
    cx.simulate_input("A note of my own");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    show_all_cards(&canvas_view, cx);
    let (root, note) = canvas_view.read_with(cx, |canvas_view, _| (canvas_view.cards[0].id.clone(), canvas_view.cards.last().unwrap().id.clone()));
    let frame = |id: &str, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of(id).unwrap()].live().frame());
    let double_click = |id: &str, cx: &mut VisualTestContext| {
        show_all_cards(&canvas_view, cx);
        let corner = canvas_view.read_with(cx, |canvas_view, _| {
            let card = canvas_view.index_of(id).unwrap();
            let frame = canvas_view.cards[card].live().frame();
            canvas_view.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
        });
        for click_count in [1, 2] {
            cx.simulate_event(MouseDownEvent { position: corner, click_count, button: gpui::MouseButton::Left, ..Default::default() });
            cx.simulate_event(MouseUpEvent { position: corner, click_count, button: gpui::MouseButton::Left, ..Default::default() });
        }
        cx.run_until_parked();
    };
    for id in [&root, &answer, &note] {
        let before = frame(id, cx);
        drag_corner(&canvas_view, id, (60., 90.), cx);
        assert!(frame(id, cx).w > before.w && frame(id, cx).h > before.h);
        double_click(id, cx);
        assert_eq!((frame(id, cx).w, frame(id, cx).h), (before.w, before.h));
        canvas_view.read_with(cx, |canvas_view, _| {
            let document = &canvas_view.canvas.as_ref().unwrap().documents[id.as_str()];
            assert!(!document.has_fixed_height() && document.extension("canvas").is_null());
            assert_eq!(document.size.unwrap().0 as f32, before.w, "it is in the file too");
        });
    }
    // A window goes back to the size of its card, and the card keeps its own.
    let card = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of(&answer).unwrap());
    let before = canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.set_pinned(card, true, window, cx);
        canvas_view.cards[card].frame()
    });
    cx.run_until_parked();
    drag_corner(&canvas_view, &answer, (60., 90.), cx);
    double_click(&answer, cx);
    assert_eq!((frame(&answer, cx).w, frame(&answer, cx).h), (before.w, before.h));
    canvas_view.read_with(cx, |canvas_view, _| {
        let document = &canvas_view.canvas.as_ref().unwrap().documents[&answer];
        assert_eq!((document.extension("canvas")["pin"]["w"].as_f64(), document.has_fixed_height()), (Some(before.w.into()), false));
    });
}

/// A place on the lower right corner of a card.
fn corner_of(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = canvas_view.index_of(id).unwrap();
        let frame = canvas_view.cards[card].live().frame();
        canvas_view.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
    })
}

fn press(at: Point<Pixels>, click_count: usize, cx: &mut VisualTestContext) {
    cx.simulate_event(MouseDownEvent { position: at, click_count, button: gpui::MouseButton::Left, ..Default::default() });
}

fn release(at: Point<Pixels>, click_count: usize, cx: &mut VisualTestContext) {
    cx.simulate_event(MouseUpEvent { position: at, click_count, button: gpui::MouseButton::Left, ..Default::default() });
    cx.run_until_parked();
}

/// How large a card is in the canvas view and in the file.
fn sizes(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> [(i32, i32); 2] {
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of(id).unwrap()];
        let (w, h) = canvas_view.canvas.as_ref().unwrap().documents[id].size.unwrap_or_default();
        [(card.w.round() as i32, card.height().round() as i32), (w.round() as i32, h.round() as i32)]
    })
}

#[gpui::test]
fn a_card_that_is_not_selected_is_resized_by_its_corner(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = None);
    let (corner, camera, [before, _]) = (corner_of(&canvas_view, "answer", cx), canvas_view.read_with(cx, |canvas_view, _| canvas_view.camera), sizes(&canvas_view, "answer", cx));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_eq!(canvas_view.cursor(corner), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(canvas_view.hovered_corner, canvas_view.index_of("answer"), "it lights up");
    });
    press(corner, 1, cx);
    cx.simulate_mouse_move(corner + point(px(80.), px(120.)), gpui::MouseButton::Left, Modifiers::none());
    release(corner + point(px(80.), px(120.)), 1, cx);
    let [shown, saved] = sizes(&canvas_view, "answer", cx);
    assert!(shown.0 > before.0 && shown.1 > before.1 && saved == shown, "{before:?} {shown:?} {saved:?}");
    canvas_view.read_with(cx, |canvas_view, _| {
        assert_eq!(canvas_view.camera, camera, "the canvas view stays");
        assert!(canvas_view.is_active(canvas_view.index_of("answer").unwrap()));
    });
}

#[gpui::test]
fn a_second_quick_press_on_the_corner_resizes_when_the_pointer_moves(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    drag_corner(&canvas_view, "answer", (60., 90.), cx);
    let [before, _] = sizes(&canvas_view, "answer", cx);
    let corner = corner_of(&canvas_view, "answer", cx);
    press(corner, 1, cx);
    release(corner, 1, cx);
    press(corner, 2, cx);
    assert_eq!(sizes(&canvas_view, "answer", cx)[0], before, "it waits for what the pointer does");
    cx.simulate_mouse_move(corner + point(px(40.), px(30.)), gpui::MouseButton::Left, Modifiers::none());
    release(corner + point(px(40.), px(30.)), 2, cx);
    let [shown, saved] = sizes(&canvas_view, "answer", cx);
    assert!(shown.0 > before.0 && shown.1 > before.1 && saved == shown, "{before:?} {shown:?} {saved:?}");
}

#[gpui::test]
fn what_was_dragged_is_saved_when_nobody_tells_of_the_release(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    show_all_cards(&canvas_view, cx);
    let corner = corner_of(&canvas_view, "answer", cx);
    press(corner, 1, cx);
    release(corner, 1, cx);
    press(corner, 1, cx);
    cx.simulate_mouse_move(corner + point(px(60.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    // The next thing the canvas view hears is a pointer without a button.
    cx.simulate_mouse_move(corner + point(px(200.), px(200.)), None, Modifiers::none());
    let [shown, saved] = sizes(&canvas_view, "answer", cx);
    assert_eq!(saved, shown);
    let head = canvas_view.read_with(cx, |canvas_view, _| canvas_view.place(canvas_view.cards[canvas_view.index_of("placed").unwrap()].x + 60., 15.));
    press(head, 1, cx);
    cx.simulate_mouse_move(head + point(px(-40.), px(70.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(head + point(px(-90.), px(200.)), None, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| {
        let card = &canvas_view.cards[canvas_view.index_of("placed").unwrap()];
        assert!(card.y > 0.);
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents["placed"].position, (card.x.into(), card.y.into()));
    });
}

#[gpui::test]
fn a_card_keeps_the_size_that_was_dragged_while_it_is_changed(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let (answer, id) = answered(&canvas_view, "Why?", &"They dig.\n\n".repeat(80), cx);
    let note = canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("placed").unwrap());
    canvas_view.update(cx, |canvas_view, cx| canvas_view.write_note(note, &"Look here.\n\n".repeat(80), cx));
    for (card, id, h) in [(answer, id.as_str(), 200.), (answer, id.as_str(), 700.), (note, "placed", 200.), (note, "placed", 700.)] {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.resize(card, (300., h), window);
            canvas_view.canvas.as_mut().unwrap().resize(id, (300., h.into()));
            if card == note { canvas_view.write_on_card(card, window, cx) } else { assert!(canvas_view.edit_answer(card, window, cx)) }
        });
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, cx| {
            let field = canvas_view.writing_in().unwrap();
            let field = f32::from(field.read(cx).height) / field.read(cx).scale;
            assert!((card::HEAD + field - h).abs() < 2., "{id}: the field ends at {} on a card of {h}", card::HEAD + field);
        });
        cx.simulate_input("More. ");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(sizes(&canvas_view, id, cx), [(300, h as i32); 2]);
    }
}

#[gpui::test]
fn minimap_shortcut_and_palette_share_the_saved_setting(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let check = |shown: bool, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("minimap").is_some(), shown);
        canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.store.preferences().get("minimap").is_some_and(|value| value == "on"), shown));
    };
    check(false, cx);
    cx.simulate_keystrokes("cmd-shift-m");
    check(true, cx);
    let map = cx.debug_bounds("minimap").unwrap();
    assert!(map.size.width <= px(160.) && map.size.height <= px(106.), "{map:?}");
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("toggle minimap");
    cx.simulate_keystrokes("enter");
    check(false, cx);
}

#[gpui::test]
fn minimap_centers_a_click_and_drags_the_view_without_changing_zoom(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, _, cx| {
        canvas_view.camera = Camera { x: 0., y: 0., scale: 2. };
        cx.notify();
    });
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    let center = cx.debug_bounds("minimap").unwrap().center();
    let (x, y) = canvas_view.read_with(cx, |canvas_view, _| canvas_view.card_bounds().unwrap().union(&canvas_view.visible()).center());
    cx.simulate_click(center, Modifiers::none());
    let before = canvas_view.read_with(cx, |canvas_view, _| {
        let (cx, cy) = canvas_view.visible().center();
        assert!((cx - x).hypot(cy - y) < 0.001);
        canvas_view.camera
    });
    let grab = center + point(px(4.), px(2.));
    cx.simulate_mouse_down(grab, gpui::MouseButton::Left, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.camera, before));
    let end = grab + point(px(20.), px(-10.));
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.camera.x < before.x && canvas_view.camera.y > before.y);
        assert_eq!(canvas_view.camera.scale, 2.);
        assert!(matches!(canvas_view.drag, Drag::None));
    });
}
