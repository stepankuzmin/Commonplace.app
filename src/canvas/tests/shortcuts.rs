//! The panel with all shortcuts.

use super::*;
use crate::canvas::shortcuts::{columns, keys_of, listed};
use gpui::KeyBinding;

fn is_open(canvas_view: &Entity<CanvasView>, cx: &VisualTestContext) -> bool {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.shortcuts.is_some())
}

#[gpui::test]
fn every_shortcut_is_on_the_panel_with_its_key(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    TestAppContext::update(cx, crate::menu_bar::install);
    cx.update(|_, cx| {
        for (name, actions) in listed() {
            assert!(actions.iter().all(|action| !keys_of(&[*action], cx).is_empty()), "{name} has no key");
        }
        // Lists and the field of a title have the usual keys of macOS, such as the arrows and Escape.
        let is_usual = |binding: &KeyBinding| binding.predicate().is_some_and(|place| ["Palette", "Title"].iter().any(|name| place.to_string().starts_with(name)));
        let own = crate::composer::keys().into_iter().chain(keys());
        for binding in own.filter(|binding| !is_usual(binding)) {
            assert!(listed().any(|(_, actions)| actions.iter().any(|action| action.partial_eq(binding.action()))), "{} is not on the panel", binding.action().name());
        }
        let keys = |name: &str| keys_of(listed().find(|(listed, _)| *listed == name).expect("it is on the panel").1, cx);
        assert_eq!(keys("Find"), ["⌘F"]);
        assert_eq!(keys("Save As"), ["⇧⌘S"]);
        assert_eq!(keys("Keyboard Shortcuts"), ["⌘/"]);
        assert_eq!(keys("Zoom In or Out"), ["⌘+", "⌘−"]);
        assert_eq!(keys("Page Up"), ["Page Up", "⇧Space"]);
        assert_eq!(keys("Hide Others"), ["⌥⌘H"]);
    });
}

#[gpui::test]
fn the_panel_gives_the_keyboard_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    for close in ["cmd-/", "escape", "tab enter"] {
        cx.dispatch_action(commands::Help);
        assert!(is_open(&canvas_view, cx));
        cx.simulate_keystrokes(close);
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
        assert!(!is_open(&canvas_view, cx), "{close} closes it");
        assert!(canvas_view.update_in(cx, |canvas_view, window, _| canvas_view.focus.is_focused(window)));
    }
    // Settings that were open stay open and have the keyboard again.
    cx.simulate_keystrokes("cmd-,");
    cx.dispatch_action(commands::Help);
    assert!(is_open(&canvas_view, cx));
    cx.simulate_keystrokes("escape");
    assert!(!is_open(&canvas_view, cx) && canvas_view.read_with(cx, |canvas_view, _| canvas_view.setup.sheet().is_some()));
    cx.simulate_keystrokes("escape");
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.setup.sheet().is_none()));
    // The search takes the place of the panel.
    cx.dispatch_action(commands::Help);
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(!is_open(&canvas_view, cx) && canvas_view.read_with(cx, |canvas_view, _| canvas_view.palette.is_some()));
}

#[gpui::test]
fn a_small_window_scrolls_the_panel(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    cx.simulate_resize(gpui::size(px(640.), px(420.)));
    cx.dispatch_action(commands::Help);
    cx.simulate_keystrokes("down down");
    let offset = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.shortcuts.as_ref().unwrap().scroll.offset().y);
    assert_eq!(offset(cx), px(-80.));
    cx.simulate_keystrokes("up up up");
    assert_eq!(offset(cx), px(0.));
}

#[test]
fn the_columns_are_about_as_long_as_each_other() {
    for count in 1..=3 {
        let rows: Vec<usize> = columns(count).iter().map(|groups| groups.iter().map(|group| group.1.len() + 2).sum()).collect();
        assert!(rows.len() == count && rows.iter().max().unwrap() - rows.iter().min().unwrap() <= 6, "{rows:?}");
    }
}

#[gpui::test]
fn commands_are_about_the_card_that_was_clicked_or_reached(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open(cx);
    let title = |id: &str, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.title_of(id));
    let copied = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("cmd-shift-c");
        cx.read_from_clipboard().and_then(|item| item.text()).expect("something was copied")
    };
    let root = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().root_id.clone());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.set_current(&root, window, cx));
    canvas_view.update(cx, |canvas_view, _| canvas_view.selected_card = Some("placed".into()));
    assert!(copied(cx).starts_with(&format!("# {}", title("placed", cx))), "the card that was clicked");
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.reach(canvas_view.index_of("answer").unwrap(), window, cx));
    cx.run_until_parked();
    assert!(copied(cx).starts_with(&format!("# {}", title("answer", cx))), "the card that Tab has reached");
    cx.dispatch_action(commands::ReadOrReturn);
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!((canvas_view.reader.is_shown, canvas_view.current.as_str()), (true, "answer")));
}
