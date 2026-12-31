//! The command palette: what it offers in each place, and what its commands are about.

use super::*;

/// What the palette offers for some words, and closes it again.
fn offered(words: &str, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    let names = canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands());
    cx.simulate_keystrokes("escape");
    names
}

fn run(words: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input(words);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
}

fn has(names: &[String], name: &str) -> bool {
    names.iter().any(|own| own == name)
}

#[gpui::test]
fn the_palette_offers_what_can_be_done_in_this_place(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("answer".into()));
    let on_canvas_view = offered("", &canvas_view, cx);
    for name in ["New Note", "Tidy Up", "Rename", "Delete Branch", "Open in Reader", "New Window", "Settings…", "Keyboard Shortcuts", "Quit Commonplace"] {
        assert!(has(&on_canvas_view, name), "{name} is missing in {on_canvas_view:?}");
    }
    for name in ["Next Highlight", "Read Alone", "Edit Note", "Undo", "Bold", "Command Palette…", "Stop Answer"] {
        assert!(!has(&on_canvas_view, name), "{name} cannot be done here");
    }
    let mut once = on_canvas_view.clone();
    once.sort();
    once.dedup();
    assert_eq!(once.len(), on_canvas_view.len(), "each command is there once: {on_canvas_view:?}");

    cx.simulate_keystrokes("enter");
    let in_reader = offered("", &canvas_view, cx);
    assert!(["Next Highlight", "Read Alone", "Back to Canvas View", "Increase Text Size"].iter().all(|name| has(&in_reader, name)), "{in_reader:?}");
    assert!(!["New Note", "Tidy Up", "Pin Window", "Zoom In"].iter().any(|name| has(&in_reader, name)), "{in_reader:?}");

    // Behind the settings, the card is out of reach.
    cx.simulate_keystrokes("escape cmd-,");
    let in_settings = offered("", &canvas_view, cx);
    assert!(has(&in_settings, "Settings…") && !has(&in_settings, "Delete Branch") && !has(&in_settings, "New Note"), "{in_settings:?}");
}

#[gpui::test]
fn a_command_is_about_the_card_or_the_field_from_before(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("placed".into()));
    run("delete br", cx);
    assert!(!ids(&canvas_view, cx).contains(&"placed".to_string()));
    run("undo", cx);
    assert!(ids(&canvas_view, cx).contains(&"placed".to_string()));

    // What is written stays, and so does what is selected in it.
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, true, window, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    run("bold", cx);
    cx.simulate_keystrokes("cmd-right enter");
    let words = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents["docked"].markdown.clone());
    assert_eq!(words, "**Words of docked**");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_branch(canvas_view.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    // The commands of the canvas view are at hand here too.
    assert!(has(&offered("tidy", &canvas_view, cx), "Tidy Up"));

    // A note that is open is still there for its commands.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, false, window, cx));
    cx.run_until_parked();
    run("delete note", cx);
    assert!(!ids(&canvas_view, cx).contains(&"docked".to_string()));
}

#[gpui::test]
fn the_search_and_the_palette_are_one_field(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("words");
    let first = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| (canvas_view.found_cards().len(), canvas_view.found_commands().len()));
    assert_eq!(first(cx), (3, 0));
    cx.simulate_keystrokes("cmd-shift-p");
    assert_eq!(first(cx), (3, 0), "the words stay, and documents are found from the palette too");
    cx.simulate_keystrokes("cmd-shift-p");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_none()));
    // Without a canvas there is nothing to search, but there are commands.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.show_nothing(window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-f");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_none()));
    let names = offered("", &canvas_view, cx);
    assert!(has(&names, "New Canvas…") && !has(&names, "Save"), "{names:?}");
}

#[gpui::test]
fn document_search_skips_delete_commands(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("answer".into()));
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("delete");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands().is_empty()));
    cx.simulate_keystrokes("cmd-shift-p");
    assert!(has(&canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands()), "Delete Branch"));
    cx.simulate_keystrokes("escape");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, false, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-f");
    cx.simulate_input("delete");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands().is_empty()));
    cx.simulate_keystrokes("cmd-shift-p");
    assert!(has(&canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands()), "Delete Note"));
}

#[gpui::test]
fn a_covered_canvas_stays_out_of_search(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.setup.is_ready = Some(true);
        canvas_view.new_canvas(window, cx);
        canvas_view.paste_for_test("abc", window, cx);
    });
    cx.run_until_parked();
    let field = cx.update(|window, cx| window.focused(cx).unwrap());
    cx.simulate_keystrokes("cmd-shift-p");
    cx.simulate_input("rabbits");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_some() && canvas_view.found_cards().is_empty()));
    cx.simulate_keystrokes("escape");
    assert!(cx.update(|window, _| field.is_focused(window)));
    cx.simulate_keystrokes("cmd-right backspace");
    assert!(canvas_view.read_with(cx, |canvas_view, cx| canvas_view.has_entry_text(cx)));
    assert!(ids(&canvas_view, cx).contains(&"answer".to_string()));
}

fn edit_docked_note(cx: &mut TestAppContext) -> (Entity<CanvasView>, &mut VisualTestContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of("docked").unwrap(), true, true, window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Why?");
    (canvas_view, cx)
}

#[gpui::test]
fn the_palette_asks_the_words_still_being_typed(cx: &mut TestAppContext) {
    let (canvas_view, cx) = edit_docked_note(cx);
    run("ask about note", cx);
    assert_eq!(
        keyboard::document("docked", &canvas_view, cx).origin["question"],
        "Why?"
    );
}

#[gpui::test]
fn the_palette_places_the_words_still_being_typed(cx: &mut TestAppContext) {
    let (canvas_view, cx) = edit_docked_note(cx);
    run("place note on canvas view", cx);
    let placed = keyboard::document("docked", &canvas_view, cx);
    assert!(!placed.is_docked());
    assert_eq!(placed.markdown, "Why?");
}

#[gpui::test]
fn the_palette_keeps_the_caret_and_words_when_editing_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = edit_docked_note(cx);
    cx.simulate_keystrokes("left");
    run("edit note", cx);
    cx.simulate_input(" now");
    cx.simulate_keystrokes("cmd-right enter");
    assert_eq!(keyboard::document("docked", &canvas_view, cx).markdown, "Why now?");
}

#[gpui::test]
fn settings_give_the_keyboard_back_to_a_docked_note(cx: &mut TestAppContext) {
    let (canvas_view, cx) = edit_docked_note(cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("answer".into()));
    cx.simulate_keystrokes("cmd-, escape backspace");
    assert!(ids(&canvas_view, cx).contains(&"answer".to_string()), "the card behind the note is still there");
    cx.simulate_keystrokes("enter");
    assert_eq!(keyboard::document("docked", &canvas_view, cx).markdown, "Why");
}

#[gpui::test]
fn settings_give_the_keyboard_back_to_the_field_in_the_reader(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_in_reader("answer", window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| window.focus(&canvas_view.reader.composer.as_ref().unwrap().0.focus_handle(cx), cx));
    cx.simulate_input("Why?");
    cx.simulate_keystrokes("cmd-, escape backspace");
    assert!(ids(&canvas_view, cx).contains(&"answer".to_string()), "the card above the field is still there");
    let words = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().unsent(crate::book::versions::Field::Reader).to_string());
    assert_eq!(words, "Why");
    // Search that was open is gone, so the keyboard goes to what had it before the search.
    cx.simulate_keystrokes("cmd-f cmd-, escape backspace");
    let words = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().unsent(crate::book::versions::Field::Reader).to_string());
    assert_eq!(words, "Wh");
}

#[gpui::test]
fn saving_during_a_search_leaves_the_keyboard_in_the_search(cx: &mut TestAppContext) {
    for panel in ["cmd-f", "cmd-shift-p", "cmd-,"] {
        let (canvas_view, cx) = edit_docked_note(cx);
        cx.simulate_keystrokes(panel);
        let field = cx.update(|window, cx| window.focused(cx).unwrap());
        // Command-S does this before it saves.
        assert!(canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.keep_all_text(window, cx)));
        assert!(cx.update(|window, _| field.is_focused(window)), "{panel}");
        cx.simulate_keystrokes("backspace");
        assert_eq!(keyboard::document("docked", &canvas_view, cx).markdown, "Why?", "{panel}");
        // The note is still open, so the keyboard goes back to it.
        cx.simulate_keystrokes("escape enter");
        cx.simulate_input("!");
        cx.simulate_keystrokes("enter");
        assert_eq!(keyboard::document("docked", &canvas_view, cx).markdown, "Why?!", "{panel}");
    }
}

#[gpui::test]
fn merge_cards_from_the_palette(cx: &mut TestAppContext) {
    let (view, cx) = versions::open_canvas(versions::tree(), cx);
    view.update(cx, |view, _| view.selected_card = Some("b".into()));
    let commands = offered("merge", &view, cx);
    assert!(commands.iter().any(|name| name.to_lowercase() == "merge branch into parent"));
    assert!(commands.iter().any(|name| name.to_lowercase() == "merge children into this card"));
    run("merge branch into parent", cx);
    view.read_with(cx, |view, _| {
        assert!(view.index_of("b").is_none());
        assert!(view.index_of("c").is_none());
        assert!(view.index_of("d").is_some());
    });
}
