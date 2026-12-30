//! The canvas without a pointer: selecting, opening, writing, deleting and searching.

use super::*;

pub(super) fn node(id: &str, canvas: &Entity<Canvas>, cx: &VisualTestContext) -> crate::book::Node {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node(id).unwrap().clone())
}

fn last(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> crate::book::Node {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.last().unwrap().1.as_ref().clone())
}

fn selected(canvas: &Entity<Canvas>, cx: &VisualTestContext) -> Option<String> {
    canvas.read_with(cx, |canvas, _| canvas.active.clone())
}

fn select(id: &str, canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.update_in(cx, |canvas, window, cx| canvas.reach(canvas.index_of(id).unwrap(), window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn tab_writes_a_branch_and_goes_on_from_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    // Nothing is selected yet, so the first Tab only selects the card where the person was last.
    cx.simulate_keystrokes("tab");
    assert_eq!((selected(&canvas, cx).as_deref(), ids(&canvas, cx).len()), (Some("answer"), 3));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("First");
    cx.simulate_keystrokes("enter");
    let first = last(&canvas, cx);
    assert_eq!((first.markdown.as_str(), first.parent_id.as_deref(), first.is_note(), first.is_docked()), ("First", Some("answer"), true, false));
    assert_eq!(selected(&canvas, cx), Some(first.id.clone()));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("cmd-enter");
    let second = last(&canvas, cx);
    assert_eq!((&second.origin["question"], second.parent_id.as_deref(), second.is_pending), (&json!("Why?"), Some(first.id.as_str()), true));
    assert_eq!(selected(&canvas, cx), Some(second.id));
    // Escape leaves nothing behind, and neither does a branch without words.
    let count = ids(&canvas, cx).len();
    select("answer", &canvas, cx);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Never mind");
    cx.simulate_keystrokes("escape");
    assert_eq!((ids(&canvas, cx).len(), selected(&canvas, cx).as_deref()), (count, Some("answer")));
}

#[gpui::test]
fn a_quick_question_starts_a_branch(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    select("answer", &canvas, cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("2");
    let asked = last(&canvas, cx);
    assert_eq!((&asked.origin["lens"], asked.parent_id.as_deref(), asked.is_pending), (&json!("eli5"), Some("answer"), true));
    assert_eq!(selected(&canvas, cx), Some(asked.id));
    assert!(canvas.read_with(cx, |canvas, _| canvas.writing.is_none()));
}

#[gpui::test]
fn a_branch_can_be_read_while_it_is_written(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update(cx, |canvas, _| canvas.camera.scale = 0.1);
    select("answer", &canvas, cx);
    cx.simulate_keystrokes("tab");
    canvas.read_with(cx, |canvas, _| {
        let (_, place) = canvas.branch_in_writing().unwrap();
        let area = canvas.place_rect(place);
        assert!(canvas.camera.scale > 0.9 && canvas.area.contains(&area.origin) && area.bottom() <= canvas.area.bottom(), "{area:?}");
    });
}

#[gpui::test]
fn arrows_select_tab_writes_and_delete_deletes(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let root = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().root_id.clone());
    select(&root, &canvas, cx);
    cx.simulate_keystrokes("right");
    assert_eq!(selected(&canvas, cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("right");
    assert_eq!(selected(&canvas, cx).as_deref(), Some("placed"));
    cx.simulate_keystrokes("right left");
    assert_eq!(selected(&canvas, cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Below");
    cx.simulate_keystrokes("enter");
    assert_eq!((last(&canvas, cx).markdown.as_str(), last(&canvas, cx).parent_id.as_deref()), ("Below", Some("answer")));
    select("answer", &canvas, cx);
    cx.simulate_keystrokes("alt-.");
    assert!(node("answer", &canvas, cx).collapsed);
    let before = ids(&canvas, cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!((ids(&canvas, cx), selected(&canvas, cx)), (vec!["placed".to_string()], Some(root.clone())));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(ids(&canvas, cx).len(), before.len());
    // The first document stays, and in the reader the key deletes nothing.
    select(&root, &canvas, cx);
    cx.simulate_keystrokes("backspace");
    canvas.update_in(cx, |canvas, window, cx| canvas.open_in_reader("answer", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace");
    assert_eq!(ids(&canvas, cx).len(), before.len());
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.current.clone()), "answer");
    cx.simulate_keystrokes("cmd-l");
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.current.clone()), root);
}

#[gpui::test]
fn space_does_nothing_on_a_selected_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    select("answer", &canvas, cx);
    cx.simulate_keystrokes("space");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("space").unwrap() });
    canvas.read_with(cx, |canvas, _| assert!(canvas.drawers.is_empty() && canvas.writing.is_none() && canvas.palette.is_none() && !canvas.reader.is_shown));
    assert_eq!(selected(&canvas, cx).as_deref(), Some("answer"));
}

#[gpui::test]
fn escape_in_the_reader_always_returns_to_the_canvas(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let root = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().root_id.clone());
    for is_alone in [false, true] {
        canvas.update_in(cx, |canvas, window, cx| {
            canvas.open_in_reader(&root, window, cx);
            canvas.open_in_reader("answer", window, cx);
            if is_alone {
                canvas.toggle_alone(1, window, cx);
            }
            assert_eq!((canvas.reader.panes.len(), canvas.reader.stage.is_alone), (2, is_alone));
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        canvas.read_with(cx, |canvas, _| assert!(!canvas.reader.is_shown, "alone: {is_alone}"));
    }
}

#[gpui::test]
fn typing_starts_a_search_where_nobody_writes(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let typed = |cx: &mut VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.palette.as_ref().map(|palette| palette.words.clone()));
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    cx.run_until_parked();
    cx.simulate_input("answer");
    assert_eq!(typed(cx), Some(vec!["answer".to_string()]));
    let root = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().root_id.clone());
    select(&root, &canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.close_palette(window, cx));
    cx.simulate_input("placed");
    cx.simulate_keystrokes("enter");
    assert_eq!(selected(&canvas, cx).as_deref(), Some("placed"), "the card that was found is the one that Return opens");
    canvas.update_in(cx, |canvas, window, cx| canvas.open_drawer(canvas.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    cx.simulate_input("answer");
    assert_eq!(typed(cx), None);
}

#[gpui::test]
fn an_open_note_is_asked_with_the_key_of_every_field(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    let show = |edits, cx: &mut VisualTestContext| {
        canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of("docked").unwrap(), true, edits, window, cx));
        cx.run_until_parked();
    };
    show(true, cx);
    cx.simulate_input("!");
    cx.simulate_keystrokes("cmd-shift-enter");
    assert!(!node("docked", &canvas, cx).is_docked(), "it is placed from its field too");
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of("docked").unwrap(), true, false, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter");
    assert!(!node("docked", &canvas, cx).is_note(), "it became a question");
}

#[gpui::test]
fn the_newest_answer_stops_unless_another_is_selected(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    let can_stop = |cx: &mut VisualTestContext| cx.update(|window, cx| window.is_action_available(&commands::StopAnswer, cx));
    assert!(!can_stop(cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(0, None, "Why?", None, window, cx));
    assert!(can_stop(cx));
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("hotkeys");
    assert_eq!(canvas.read_with(cx, |canvas, _| canvas.found_commands()), ["Keyboard Shortcuts"]);
}

#[gpui::test]
fn tab_goes_on_from_every_button_on_the_canvas(cx: &mut TestAppContext) {
    let (canvas, cx) = open(cx);
    canvas.update_in(cx, |canvas, window, cx| window.focus(&canvas.focus, cx));
    let mut buttons = 0;
    for _ in 0..16 {
        cx.simulate_keystrokes("ctrl-tab");
        let focus = cx.update(|window, cx| window.focused(cx));
        if canvas.update_in(cx, |canvas, window, _| canvas.is_on_card(window)) {
            continue;
        }
        buttons += 1;
        cx.simulate_keystrokes("tab");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), focus);
        cx.simulate_keystrokes("shift-tab");
        assert!(canvas.read_with(cx, |canvas, _| canvas.writing_in().is_none()));
    }
    assert!(buttons > 3);
}
