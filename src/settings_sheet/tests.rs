//! The settings in a window that exists only in memory.

use super::*;
use crate::{controls, book::ids, settings::questions::Questions};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc};

fn open(section: Section, cx: &mut TestAppContext) -> (Entity<Sheet>, Rc<Cell<bool>>, &mut VisualTestContext) {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    cx.update(|cx| {
        cx.set_global(Theme::light());
        cx.set_global(Questions::default());
        gpui_base::init(cx);
        cx.bind_keys(controls::keys());
        cx.bind_keys(keys());
    });
    let (sheet, cx) = cx.add_window_view(|window, cx| Sheet::new(store, section, Purpose::Settings, window, cx));
    let is_closed = Rc::new(Cell::new(false));
    let seen = is_closed.clone();
    cx.update(|window, cx| {
        window.activate_window();
        window.focus(&sheet.focus_handle(cx), cx);
        cx.subscribe(&sheet, move |_, event, _| seen.set(seen.get() || matches!(event, Event::Close))).detach();
    });
    cx.run_until_parked();
    (sheet, is_closed, cx)
}

fn question(sheet: &Entity<Sheet>, key: &str, cx: &mut VisualTestContext) -> (String, String, bool) {
    let store = sheet.read_with(cx, |sheet, _| sheet.store.clone());
    let question = Questions::load(&store).find(true, key).cloned().expect("it is there");
    (question.label, question.instruction, question.removed)
}

#[gpui::test]
fn a_question_changes_with_every_letter_and_escape_gives_back_one_level(cx: &mut TestAppContext) {
    let (sheet, is_closed, cx) = open(Section::Questions, cx);
    sheet.update_in(cx, |sheet, window, cx| sheet.open_editor(true, "eli5", window, cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input("Simply");
    assert_eq!(question(&sheet, "eli5", cx).0, "Simply");
    // An empty label changes nothing, and the field shows the old one again when the keyboard leaves it.
    cx.simulate_keystrokes("cmd-a backspace tab");
    cx.run_until_parked();
    assert_eq!(question(&sheet, "eli5", cx).0, "Simply");
    sheet.read_with(cx, |sheet, cx| assert_eq!(sheet.editor.as_ref().unwrap().label.read(cx).value(), "Simply"));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(sheet.read_with(cx, |sheet, _| sheet.editor.is_none()) && !is_closed.get());
    cx.simulate_keystrokes("escape");
    assert!(is_closed.get());
}

#[gpui::test]
fn removed_questions_make_room_for_one_of_the_persons_own(cx: &mut TestAppContext) {
    let (sheet, _, cx) = open(Section::Questions, cx);
    sheet.update_in(cx, |sheet, window, cx| {
        sheet.change_questions(|questions| questions.remove(true, "deeper", true), cx);
        sheet.add_question(true, window, cx);
    });
    cx.run_until_parked();
    // The label is selected, so that the first letter replaces it.
    cx.simulate_input("Compare");
    cx.simulate_keystrokes("enter");
    assert_eq!(question(&sheet, "custom", cx), ("Compare".into(), "Ask a focused question about this.".into(), false));
    assert!(question(&sheet, "deeper", cx).2 && sheet.read_with(cx, |sheet, _| sheet.editor.is_none()));
}

#[gpui::test]
fn the_arrows_go_through_the_sections_and_tab_stays_in_the_sheet(cx: &mut TestAppContext) {
    let (sheet, _, cx) = open(Section::Appearance, cx);
    cx.simulate_keystrokes("tab down");
    cx.run_until_parked();
    assert_eq!(sheet.read_with(cx, |sheet, _| sheet.section), Section::Canvas);
    cx.simulate_keystrokes("up");
    assert_eq!(sheet.read_with(cx, |sheet, _| sheet.section), Section::Appearance);
    for _ in 0..30 {
        cx.simulate_keystrokes("tab");
        assert!(cx.update(|window, cx| sheet.focus_handle(cx).contains_focused(window, cx)));
    }
}

#[test]
fn the_version_has_the_commit_when_make_gives_it() {
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    assert_eq!(super::version(Some("203468e")), format!("{version} (203468e)"));
    assert_eq!(super::version(None), version);
}
