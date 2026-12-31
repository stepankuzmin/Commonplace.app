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
fn a_long_label_leaves_room_for_the_key_beside_it(cx: &mut TestAppContext) {
    let (sheet, _, cx) = open(Section::Questions, cx);
    let label = "Compare with everything else about rivers ".repeat(5);
    sheet.update(cx, |sheet, cx| sheet.change_questions(|questions| questions.edit(true, "explain", &label, "Compare."), cx));
    cx.run_until_parked();
    let body = cx.debug_bounds("settings-body").expect("the page is there");
    let pill = cx.debug_bounds("pill: explain").expect("the question is there");
    assert!(pill.right() <= body.right(), "{pill:?} goes over the edge of {body:?}");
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

#[gpui::test]
fn a_typed_model_is_taken_only_after_it_used_a_tool(cx: &mut TestAppContext) {
    use crate::{ai::tests::{STREAM, event, serve}, settings::{self, Choice}};
    use serde_json::{Value, json};
    use std::io::Write;
    cx.executor().allow_parking();
    let address = serve(|_, body, stream| {
        let body: Value = serde_json::from_str(body).unwrap();
        let call = format!("data: {}\n\n", json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c", "function": { "name": "ready", "arguments": "{}" } }] } }] }));
        let answer = if body["model"] == "actor" && body["messages"].as_array().unwrap().len() == 1 { call } else { event("done") };
        stream.write_all((STREAM.to_string() + &answer).as_bytes()).unwrap();
    });
    let (sheet, _, cx) = open(Section::Appearance, cx);
    let store = sheet.read_with(cx, |sheet, _| sheet.store.clone());
    settings::choose(&store, Choice::Custom).unwrap();
    settings::set(&store, Choice::Custom, "address", &address).unwrap();
    sheet.update_in(cx, |sheet, window, cx| sheet.model = model::Pane::new(&store, Purpose::Settings, window, cx));
    let mut try_one = |id: &str| {
        sheet.update(cx, |sheet, cx| sheet.try_model(id.into(), cx));
        while sheet.read_with(cx, |sheet, _| sheet.model.trial_words().starts_with("Testing")) {
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        (settings::setting(&store, Choice::Custom, "model"), sheet.read_with(cx, |sheet, _| sheet.model.trial_words().to_string()))
    };
    assert_eq!(try_one("talker"), (String::new(), "talker cannot use tools. Choose another model.".into()));
    assert_eq!(try_one("actor"), ("actor".into(), String::new()));
    assert_eq!(settings::known_to_act(&store, Choice::Custom), ["actor"]);
    settings::set(&store, Choice::Custom, "address", "http://other").unwrap();
    assert!(settings::known_to_act(&store, Choice::Custom).is_empty(), "another server has other models");
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn a_test_of_a_model_that_ends_after_the_address_changed_selects_nothing(cx: &mut TestAppContext) {
    use crate::{ai::tests::{STREAM, serve}, settings::{self, Choice}};
    use gpui_base::input::InputEvent;
    use serde_json::json;
    use std::{io::Write, sync::mpsc};
    cx.executor().allow_parking();
    let (asked, requests) = mpsc::channel();
    let old = serve(move |head, _, stream| {
        let call = format!("data: {}\n\n", json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c", "function": { "name": "ready", "arguments": "{}" } }] } }] }));
        stream.write_all((STREAM.to_string() + &call).as_bytes()).unwrap();
        if head.starts_with("POST") {
            asked.send(()).unwrap();
        }
    });
    let new = serve(|_, _, stream| stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap());
    let (sheet, _, cx) = open(Section::Appearance, cx);
    let store = sheet.read_with(cx, |sheet, _| sheet.store.clone());
    settings::choose(&store, Choice::Custom).unwrap();
    settings::set(&store, Choice::Custom, "address", &old).unwrap();
    sheet.update_in(cx, |sheet, window, cx| sheet.model = model::Pane::new(&store, Purpose::Settings, window, cx));
    sheet.update(cx, |sheet, cx| sheet.try_model("actor".into(), cx));
    // The endpoint answers, but the sheet has not yet heard of it.
    assert!(cx.executor().tick());
    requests.recv_timeout(std::time::Duration::from_secs(5)).expect("the old endpoint was asked");
    sheet.update_in(cx, |sheet, window, cx| {
        sheet.model.address_field().update(cx, |field, cx| {
            field.set_value(new.clone(), window, cx);
            cx.emit(InputEvent::Blur);
        });
    });
    cx.run_until_parked();
    assert_eq!(settings::setting(&store, Choice::Custom, "address"), new);
    assert_eq!(settings::setting(&store, Choice::Custom, "model"), "");
    assert!(settings::known_to_act(&store, Choice::Custom).is_empty());
    assert_eq!(sheet.read_with(cx, |sheet, _| sheet.model.trial_words().to_string()), "");
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_chosen_font_is_saved_and_the_usual_one_leaves_no_trace() {
    // Only the text system of macOS has a list of fonts.
    let fonts = std::sync::Arc::new(gpui_platform_apple::AppleTextSystem::new());
    let mut cx = TestAppContext::build_with_text_system(gpui::TestDispatcher::new(0), None, fonts);
    let (sheet, _, cx) = open(Section::Appearance, &mut cx);
    let store = sheet.read_with(cx, |sheet, _| sheet.store.clone());
    let mut choose = |words: &str| {
        sheet.update_in(cx, |sheet, window, cx| sheet.toggle_fonts(&crate::canvas::card::READING_FONT, window, cx));
        cx.run_until_parked();
        cx.simulate_input(words);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let is_closed = sheet.read_with(cx, |sheet, _| sheet.fonts.is_none());
        cx.simulate_keystrokes("escape");
        (crate::settings::font(&store, "reading-font"), is_closed)
    };
    assert_eq!(choose("georgia"), (Some("Georgia".into()), true));
    assert_eq!(choose("zapf dingbats"), (Some("Georgia".into()), false), "no font fits, so the list stays open");
    // Without a search, the first line is the usual font.
    assert_eq!(choose(""), (None, true));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[gpui::test]
fn the_arrows_go_through_the_fonts_and_escape_closes_only_the_list(cx: &mut TestAppContext) {
    let (sheet, is_closed, cx) = open(Section::Appearance, cx);
    sheet.update_in(cx, |sheet, window, cx| sheet.toggle_fonts(&crate::canvas::card::WRITING_FONT, window, cx));
    cx.run_until_parked();
    let active = |cx: &VisualTestContext| sheet.read_with(cx, |sheet, _| sheet.fonts.as_ref().map(fonts::Picker::active));
    sheet.update(cx, |sheet, _| sheet.fonts.as_mut().unwrap().show_for_test(&["Menlo", "Monaco"]));
    cx.simulate_keystrokes("down");
    assert_eq!(active(cx), Some(1));
    cx.simulate_keystrokes("down");
    assert_eq!(active(cx), Some(0));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(active(cx).is_none() && !is_closed.get());
}

#[gpui::test]
fn canvas_settings_switches_the_minimap_on_and_off(cx: &mut TestAppContext) {
    let (sheet, _, cx) = open(Section::Canvas, cx);
    for shown in [true, false] {
        let switch = cx.debug_bounds("minimap-switch").unwrap();
        cx.simulate_click(switch.center(), gpui::Modifiers::none());
        cx.run_until_parked();
        sheet.read_with(cx, |sheet, _| assert_eq!(sheet.store.preferences().get("minimap").is_some_and(|value| value == "on"), shown));
    }
}

fn wait_for(cx: &mut VisualTestContext, is_there: impl Fn(&mut VisualTestContext) -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !is_there(cx) {
        assert!(std::time::Instant::now() < deadline, "it never came");
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui::test]
fn a_server_is_added_by_its_address_and_a_sign_in_in_the_browser(cx: &mut TestAppContext) {
    use crate::{ai::tests::service::service, settings::servers::{self, tests::{Place, browse}}};
    cx.executor().allow_parking();
    let (address, state) = service(true);
    let (sheet, is_closed, cx) = open(Section::Model, cx);
    sheet.update_in(cx, |sheet, window, cx| sheet.show(Section::Servers, window, cx));
    let place = Place(sheet.read_with(cx, |sheet, _| sheet.store.clone()));
    let rows = |cx: &mut VisualTestContext| sheet.read_with(cx, |sheet, _| sheet.servers.as_ref().unwrap().rows());
    let typed = |cx: &mut VisualTestContext| sheet.read_with(cx, |sheet, cx| sheet.servers.as_ref().unwrap().typed(cx));
    let problem = |cx: &mut VisualTestContext| sheet.read_with(cx, |sheet, _| sheet.servers.as_ref().unwrap().problem.clone());

    // What does not work stays in the field.
    cx.simulate_input("mcp.example.com");
    cx.simulate_keystrokes("enter");
    wait_for(cx, |cx| !problem(cx).is_empty());
    assert_eq!((problem(cx).as_str(), typed(cx).as_str()), ("Enter a full URL, like https://mcp.example.com/mcp.", "mcp.example.com"));

    cx.simulate_keystrokes("cmd-a");
    cx.simulate_input(&address);
    cx.simulate_keystrokes("enter");
    wait_for(cx, |cx| cx.opened_url().is_some());
    assert!(rows(cx).is_empty() && problem(cx).is_empty());
    browse(cx.opened_url().unwrap());
    wait_for(cx, |cx| !rows(cx).is_empty());
    assert_eq!((rows(cx), typed(cx)), (vec![("Paper Search".to_string(), "2 tools".to_string())], String::new()));

    // The server takes the sign-in back. The person sees it the next time and signs in again.
    state.lock().unwrap().token = Some("another".into());
    state.lock().unwrap().is_revoked = true;
    sheet.update_in(cx, |sheet, window, cx| sheet.show(Section::Appearance, window, cx));
    sheet.update_in(cx, |sheet, window, cx| sheet.show(Section::Servers, window, cx));
    assert_eq!(rows(cx)[0].1, "Connecting…");
    wait_for(cx, |cx| rows(cx)[0].1 == "Signed out");
    let button = cx.debug_bounds("server-sign-in").expect("there is a way to sign in");
    let before = cx.opened_url();
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    wait_for(cx, |cx| cx.opened_url() != before);
    browse(cx.opened_url().unwrap());
    wait_for(cx, |cx| rows(cx)[0].1 == "2 tools");

    let button = cx.debug_bounds("server-remove").unwrap();
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    wait_for(cx, |cx| rows(cx).is_empty());
    assert!(servers::list(&place.0).is_empty() && !is_closed.get());
}

#[gpui::test]
fn a_sign_in_that_the_person_cancels_leaves_the_address_and_no_server(cx: &mut TestAppContext) {
    use crate::{ai::tests::service::service, settings::servers::{self, tests::Place}};
    cx.executor().allow_parking();
    let (address, state) = service(true);
    let (sheet, _, cx) = open(Section::Model, cx);
    sheet.update_in(cx, |sheet, window, cx| sheet.show(Section::Servers, window, cx));
    let place = Place(sheet.read_with(cx, |sheet, _| sheet.store.clone()));
    cx.simulate_input(&address);
    cx.simulate_keystrokes("enter");
    wait_for(cx, |cx| cx.opened_url().is_some());
    cx.run_until_parked();
    let cancel = cx.debug_bounds("server-cancel").expect("there is a way back");
    cx.simulate_click(cancel.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    let (typed, problem) = sheet.read_with(cx, |sheet, cx| (sheet.servers.as_ref().unwrap().typed(cx), sheet.servers.as_ref().unwrap().problem.clone()));
    assert_eq!((typed, problem), (address, String::new()));
    let redirect = state.lock().unwrap().asked["registered"].clone();
    let port = url::Url::parse(&redirect).unwrap().port().unwrap();
    wait_for(cx, |_| std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    assert!(servers::list(&place.0).is_empty());
}

#[gpui::test]
fn the_privacy_page_allows_the_web_until_the_person_quits_or_asks_again(cx: &mut TestAppContext) {
    use crate::settings::access::{self, Access, Kind};
    let (sheet, _, cx) = open(Section::Privacy, cx);
    let allows = |cx: &mut VisualTestContext| cx.update(|_, cx| [Kind::Search, Kind::Images].map(|kind| Access::of(cx).allows(kind)));
    assert_eq!(allows(cx), [false, false], "the app asks first");
    // The keyboard goes from the close button through the sections to the choices.
    cx.update(|window, cx| {
        let focus = sheet.focus_handle(cx);
        (0..SECTIONS.len() + 3).for_each(|_| controls::step_focus(&focus, false, window, cx));
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse("enter").unwrap() });
    cx.run_until_parked();
    assert_eq!(allows(cx), [true, false]);
    // The page follows what the person allows elsewhere.
    cx.update(|_, cx| {
        access::set(Kind::Search, false, cx);
        access::set(Kind::Images, true, cx);
    });
    cx.run_until_parked();
    assert_eq!(allows(cx), [false, true]);
}

#[gpui::test]
fn file_settings_are_independent_and_off_at_first(cx: &mut TestAppContext) {
    let (sheet, _, cx) = open(Section::Canvas, cx);
    let store = sheet.read_with(cx, |sheet, _| sheet.store.clone());
    for name in ["ask-on-close", "close-on-quit"] {
        assert!(!store.preferences().contains_key(name));
        for enabled in [true, false] {
            let switch = cx.debug_bounds(name).unwrap();
            cx.simulate_click(switch.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            assert_eq!(store.preferences().get(name).is_some_and(|value| value == "on"), enabled);
        }
    }
}
