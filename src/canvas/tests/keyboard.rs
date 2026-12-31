//! The canvas view without a pointer: selecting, opening, writing, deleting and searching.

use super::*;

pub(super) fn document(id: &str, canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> crate::book::Document {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document(id).unwrap().clone())
}

fn last(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> crate::book::Document {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents.last().unwrap().1.as_ref().clone())
}

fn selected(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> Option<String> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.selected_card.clone())
}

fn select(id: &str, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of(id).unwrap(), window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn tab_writes_a_branch_and_goes_on_from_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    cx.run_until_parked();
    // Nothing is selected yet, so the first Tab only selects the card where the person was last.
    cx.simulate_keystrokes("tab");
    assert_eq!((selected(&canvas_view, cx).as_deref(), ids(&canvas_view, cx).len()), (Some("answer"), 3));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("First");
    cx.simulate_keystrokes("enter");
    let first = last(&canvas_view, cx);
    assert_eq!((first.markdown.as_str(), first.parent_id.as_deref(), first.is_note(), first.is_docked()), ("First", Some("answer"), true, false));
    assert_eq!(selected(&canvas_view, cx), Some(first.id.clone()));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("cmd-enter");
    let second = last(&canvas_view, cx);
    assert_eq!((&second.origin["question"], second.parent_id.as_deref(), second.is_pending), (&json!("Why?"), Some(first.id.as_str()), true));
    assert_eq!(selected(&canvas_view, cx), Some(second.id));
    // Escape leaves nothing behind, and neither does a branch without words.
    let count = ids(&canvas_view, cx).len();
    select("answer", &canvas_view, cx);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Never mind");
    cx.simulate_keystrokes("escape");
    assert_eq!((ids(&canvas_view, cx).len(), selected(&canvas_view, cx).as_deref()), (count, Some("answer")));
}

#[gpui::test]
fn a_quick_question_starts_a_branch(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    select("answer", &canvas_view, cx);
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("2");
    let asked = last(&canvas_view, cx);
    assert_eq!((&asked.origin["lens"], asked.parent_id.as_deref(), asked.is_pending), (&json!("eli5"), Some("answer"), true));
    assert_eq!(selected(&canvas_view, cx), Some(asked.id));
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.writing.is_none()));
}

#[gpui::test]
fn a_branch_can_be_read_while_it_is_written(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.camera.scale = 0.1);
    select("answer", &canvas_view, cx);
    cx.simulate_keystrokes("tab");
    canvas_view.read_with(cx, |canvas_view, _| {
        let (_, place) = canvas_view.branch_in_writing().unwrap();
        let area = canvas_view.place_rect(place);
        assert!(canvas_view.camera.scale > 0.9 && canvas_view.area.contains(&area.origin) && area.bottom() <= canvas_view.area.bottom(), "{area:?}");
    });
}

#[gpui::test]
fn arrows_select_tab_writes_and_delete_deletes(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().root_id.clone());
    select(&root, &canvas_view, cx);
    cx.simulate_keystrokes("right");
    assert_eq!(selected(&canvas_view, cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("right");
    assert_eq!(selected(&canvas_view, cx).as_deref(), Some("placed"));
    cx.simulate_keystrokes("right left");
    assert_eq!(selected(&canvas_view, cx).as_deref(), Some("answer"));
    cx.simulate_keystrokes("tab");
    cx.simulate_input("Below");
    cx.simulate_keystrokes("enter");
    assert_eq!((last(&canvas_view, cx).markdown.as_str(), last(&canvas_view, cx).parent_id.as_deref()), ("Below", Some("answer")));
    select("answer", &canvas_view, cx);
    cx.simulate_keystrokes("alt-.");
    assert!(document("answer", &canvas_view, cx).collapsed);
    let before = ids(&canvas_view, cx);
    cx.simulate_keystrokes("backspace");
    assert_eq!((ids(&canvas_view, cx), selected(&canvas_view, cx)), (vec!["placed".to_string()], Some(root.clone())));
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(ids(&canvas_view, cx).len(), before.len());
    // The starting document stays, and in the reader the key deletes nothing.
    select(&root, &canvas_view, cx);
    cx.simulate_keystrokes("backspace");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("answer", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("backspace");
    assert_eq!(ids(&canvas_view, cx).len(), before.len());
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone()), "answer");
    cx.simulate_keystrokes("cmd-l");
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.current.clone()), root);
}

#[gpui::test]
fn space_does_nothing_on_a_selected_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    select("answer", &canvas_view, cx);
    cx.simulate_keystrokes("space");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("space").unwrap() });
    canvas_view.read_with(cx, |canvas_view, _| assert!(canvas_view.writing.is_none() && canvas_view.palette.is_none() && !canvas_view.reader.is_shown));
    assert_eq!(selected(&canvas_view, cx).as_deref(), Some("answer"));
}

#[gpui::test]
fn escape_in_the_reader_always_returns_to_the_canvas_view(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().root_id.clone());
    for is_alone in [false, true] {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            canvas_view.open_in_reader(&root, window, cx);
            canvas_view.open_in_reader("answer", window, cx);
            if is_alone {
                canvas_view.toggle_alone(1, window, cx);
            }
            assert_eq!((canvas_view.reader.panes.len(), canvas_view.reader.stage.is_alone), (2, is_alone));
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        canvas_view.read_with(cx, |canvas_view, _| assert!(!canvas_view.reader.is_shown, "alone: {is_alone}"));
    }
}

#[gpui::test]
fn typing_starts_a_search_where_nobody_writes(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let typed = |cx: &mut VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.as_ref().map(|palette| palette.words.clone()));
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    cx.run_until_parked();
    cx.simulate_input("answer");
    assert_eq!(typed(cx), Some(vec!["answer".to_string()]));
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().root_id.clone());
    select(&root, &canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.close_palette(window, cx));
    cx.simulate_input("placed");
    cx.simulate_keystrokes("enter");
    assert_eq!(selected(&canvas_view, cx).as_deref(), Some("placed"), "the card that was found is the one that Return opens");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_branch(canvas_view.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    cx.simulate_input("answer");
    assert_eq!(typed(cx), None);
}

#[gpui::test]
fn an_open_note_is_asked_with_the_key_of_every_field(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let show = |edits, cx: &mut VisualTestContext| {
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, edits, window, cx));
        cx.run_until_parked();
    };
    show(true, cx);
    cx.simulate_input("!");
    cx.simulate_keystrokes("cmd-shift-enter");
    assert!(!document("docked", &canvas_view, cx).is_docked(), "it is placed from its field too");
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, false, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-enter");
    assert!(!document("docked", &canvas_view, cx).is_note(), "it became a question");
}

#[gpui::test]
fn the_newest_answer_stops_unless_another_is_selected(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    let can_stop = |cx: &mut VisualTestContext| cx.update(|window, cx| window.is_action_available(&commands::StopAnswer, cx));
    assert!(!can_stop(cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(0, None, "Why?", None, window, cx));
    assert!(can_stop(cx));
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("hotkeys");
    assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands()), ["Keyboard Shortcuts"]);
}

#[gpui::test]
fn tab_goes_on_from_every_button_in_the_canvas_view(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.focus, cx));
    let mut buttons = 0;
    for _ in 0..16 {
        cx.simulate_keystrokes("ctrl-tab");
        let focus = cx.update(|window, cx| window.focused(cx));
        if canvas_view.update_in(cx, |canvas_view, window, _| canvas_view.is_on_card(window)) {
            continue;
        }
        buttons += 1;
        cx.simulate_keystrokes("tab");
        assert_ne!(cx.update(|window, cx| window.focused(cx)), focus);
        cx.simulate_keystrokes("shift-tab");
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.writing_in().is_none()));
    }
    assert!(buttons > 3);
}
