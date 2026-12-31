//! Pinned windows, the keyboard and the search.

use super::*;

fn show_all_cards(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.update_in(cx, |canvas, _, cx| canvas.show_all(true, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn reduced_motion_opens_the_reader_without_a_flight(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_keystrokes("enter");
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.reader.is_shown);
        assert!(canvas.reader.flight.is_none());
    });
}

#[gpui::test]
fn a_pinned_card_keeps_its_window_and_returns_to_its_place(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let pin = |canvas: &Canvas| canvas.book.as_ref().unwrap().node("answer").unwrap().extension("canvas")["pin"].clone();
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
        let node = canvas.book.as_ref().unwrap().node("answer").unwrap();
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
        let book = canvas.book.clone().unwrap();
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
        assert_eq!((canvas.pins.len(), canvas.camera_of(card)), (1, moved));
    });
    let badge = moved.place(20., 17.);
    cx.run_until_parked();
    cx.simulate_click(badge, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert!(canvas.pins.is_empty() && pin(canvas).is_null()));
}

#[gpui::test]
fn control_tab_goes_from_card_to_card_and_enter_presses_what_it_reached(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let keyed = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| (0..canvas.cards.len()).find(|card| canvas.is_keyed(*card)).map(|card| canvas.cards[card].id.clone()));
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-tab");
    assert_eq!(keyed(cx).as_deref(), Some("answer"), "it starts where the person was last");
    cx.simulate_keystrokes("ctrl-tab enter");
    // A button is pressed when the key comes up.
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas.read_with(cx, |canvas, _| assert!(canvas.book.as_ref().unwrap().nodes["answer"].collapsed, "the first button folds the card"));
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
    canvas.read_with(cx, |canvas, _| assert!(canvas.reader.is_shown && canvas.keyed.is_none()));
}

#[gpui::test]
fn the_keys_work_after_a_click_on_a_button_at_the_top(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    cx.run_until_parked();
    let click = |button: &'static str, cx: &mut VisualTestContext| {
        let place = cx.debug_bounds(button).expect("the button is there").center();
        cx.simulate_click(place, Modifiers::none());
        cx.run_until_parked();
    };
    click("zoom-in", cx);
    cx.simulate_keystrokes("cmd-/");
    canvas.read_with(cx, |canvas, _| assert!(canvas.shortcuts.is_some(), "Command-Slash opens the shortcuts"));
    cx.simulate_keystrokes("cmd-/");
    for button in ["larger", "smaller", "theme"] {
        canvas.update_in(cx, |canvas, window, cx| {
            let first = canvas.book.as_ref().unwrap().root_id.clone();
            canvas.open_in_reader(&first, window, cx);
        });
        cx.run_until_parked();
        click(button, cx);
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, _| assert!(!canvas.reader.is_shown, "Escape closes the reader after {button}"));
    }
}

#[gpui::test]
fn the_search_unfolds_a_card_and_starts_a_note(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, _, cx| canvas.fold(canvas.index_of("answer").unwrap(), fold::Scope::Card, cx));
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("words of ans");
    cx.simulate_keystrokes("down up enter");
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.palette.is_none() && !canvas.book.as_ref().unwrap().nodes["answer"].collapsed);
        assert!(canvas.glide.is_none(), "the keyboard is there at once");
        assert_eq!(canvas.flash.unwrap().0, canvas.index_of("answer").unwrap());
    });
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("new no");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("Hello");
    cx.simulate_keystrokes("enter");
    assert_eq!(ids(&canvas, cx).len(), 4);
}

#[gpui::test]
fn a_card_at_the_edge_of_the_window_carries_the_canvas_along(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of("placed").unwrap());
    let (head, right, before) = canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[card];
        (canvas.camera.place(card.x + 60., card.y + 15.), canvas.area.right(), canvas.camera)
    });
    let edge = point(right - px(1.), head.y);
    cx.simulate_click(head, Modifiers::none());
    cx.simulate_mouse_down(head, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(edge, gpui::MouseButton::Left, Modifiers::none());
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(10));
        canvas.update_in(cx, |canvas, window, cx| assert!(canvas.step(window, cx)));
    }
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.camera.x < before.x - 3., "the canvas moves to the left");
        let grabbed = canvas.camera.place(canvas.cards[card].x + 60., canvas.cards[card].y + 15.);
        assert!((grabbed.x - edge.x).abs() < px(0.1), "the card stays under the pointer");
    });
    cx.simulate_mouse_up(edge, gpui::MouseButton::Left, Modifiers::none());
    canvas.update_in(cx, |canvas, window, cx| assert!(!canvas.step_edge_scroll(window, cx)));
}

#[gpui::test]
fn a_branch_that_was_read_and_left_folds_and_opens_again(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let is_folded = |id: &'static str, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[id].collapsed);
    let wait = |cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, _, _| canvas.auto_tidy.age(Duration::from_secs(200)));
        cx.executor().advance_clock(Duration::from_secs(6));
        cx.run_until_parked();
    };
    canvas.update_in(cx, |canvas, _, cx| {
        canvas.store.set_preference("auto-tidy", Some("on")).unwrap();
        canvas.read_auto_tidy(cx);
        canvas.engage(canvas.index_of("placed").unwrap(), cx);
    });
    wait(cx);
    assert!(!is_folded("answer", cx), "nobody has read it");
    canvas.update_in(cx, |canvas, _, cx| {
        canvas.engage(canvas.index_of("answer").unwrap(), cx);
        canvas.engage(canvas.index_of("placed").unwrap(), cx);
    });
    canvas.update_in(cx, |canvas, _, _| canvas.hovered = canvas.index_of("answer"));
    wait(cx);
    assert!(!is_folded("answer", cx), "the pointer is over it");
    canvas.update_in(cx, |canvas, _, _| canvas.hovered = None);
    wait(cx);
    assert!(is_folded("answer", cx));
    canvas.update_in(cx, |canvas, _, cx| canvas.fold(canvas.index_of("answer").unwrap(), fold::Scope::Card, cx));
    assert!(!is_folded("answer", cx) && !is_folded("placed", cx));
}

#[gpui::test]
fn the_reader_gives_back_the_card_and_a_pinned_card_shows_its_place(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let (answer, root) = (canvas.index_of("answer").unwrap(), canvas.cards.iter().position(|card| card.is_root).unwrap());
        canvas.open_in_reader("answer", window, cx);
        // Somebody moved the canvas far away. The card must be there when the reader goes.
        canvas.camera.x = -90_000.;
        canvas.close_reader(window, cx);
        assert_eq!(canvas.camera, canvas.camera_for(answer));
        assert!(canvas.flash.is_some_and(|(card, at)| card == answer && at > Instant::now()), "the card stands out when the reader is gone");

        canvas.set_pinned(answer, true, window, cx);
        canvas.fold(root, fold::Scope::Card, cx);
        canvas.camera.x = -90_000.;
        canvas.show_origin(answer, true, cx);
        assert!(!canvas.cards[root].is_collapsed, "what is above the card opens");
        assert_eq!(canvas.camera, canvas.camera_for(answer));

        canvas.set_text_size(answer, 1.4, cx);
        let node = canvas.book.as_ref().unwrap().node("answer").unwrap();
        assert_eq!((node.font_scale, node.extension("canvas")["pin"]["fontScale"].as_f64()), (1., Some(1.4)), "the size belongs to the window");
    });
}

#[gpui::test]
fn a_sideways_swipe_over_the_field_moves_the_trail(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("answer", window, cx));
    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(210));
    canvas.update_in(cx, |canvas, window, cx| canvas.step(window, cx));
    cx.run_until_parked();
    let field = canvas.read_with(cx, |canvas, _| {
        let index = canvas.reader.index_of("answer").unwrap();
        let area = canvas.pane_area(&canvas.reader.stage.frames()[index]);
        point(area.center().x, area.top() + px(canvas.foot_top(index) + 20.))
    });
    for _ in 0..3 {
        cx.simulate_event(ScrollEvent { position: field, delta: ScrollDelta::Pixels(point(px(40.), px(0.))), ..Default::default() });
    }
    canvas.read_with(cx, |canvas, _| assert!(canvas.reader.stage.is_moving()));
}

#[gpui::test]
fn the_other_button_folds_the_branch_and_the_search_opens_a_docked_note(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let button = canvas.read_with(cx, |canvas, _| {
        let card = canvas.cards.iter().find(|card| card.is_root).unwrap();
        let (.., from_right) = card.buttons().find(|(part, ..)| *part == Part::Fold).unwrap();
        canvas.camera.place(card.x + card.w - from_right + 12., card.y + 17.)
    });
    let folded = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.values().filter(|node| node.collapsed).count());
    cx.simulate_mouse_down(button, gpui::MouseButton::Right, Modifiers::none());
    assert_eq!(folded(cx), 3, "the first document, its answer and the placed note");
    cx.simulate_mouse_down(button, gpui::MouseButton::Right, Modifiers::none());
    assert_eq!(folded(cx), 0);

    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("docked");
    let row = canvas.read_with(cx, |canvas, _| point(canvas.area.center().x, canvas.area.size.height * 0.13 + px(75.)));
    cx.simulate_mouse_move(row, None, Modifiers::none());
    cx.simulate_click(row, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert!(canvas.palette.is_none() && canvas.note.is_some(), "the note is open on its card"));
}

#[gpui::test]
fn the_question_lights_up_and_leads_to_its_source(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let answer = canvas.index_of("answer").unwrap();
        canvas.ask(answer, Some(asking::Passage::Text(0..5)), "Which words?", None, window, cx);
        let id = canvas.cards.last().unwrap().id.clone();
        canvas.stop_all_answers();
        canvas.open_in_reader(&id, window, cx);
        canvas.reader.flight = None;
    });
    cx.run_until_parked();
    let (last, strip) = canvas.read_with(cx, |canvas, _| {
        let last = canvas.reader.panes.len() - 1;
        (last, reader::strip_place(&canvas.reader.panes[last], &canvas.pane_view(last)).unwrap().0.center())
    });
    cx.simulate_mouse_move(strip, None, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.reader.hovered_strip, Some(last)));
    cx.simulate_click(strip, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.current, "answer"));
}

#[gpui::test]
fn the_question_above_an_answer_names_its_quick_question(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let root = canvas.index_of(&canvas.current).map(|card| canvas.parents[card].unwrap()).unwrap();
        canvas.ask(root, Some(crate::canvas::asking::Passage::Text(0..7)), "Really?", Some("eli5"), window, cx);
        canvas.ask(root, None, "Really?", Some("eli5"), window, cx);
        let strips: Vec<String> = canvas.cards[canvas.cards.len() - 2..].iter().map(|card| card.id.clone()).collect::<Vec<_>>().iter().map(|id| {
            canvas.open_in_reader(id, window, cx);
            canvas.reader.panes.last().unwrap().strip.as_ref().unwrap().document.text.split_whitespace().collect::<Vec<_>>().join(" ")
        }).collect();
        let name = cx.global::<Questions>().find(true, "eli5").unwrap().label.to_uppercase();
        assert_eq!(strips, [format!("FROM “Rabbits” — {name} →"), format!("FOLLOW-UP {name} Really?")]);
    });
}

#[gpui::test]
fn the_keyboard_opens_a_note_from_its_dot(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    // The card, its three buttons, and then the dot.
    cx.simulate_keystrokes("ctrl-tab ctrl-tab ctrl-tab ctrl-tab ctrl-tab enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas.read_with(cx, |canvas, _| assert!(canvas.note.is_some(), "the note is open"));
}

#[gpui::test]
fn passages_inside_each_other_light_up_together(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let place = canvas.update_in(cx, |canvas, window, cx| {
        for range in [0..12, 8..12] {
            canvas.ask(0, Some(crate::canvas::asking::Passage::Text(range)), "?", None, window, cx);
        }
        canvas.text_view(0).passage(&(9..11)).unwrap().center()
    });
    cx.run_until_parked();
    cx.simulate_mouse_move(place, None, gpui::Modifiers::default());
    canvas.read_with(cx, |canvas, _| {
        let (outer, inner) = (canvas.cards.len() - 2, canvas.cards.len() - 1);
        assert_eq!((canvas.pointed.unwrap().child, &canvas.around), (inner, &vec![outer]));
        assert!(canvas.glows.contains_key(&outer) && canvas.glows.contains_key(&inner));
    });
}

#[gpui::test]
fn home_and_end_reach_the_ends_of_a_menu(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_card_menu(1, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("end enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    canvas.read_with(cx, |canvas, _| assert!(canvas.index_of("answer").is_none(), "the last line deletes the branch"));
}

#[gpui::test]
fn two_fingers_move_the_canvas_twice_as_far(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let before = canvas.read_with(cx, |canvas, _| canvas.camera);
    cx.simulate_event(ScrollEvent { position: point(px(20.), px(720.)), delta: ScrollDelta::Pixels(point(px(10.), px(-30.))), ..Default::default() });
    canvas.read_with(cx, |canvas, _| assert_eq!((canvas.camera.x - before.x, canvas.camera.y - before.y), (20., -60.)));
}

/// The first document with two answers beside it that stand below each other, and a follow-up below the second one.
fn column(cx: &mut TestAppContext) -> (Entity<Canvas>, &mut VisualTestContext) {
    let mut book = Book::new("Root", "Imported words.", None);
    let root = book.root_id.clone();
    for (id, parent, position) in [("upper", &*root, (550., 0.)), ("lower", &*root, (550., 200.)), ("below", "lower", (550., 420.))] {
        let ask = crate::book::Ask { node_id: id.into(), parent_id: Some(parent.into()), question: "Why?".into(), is_followup: id == "below", position, ..Default::default() };
        book.ask(ask, "1").unwrap();
        book.answer(id, Some(id), Some("Short."), None);
    }
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    (canvas, cx)
}

fn write(canvas: &Entity<Canvas>, id: &str, text: &str, cx: &mut VisualTestContext) {
    canvas.update(cx, |canvas, cx| canvas.keep_answer(id, text, cx));
    cx.run_until_parked();
    canvas.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

/// The space between the lower edge of one card and the upper edge of another.
fn gap(canvas: &Entity<Canvas>, above: &str, below: &str, cx: &VisualTestContext) -> f32 {
    canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of(below).unwrap()].y - canvas.cards[canvas.index_of(above).unwrap()].frame().bottom())
}

fn long() -> String {
    "One paragraph.\n\n".repeat(8)
}

#[gpui::test]
fn a_card_that_grows_moves_the_cards_below_it_and_their_branches(cx: &mut TestAppContext) {
    let (canvas, cx) = column(cx);
    let before = gap(&canvas, "lower", "below", cx);
    write(&canvas, "upper", &long(), cx);
    assert!((gap(&canvas, "upper", "lower", cx) - place::BETWEEN).abs() < 0.1);
    assert!((gap(&canvas, "lower", "below", cx) - before).abs() < 0.1, "the branch comes along");
    // The document has the new places.
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        canvas.cards.iter().for_each(|card| assert_eq!(book.node(&card.id).unwrap().position, (card.x.into(), card.y.into())));
    });
}

#[gpui::test]
fn cards_that_the_person_put_on_top_of_each_other_stay_there(cx: &mut TestAppContext) {
    let (canvas, cx) = column(cx);
    canvas.update(cx, |canvas, cx| {
        let lower = canvas.index_of("lower").unwrap();
        let from = (lower, canvas.cards[lower].x, canvas.cards[lower].y);
        canvas.cards[lower].y = 40.;
        canvas.keep_positions(&[from], cx);
    });
    write(&canvas, "upper", &long(), cx);
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.cards[canvas.index_of("lower").unwrap()].y, 40.));
}

#[gpui::test]
fn a_question_that_is_changed_and_a_message_below_an_answer_get_room(cx: &mut TestAppContext) {
    let (canvas, cx) = column(cx);
    canvas.update(cx, |canvas, cx| {
        let (upper, lower) = (canvas.index_of("upper").unwrap(), canvas.index_of("lower").unwrap());
        let from = (lower, canvas.cards[lower].x, canvas.cards[lower].y);
        canvas.cards[lower].y = canvas.cards[upper].frame().bottom() + place::BETWEEN;
        canvas.keep_positions(&[from], cx);
    });
    canvas.update_in(cx, |canvas, window, cx| assert!(canvas.edit_question(canvas.index_of("upper").unwrap(), window, cx)));
    cx.run_until_parked();
    assert!((gap(&canvas, "upper", "lower", cx) - place::BETWEEN).abs() < 0.6, "{}", gap(&canvas, "upper", "lower", cx));
}

#[gpui::test]
fn a_new_card_does_not_touch_the_cards_of_another_branch(cx: &mut TestAppContext) {
    let (canvas, cx) = column(cx);
    canvas.update_in(cx, |canvas, window, cx| {
        // The place below this card belongs to a card of another branch.
        canvas.ask(canvas.index_of("upper").unwrap(), None, "And?", None, window, cx);
        let new = canvas.cards.last().unwrap().frame().grown(place::BETWEEN - 1.);
        assert!(canvas.cards[..canvas.cards.len() - 1].iter().all(|card| !card.frame().intersects(&new)));
    });
}

/// Presses the lower right corner of a card, moves the pointer and lets go.
fn drag_corner(canvas: &Entity<Canvas>, id: &str, (dx, dy): (f32, f32), cx: &mut VisualTestContext) {
    let corner = canvas.read_with(cx, |canvas, _| {
        let card = canvas.index_of(id).unwrap();
        let frame = canvas.cards[card].live().frame();
        canvas.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
    });
    // The first click makes the card the active one.
    cx.simulate_click(corner, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(corner + point(px(dx), px(dy)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner + point(px(dx), px(dy)), gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

/// Asks a question, answers it and shows all cards. Returns the new card and its id.
fn answered(canvas: &Entity<Canvas>, question: &str, answer: &str, cx: &mut VisualTestContext) -> (usize, String) {
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(0, None, question, None, window, cx));
    let (card, id) = canvas.read_with(cx, |canvas, _| (canvas.cards.len() - 1, canvas.cards.last().unwrap().id.clone()));
    canvas.update(cx, |canvas, cx| {
        canvas.receive(&id, crate::ai::Part::Text(answer.into()), cx);
        canvas.receive(&id, crate::ai::Part::End(Ok("model".into())), cx);
    });
    cx.run_until_parked();
    show_all_cards(canvas, cx);
    (card, id)
}

#[gpui::test]
fn a_card_has_the_size_that_was_dragged_whatever_is_in_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (card, id) = answered(&canvas, "Why?", "They dig.", cx);
    let size = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| (canvas.cards[card].w, canvas.cards[card].height()));
    let (scale, before) = (canvas.read_with(cx, |canvas, _| canvas.camera.scale), size(cx));
    let is_about = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5;

    drag_corner(&canvas, &id, (0., 200. * scale), cx);
    let tall = size(cx);
    assert!(is_about(tall, (before.0, before.1 + 200.)), "a few words do not hold it back: {before:?} {tall:?}");

    canvas.update_in(cx, |canvas, window, cx| {
        let book = canvas.book.clone().unwrap();
        let cards = card::read_cards(&book, cx.text_system());
        canvas.show(book, cards, window, cx);
    });
    cx.run_until_parked();
    assert!(is_about(size(cx), tall), "it is the same after opening the book again");

    let long = "Rabbits dig.\n\n".repeat(80);
    canvas.update(cx, |canvas, cx| canvas.keep_answer(&id, &long, cx));
    cx.run_until_parked();
    assert!(is_about(size(cx), tall), "nor does a long text make it grow: {:?}", size(cx));
    canvas.read_with(cx, |canvas, _| assert!(canvas.cards[card].overflow() > 500., "the rest of it scrolls"));
}

#[gpui::test]
fn a_click_on_the_corner_leaves_the_size_to_the_text(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    drag_corner(&canvas, "answer", (1., 1.), cx);
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of("answer").unwrap()];
        assert!(!canvas.book.as_ref().unwrap().nodes["answer"].has_fixed_height());
        assert_eq!(card.height(), card.full_height());
    });
}

#[gpui::test]
fn a_card_can_be_smaller_than_its_text_and_still_shows_a_question_that_is_changed(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (card, id) = answered(&canvas, &"Why do rabbits dig? ".repeat(12), &"They dig.\n\n".repeat(80), cx);
    drag_corner(&canvas, &id, (-2000., -2000.), cx);
    canvas.read_with(cx, |canvas, _| assert_eq!((canvas.cards[card].w, canvas.cards[card].height()), SMALLEST));
    canvas.update_in(cx, |canvas, window, cx| canvas.edit_question(card, window, cx));
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[card];
        assert!(card.body().h >= card.question_height().unwrap() + 2. * card::INSET.2, "{:?}", card.body());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.cards[card].height(), SMALLEST.1));
}

#[gpui::test]
fn the_reason_of_a_failure_fits_into_a_card_that_gets_narrower(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let reason = "The provider did not answer in time, so there is nothing to show here yet.";
    for tail in [|system: &_, reason: &str| card::unanswered(reason, 420., system), |system: &_, reason: &str| card::failed(reason, true, 420., system)] {
        canvas.update_in(cx, |canvas, window, cx| {
            let card = canvas.index_of("answer").unwrap();
            let system = canvas.system(cx);
            canvas.cards[card].change(|card| card.tail = tail(&system, reason));
            for width in [420., 200.] {
                canvas.resize(card, (width, 300.), window);
                let (card::Tail::Unanswered(shown) | card::Tail::Failed { reason: shown, .. }) = &canvas.cards[card].tail else { panic!("it still says why") };
                assert_eq!(shown.document.text, reason);
                assert!(shown.lines.iter().all(|line| line.width <= card::text_width(width)), "{width}: {:?}", shown.lines);
            }
            // A pinned window has a width of its own.
            canvas.resize(card, (420., 300.), window);
            canvas.book.as_mut().unwrap().set_extension("answer", "canvas", json!({ "pin": { "x": 0, "y": 0, "scale": 1, "w": 200, "h": 300 } }));
            let pin = pins::Pin::read(canvas.book.as_ref().unwrap().node("answer").unwrap(), &canvas.cards[card], &system).unwrap();
            let (card::Tail::Unanswered(shown) | card::Tail::Failed { reason: shown, .. }) = &pin.card.tail else { panic!("it says why too") };
            assert!(shown.lines.iter().all(|line| line.width <= card::text_width(200.)), "in the window: {:?}", shown.lines);
        });
    }
}

#[gpui::test]
fn a_double_click_on_the_corner_leaves_the_size_to_the_text_again(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (_, answer) = answered(&canvas, "Why?", "They dig.", cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.start_note(point(px(900.), px(900.)), window, cx));
    cx.simulate_input("A note of my own");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    show_all_cards(&canvas, cx);
    let (root, note) = canvas.read_with(cx, |canvas, _| (canvas.cards[0].id.clone(), canvas.cards.last().unwrap().id.clone()));
    let frame = |id: &str, cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of(id).unwrap()].live().frame());
    let double_click = |id: &str, cx: &mut VisualTestContext| {
        show_all_cards(&canvas, cx);
        let corner = canvas.read_with(cx, |canvas, _| {
            let card = canvas.index_of(id).unwrap();
            let frame = canvas.cards[card].live().frame();
            canvas.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
        });
        for click_count in [1, 2] {
            cx.simulate_event(MouseDownEvent { position: corner, click_count, button: gpui::MouseButton::Left, ..Default::default() });
            cx.simulate_event(MouseUpEvent { position: corner, click_count, button: gpui::MouseButton::Left, ..Default::default() });
        }
        cx.run_until_parked();
    };
    for id in [&root, &answer, &note] {
        let before = frame(id, cx);
        drag_corner(&canvas, id, (60., 90.), cx);
        assert!(frame(id, cx).w > before.w && frame(id, cx).h > before.h);
        double_click(id, cx);
        assert_eq!((frame(id, cx).w, frame(id, cx).h), (before.w, before.h));
        canvas.read_with(cx, |canvas, _| {
            let node = &canvas.book.as_ref().unwrap().nodes[id.as_str()];
            assert!(!node.has_fixed_height() && node.extension("canvas").is_null());
            assert_eq!(node.size.unwrap().0 as f32, before.w, "it is in the file too");
        });
    }
    // A window goes back to the size of its card, and the card keeps its own.
    let card = canvas.read_with(cx, |canvas, _| canvas.index_of(&answer).unwrap());
    let before = canvas.update_in(cx, |canvas, window, cx| {
        canvas.set_pinned(card, true, window, cx);
        canvas.cards[card].frame()
    });
    cx.run_until_parked();
    drag_corner(&canvas, &answer, (60., 90.), cx);
    double_click(&answer, cx);
    assert_eq!((frame(&answer, cx).w, frame(&answer, cx).h), (before.w, before.h));
    canvas.read_with(cx, |canvas, _| {
        let node = &canvas.book.as_ref().unwrap().nodes[&answer];
        assert_eq!((node.extension("canvas")["pin"]["w"].as_f64(), node.has_fixed_height()), (Some(before.w.into()), false));
    });
}

/// A place on the lower right corner of a card.
fn corner_of(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Point<Pixels> {
    canvas.read_with(cx, |canvas, _| {
        let card = canvas.index_of(id).unwrap();
        let frame = canvas.cards[card].live().frame();
        canvas.camera_of(card).place(frame.right() - 5., frame.bottom() - 5.)
    })
}

fn press(at: Point<Pixels>, click_count: usize, cx: &mut VisualTestContext) {
    cx.simulate_event(MouseDownEvent { position: at, click_count, button: gpui::MouseButton::Left, ..Default::default() });
}

fn release(at: Point<Pixels>, click_count: usize, cx: &mut VisualTestContext) {
    cx.simulate_event(MouseUpEvent { position: at, click_count, button: gpui::MouseButton::Left, ..Default::default() });
    cx.run_until_parked();
}

/// How large a card is on the canvas and in the file.
fn sizes(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> [(i32, i32); 2] {
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of(id).unwrap()];
        let (w, h) = canvas.book.as_ref().unwrap().nodes[id].size.unwrap_or_default();
        [(card.w.round() as i32, card.height().round() as i32), (w.round() as i32, h.round() as i32)]
    })
}

#[gpui::test]
fn a_card_that_is_not_selected_is_resized_by_its_corner(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    canvas.update(cx, |canvas, _| canvas.active = None);
    let (corner, camera, [before, _]) = (corner_of(&canvas, "answer", cx), canvas.read_with(cx, |canvas, _| canvas.camera), sizes(&canvas, "answer", cx));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.cursor(corner), CursorStyle::ResizeUpLeftDownRight);
        assert_eq!(canvas.hovered_corner, canvas.index_of("answer"), "it lights up");
    });
    press(corner, 1, cx);
    cx.simulate_mouse_move(corner + point(px(80.), px(120.)), gpui::MouseButton::Left, Modifiers::none());
    release(corner + point(px(80.), px(120.)), 1, cx);
    let [shown, saved] = sizes(&canvas, "answer", cx);
    assert!(shown.0 > before.0 && shown.1 > before.1 && saved == shown, "{before:?} {shown:?} {saved:?}");
    canvas.read_with(cx, |canvas, _| {
        assert_eq!(canvas.camera, camera, "the canvas stays");
        assert!(canvas.is_active(canvas.index_of("answer").unwrap()));
    });
}

#[gpui::test]
fn a_second_quick_press_on_the_corner_resizes_when_the_pointer_moves(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    drag_corner(&canvas, "answer", (60., 90.), cx);
    let [before, _] = sizes(&canvas, "answer", cx);
    let corner = corner_of(&canvas, "answer", cx);
    press(corner, 1, cx);
    release(corner, 1, cx);
    press(corner, 2, cx);
    assert_eq!(sizes(&canvas, "answer", cx)[0], before, "it waits for what the pointer does");
    cx.simulate_mouse_move(corner + point(px(40.), px(30.)), gpui::MouseButton::Left, Modifiers::none());
    release(corner + point(px(40.), px(30.)), 2, cx);
    let [shown, saved] = sizes(&canvas, "answer", cx);
    assert!(shown.0 > before.0 && shown.1 > before.1 && saved == shown, "{before:?} {shown:?} {saved:?}");
}

#[gpui::test]
fn what_was_dragged_is_saved_when_nobody_tells_of_the_release(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    show_all_cards(&canvas, cx);
    let corner = corner_of(&canvas, "answer", cx);
    press(corner, 1, cx);
    release(corner, 1, cx);
    press(corner, 1, cx);
    cx.simulate_mouse_move(corner + point(px(60.), px(90.)), gpui::MouseButton::Left, Modifiers::none());
    // The next thing the canvas hears is a pointer without a button.
    cx.simulate_mouse_move(corner + point(px(200.), px(200.)), None, Modifiers::none());
    let [shown, saved] = sizes(&canvas, "answer", cx);
    assert_eq!(saved, shown);
    let head = canvas.read_with(cx, |canvas, _| canvas.place(canvas.cards[canvas.index_of("placed").unwrap()].x + 60., 15.));
    press(head, 1, cx);
    cx.simulate_mouse_move(head + point(px(-40.), px(70.)), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(head + point(px(-90.), px(200.)), None, Modifiers::none());
    canvas.read_with(cx, |canvas, _| {
        let card = &canvas.cards[canvas.index_of("placed").unwrap()];
        assert!(card.y > 0.);
        assert_eq!(canvas.book.as_ref().unwrap().nodes["placed"].position, (card.x.into(), card.y.into()));
    });
}

#[gpui::test]
fn a_card_keeps_the_size_that_was_dragged_while_it_is_changed(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let (answer, id) = answered(&canvas, "Why?", &"They dig.\n\n".repeat(80), cx);
    let note = canvas.read_with(cx, |canvas, _| canvas.index_of("placed").unwrap());
    canvas.update(cx, |canvas, cx| canvas.write_note(note, &"Look here.\n\n".repeat(80), cx));
    for (card, id, h) in [(answer, id.as_str(), 200.), (answer, id.as_str(), 700.), (note, "placed", 200.), (note, "placed", 700.)] {
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.resize(card, (300., h), window);
            canvas.book.as_mut().unwrap().resize(id, (300., h.into()));
            if card == note { canvas.write_on_card(card, window, cx) } else { assert!(canvas.edit_answer(card, window, cx)) }
        });
        cx.run_until_parked();
        canvas.read_with(cx, |canvas, cx| {
            let field = canvas.writing_in().unwrap();
            let field = f32::from(field.read(cx).height) / field.read(cx).scale;
            assert!((card::HEAD + field - h).abs() < 2., "{id}: the field ends at {} on a card of {h}", card::HEAD + field);
        });
        cx.simulate_input("More. ");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(sizes(&canvas, id, cx), [(300, h as i32); 2]);
    }
}

#[gpui::test]
fn minimap_shortcut_and_palette_share_the_saved_setting(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let check = |shown: bool, cx: &mut VisualTestContext| {
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("minimap").is_some(), shown);
        canvas.read_with(cx, |canvas, _| assert_eq!(canvas.store.preferences().get("minimap").is_some_and(|value| value == "on"), shown));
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
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, _, cx| {
        canvas.camera = Camera { x: 0., y: 0., scale: 2. };
        cx.notify();
    });
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    let center = cx.debug_bounds("minimap").unwrap().center();
    let (x, y) = canvas.read_with(cx, |canvas, _| canvas.card_bounds().unwrap().union(&canvas.visible()).center());
    cx.simulate_click(center, Modifiers::none());
    let before = canvas.read_with(cx, |canvas, _| {
        let (cx, cy) = canvas.visible().center();
        assert!((cx - x).hypot(cy - y) < 0.001);
        canvas.camera
    });
    let grab = center + point(px(4.), px(2.));
    cx.simulate_mouse_down(grab, gpui::MouseButton::Left, Modifiers::none());
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.camera, before));
    let end = grab + point(px(20.), px(-10.));
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, Modifiers::none());
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.camera.x < before.x && canvas.camera.y > before.y);
        assert_eq!(canvas.camera.scale, 2.);
        assert!(matches!(canvas.drag, Drag::None));
    });
}
