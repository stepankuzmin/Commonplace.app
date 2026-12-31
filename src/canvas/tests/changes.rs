//! What an agent changes in the open canvas, and how the person takes it back.

use super::{
    versions::{Agent, open_canvas, tree},
    *,
};

/// Changes the open canvas as an agent does, and returns what the agent hears.
fn change(agent: &mut Agent, canvas_view: &Entity<CanvasView>, operation: &str, actions: Value, cx: &mut VisualTestContext) -> Value {
    let (canvas, revision) = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().map(|canvas| (canvas.id.clone(), canvas.revision())).unwrap());
    let sent = json!({ "canvas": canvas, "revision": revision, "operation_id": operation, "actions": actions });
    agent.call("change", json!({ "sent": sent, "by": "Claude Code" }), cx);
    agent.heard.try_iter().map(|said| said["value"].clone()).last().unwrap()
}

/// The canvas view shows exactly what is in the canvas.
fn assert_shown(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
    canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        assert_eq!(canvas_view.cards.len(), canvas.documents.len());
        for card in &canvas_view.cards {
            let document = canvas.document(&card.id).unwrap();
            assert_eq!((card.x, card.y, card.is_collapsed, &card.parent, card.is_docked), (document.position.0 as f32, document.position.1 as f32, document.collapsed, &document.parent_id, document.is_docked()));
            assert_eq!(canvas_view.order.iter().filter(|shown| canvas_view.cards[**shown].id == card.id).count(), usize::from(!card.is_docked));
        }
    });
}

#[gpui::test]
fn the_window_shows_what_an_agent_changed_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    let places = |cx: &mut VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents.values().map(|document| (document.id.clone(), document.position, document.collapsed, document.origin.clone())).collect::<Vec<_>>());
    let before = places(cx);
    let result = change(&mut agent, &canvas_view, "o1", json!([
        { "op": "add", "text": "Both dig.", "title": "Together", "alias": "t", "box": { "x": 100, "y": 900, "width": 300, "height": 200 } },
        { "op": "add", "kind": "note", "text": "Look here", "parent": "a", "dock": true, "quote": "rabbits" },
        { "op": "link", "source": "t", "target": "b" },
        { "op": "move", "id": "b", "dx": 40, "dy": 30, "scope": "branch" },
        { "op": "collapse", "id": "d", "closed": true },
    ]), cx);
    assert_eq!(result["status"], "saved");
    assert_shown(&canvas_view, cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.toasts.iter().any(|toast| toast.says("Claude Code added a card, added a note, added a connection, arranged a card, collapsed a card.")));
        let note = canvas_view.index_of(result["added"][1].as_str().unwrap()).unwrap();
        assert!(canvas_view.cards[note].anchor.is_some(), "the words of the note were found");
        assert!(canvas_view.saver.flush().is_none());
    });
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas_view, cx);
    assert_eq!(places(cx), before);
}

#[gpui::test]
fn a_card_has_the_size_that_an_agent_gives_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    let frame = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of("c").unwrap()].frame());
    let before = frame(cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "resize", "id": "c", "width": 200, "height": 700 }]), cx);
    assert_eq!((frame(cx).w, frame(cx).h), (200., 700.));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    cx.run_until_parked();
    assert_eq!(frame(cx), before, "undo lets the text decide again");
}

#[gpui::test]
fn a_document_that_an_agent_added_gets_its_own_size_back(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    let result = change(&mut agent, &canvas_view, "o1", json!([{ "op": "add", "text": "Both dig." }, { "op": "add", "kind": "note", "text": "Look here" }]), cx);
    for added in result["added"].as_array().unwrap() {
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let card = canvas_view.index_of(added.as_str().unwrap()).unwrap();
            let before = canvas_view.cards[card].frame();
            canvas_view.resize(card, (700., 700.), window);
            canvas_view.reset_size(card, window, cx);
            assert_eq!(canvas_view.cards[card].frame(), before);
        });
    }
}

#[gpui::test]
fn undo_keeps_a_card_while_the_person_renames_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    let result = change(&mut agent, &canvas_view, "o1", json!([{ "op": "add", "text": "Both dig." }]), cx);
    let id = result["added"][0].as_str().unwrap();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.rename(canvas_view.index_of(id).unwrap(), window, cx);
        canvas_view.press_toast(window, cx);
        assert!(canvas_view.index_of(id).is_some());
        assert!(canvas_view.toasts.iter().any(|toast| toast.starts_with("Finish what you do")));
    });
}

#[gpui::test]
fn undo_says_when_the_person_has_gone_on(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.canvas.as_mut().unwrap().update("c", Update { position: Some((9., 9.)), ..Default::default() });
        canvas_view.press_toast(window, cx);
        assert!(canvas_view.toasts.iter().any(|toast| toast.starts_with("Card c has changed since.")));
        assert_eq!(canvas_view.canvas.as_ref().unwrap().documents["c"].position, (9., 9.));
    });
}

#[gpui::test]
fn an_agent_does_not_touch_a_card_that_the_person_renames(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.rename(canvas_view.index_of("c").unwrap(), window, cx));
    let result = change(&mut agent, &canvas_view, "o1", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5, "scope": "branch" }]), cx);
    assert_eq!(result["error"], "busy");
    assert_eq!(change(&mut agent, &canvas_view, "o2", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5 }]), cx)["status"], "saved");
}

#[gpui::test]
fn a_removed_branch_can_still_come_back_after_a_change(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of("d").unwrap(), window, cx));
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas_view, cx);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("d").is_some()));
}

fn said(canvas_view: &Entity<CanvasView>, words: &str, cx: &VisualTestContext) -> bool {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with(words)))
}

fn text(canvas_view: &Entity<CanvasView>, id: &str, cx: &VisualTestContext) -> Option<String> {
    canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().document(id).map(|document| document.markdown.clone()))
}

#[gpui::test]
fn the_settings_close_while_a_suggested_change_is_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    // So narrow that both of them have the same place.
    cx.simulate_resize(gpui::size(px(700.), px(640.)));
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "remove", "id": "c" }]), cx);
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    let (close, panel) = (cx.debug_bounds("close-settings").expect("the settings are open"), cx.debug_bounds("review-panel").expect("the change is there"));
    assert!(panel.contains(&close.center()), "{panel:?} {close:?}");
    cx.simulate_click(close.center(), Modifiers::none());
    cx.run_until_parked();
    assert_eq!((cx.debug_bounds("close-settings"), cx.debug_bounds("review-panel")), (None, Some(panel)));
}

#[gpui::test]
fn a_menu_can_be_used_while_a_suggested_change_is_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "remove", "id": "c" }]), cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.toggle_menu(library::Menu::Share, window, cx));
    cx.run_until_parked();
    let (menu, panel) = (cx.debug_bounds("menu").expect("it is open"), cx.debug_bounds("review-panel").expect("the change is there"));
    let first = menu.origin + point(px(60.), px(20.));
    assert!(panel.contains(&first), "they have the same place: {menu:?} {panel:?}");
    cx.simulate_click(first, Modifiers::none());
    cx.run_until_parked();
    assert!(said(&canvas_view, "Copied", cx));
}

#[gpui::test]
fn the_person_decides_about_a_suggested_change(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    assert_eq!(cx.debug_bounds("review"), None);
    for (operation, id) in [("o1", "c"), ("o2", "d"), ("o3", "b")] {
        assert_eq!(change(&mut agent, &canvas_view, operation, json!([{ "op": "remove", "id": id }]), cx)["status"], "needs_confirmation");
    }
    cx.run_until_parked();
    assert!(text(&canvas_view, "c", cx).is_some() && cx.debug_bounds("review").is_some());
    canvas_view.update(cx, |canvas_view, cx| canvas_view.discard_proposal(cx));
    cx.run_until_parked();
    assert!(text(&canvas_view, "c", cx).is_some());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.apply_proposal(false, window, cx));
    cx.run_until_parked();
    assert_shown(&canvas_view, cx);
    assert!(text(&canvas_view, "d", cx).is_none() && said(&canvas_view, "Claude Code removed a card.", cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    assert!(text(&canvas_view, "d", cx).is_some());
    // The last one waits in a canvas that is opened again.
    let saved = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.clone().unwrap());
    assert_eq!(saved.proposals().keys().collect::<Vec<_>>(), ["o3"]);
}

#[gpui::test]
fn a_change_that_does_not_fit_any_more_is_shown_again(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "edit", "id": "c", "text": "Moles dig too." }]), cx);
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.keep_answer("c", "My own words.", cx);
        canvas_view.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
    assert!(text(&canvas_view, "c", cx).unwrap() == "My own words." && said(&canvas_view, "The canvas has changed since.", cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.apply_proposal(false, window, cx));
    assert_eq!(text(&canvas_view, "c", cx).unwrap(), "Moles dig too.");
    // What cannot happen at all can only be discarded.
    change(&mut agent, &canvas_view, "o2", json!([{ "op": "remove", "id": "c" }]), cx);
    canvas_view.update(cx, |canvas_view, _| drop(canvas_view.canvas.as_mut().unwrap().take(&["c".into()])));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.apply_proposal(false, window, cx));
    cx.run_until_parked();
    canvas_view.update(cx, |canvas_view, cx| canvas_view.discard_proposal(cx));
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().proposals().is_empty()));
}

#[gpui::test]
fn an_agent_cannot_fill_the_branch_field_while_it_is_open(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.start_branch(canvas_view.index_of("c").unwrap(), window, cx));
    let result = change(&mut agent, &canvas_view, "o1", json!([{ "op": "draft", "id": "c", "field": "followup", "text": "How deep?" }]), cx);
    assert_eq!(result["error"], "busy");
}

#[gpui::test]
fn a_question_that_an_agent_drafted_stands_in_the_field_below_the_card(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    let result = change(&mut agent, &canvas_view, "o1", json!([{ "op": "draft", "id": "c", "field": "followup", "text": "How deep?" }]), cx);
    assert_eq!(result["status"], "saved");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.start_branch(canvas_view.index_of("c").unwrap(), window, cx);
        assert_eq!(canvas_view.writing_in().unwrap().read(cx).draft(cx), "How deep?");
    });
}

#[gpui::test]
fn a_branch_is_brought_back_into_the_card_above_and_collapses(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "compact", "target": "a", "sources": ["b"], "scope": "branch", "text": "Rabbits dig **deep**." }]), cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("review").is_some() && text(&canvas_view, "b", cx).is_some());
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.apply_proposal(true, window, cx));
    cx.run_until_parked();
    assert_shown(&canvas_view, cx);
    let finding = canvas_view.read_with(cx, |canvas_view, _| {
        let canvas = canvas_view.canvas.as_ref().unwrap();
        assert!(canvas.documents["b"].collapsed && canvas.documents["c"].collapsed && !canvas.documents["d"].collapsed);
        canvas.children("a").find(|child| child.is_finding()).unwrap().id.clone()
    });
    // The note names its sources, and each of them leads to its card.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.open_note(canvas_view.index_of(&finding).unwrap(), true, false, window, cx));
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        assert!(canvas_view.note.is_some());
        canvas_view.open_source("c", true, window, cx);
        assert!(canvas_view.note.is_none() && canvas_view.selected_card.as_deref() == Some("c"));
        canvas_view.open_source("nothing", true, window, cx);
    });
    assert!(said(&canvas_view, "This card is not on the canvas any more.", cx));
}

/// Suggests something for the app as an agent does, and agrees to it as the person.
fn agree(agent: &mut Agent, canvas_view: &Entity<CanvasView>, operation: &str, action: Value, cx: &mut VisualTestContext) {
    let canvas = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    agent.call("app", json!({ "sent": { "canvas": canvas, "operation_id": operation, "action": action }, "by": "Codex" }), cx);
    let said = agent.heard.try_iter().last().unwrap();
    assert_eq!(said["value"]["status"], "needs_confirmation", "{said}");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.prepare_review();
        canvas_view.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_app_asks_and_stops_for_an_agent_when_the_person_agrees(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    // The agent has another canvas, so the questions of this one go to the provider.
    let mut agent = Agent::beside(&canvas_view, cx);
    agree(&mut agent, &canvas_view, "o1", json!({ "op": "ask", "parent": "a", "question": "How deep?", "quote": "rabbits" }), cx);
    let asked = canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.keys().cloned().collect::<Vec<_>>());
    let document = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents[&asked[0]].clone());
    assert_eq!((asked.len(), &document.origin["question"], &document.origin["anchor"]["offset_start"]), (1, &json!("How deep?"), &json!(4)));
    agree(&mut agent, &canvas_view, "o2", json!({ "op": "stop", "id": asked[0] }), cx);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.running[&asked[0]].is_stopped()));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.receive(&asked[0], crate::ai::Part::End(Err(crate::ai::Failure::new(crate::ai::Kind::Stopped, "Stopped."))), cx));
    agree(&mut agent, &canvas_view, "o3", json!({ "op": "retry", "id": asked[0] }), cx);
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.contains_key(&asked[0])));
    for (operation, scope, count) in [("o4", "one", 2), ("o5", "siblings", 3)] {
        agree(&mut agent, &canvas_view, operation, json!({ "op": "rewrite", "id": "d", "scope": scope }), cx);
        if scope == "one" {
            assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.len()), count);
        } else {
            assert!(said(&canvas_view, "An answer here is still being written.", cx));
        }
    }
    // There is nothing to try again here.
    agree(&mut agent, &canvas_view, "o6", json!({ "op": "retry", "id": "c" }), cx);
    assert!(said(&canvas_view, "The app cannot do this with the document any more.", cx));
}

#[gpui::test]
fn the_app_asks_a_note_and_saves_to_a_new_file_for_an_agent(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::beside(&canvas_view, cx);
    let store = store_of(&canvas_view, cx);
    std::fs::create_dir_all(store.folder()).unwrap();
    agree(&mut agent, &canvas_view, "o1", json!({ "op": "reload" }), cx);
    assert!(said(&canvas_view, "This canvas has no file yet.", cx));
    let (path, other) = (store.folder().join("new.canvas"), store.folder().join("other.canvas"));
    std::fs::write(&other, "mine").unwrap();
    agree(&mut agent, &canvas_view, "o2", json!({ "op": "save_as", "path": other }), cx);
    assert!(std::fs::read_to_string(&other).unwrap() == "mine" && canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.starts_with(&other.display().to_string()))));
    agree(&mut agent, &canvas_view, "o3", json!({ "op": "save_as", "path": path }), cx);
    assert!(std::fs::read_to_string(&path).unwrap().contains("All rabbits can dig."));
    agree(&mut agent, &canvas_view, "o4", json!({ "op": "reload" }), cx);
    agree(&mut agent, &canvas_view, "o5", json!({ "op": "convert_note", "id": "n", "question": "How do they dig?" }), cx);
    canvas_view.read_with(cx, |canvas_view, _| {
        assert!(canvas_view.running.contains_key("n") && !canvas_view.canvas.as_ref().unwrap().documents["n"].is_note());
        canvas_view.saver.flush();
    });
    agree(&mut agent, &canvas_view, "o6", json!({ "op": "pdf", "id": "a", "do": "transcribe" }), cx);
    agree(&mut agent, &canvas_view, "o7", json!({ "op": "pdf", "id": "a", "do": "stop" }), cx);
    agree(&mut agent, &canvas_view, "o8", json!({ "op": "allow_pictures", "id": "a" }), cx);
    assert_eq!(text(&canvas_view, "a", cx).unwrap(), "All rabbits can dig.");
    canvas_view.read_with(cx, |canvas_view, _| drop(canvas_view.saver.flush()));
    std::fs::remove_dir_all(store.folder()).ok();
}

/// Runs a tool as the model of an answer does, on a thread of its own, while the window goes on.
fn as_model(tools: &crate::ai::tools::Tools, name: &str, args: Value, cx: &mut VisualTestContext) -> Value {
    let (run, name) = (tools.run.clone(), name.to_string());
    let call = std::thread::spawn(move || run(&name, &args));
    while !call.is_finished() {
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    call.join().unwrap()
}

#[gpui::test]
fn the_model_of_an_answer_works_on_the_open_canvas_and_on_those_it_was_given(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let other = Canvas::new("Moles", "Moles dig deeper.", None);
    store.save(&other, &other.updated_at).unwrap();
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let tools = |cx: &mut VisualTestContext| canvas_view.update(cx, |canvas_view, cx| canvas_view.tools_for_answer("The model", false, cx).unwrap());
    let (before, _calls) = tools(cx);
    let read = as_model(&before, "read", json!({ "canvas": own }), cx);
    let add = json!({ "canvas": own, "revision": read["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "Both dig." }, { "op": "move", "id": "c", "dx": 5, "dy": 5 }] });
    assert_eq!(as_model(&before, "change", add, cx)["status"], "saved");
    assert_shown(&canvas_view, cx);
    assert!(said(&canvas_view, "The model added a card, arranged a card.", cx));
    assert_eq!(as_model(&before, "read", json!({ "canvas": other.id }), cx)["error"], "forbidden");
    assert!(!before.list.iter().any(|tool| tool["name"] == "web_page"));
    assert_eq!(as_model(&before, "web_page", json!({ "url": "https://example.com" }), cx)["error"], "invalid_action", "nobody turned the web on");

    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.give_canvas(&other.id, "Moles", cx);
        canvas_view.toggle_web(cx);
    });
    cx.run_until_parked();
    let (after, _calls) = tools(cx);
    assert_eq!(as_model(&after, "search", json!({ "canvas": other.id, "query": "deeper" }), cx)["total"], 1);
    assert_eq!(as_model(&after, "library", json!({}), cx)["total"], 2);
    assert!(after.web && after.list.iter().any(|tool| tool["name"] == "web_page"));
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.give_canvas(&other.id, "Moles", cx);
        canvas_view.toggle_web(cx);
    });
    let (last, _calls) = tools(cx);
    assert!(!last.web);
    assert_eq!(as_model(&last, "read", json!({ "canvas": other.id }), cx)["error"], "forbidden");
    canvas_view.read_with(cx, |canvas_view, _| drop(canvas_view.saver.flush()));
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn the_model_of_an_answer_uses_the_servers_that_the_person_added(cx: &mut TestAppContext) {
    use crate::{ai::{Stop, tests::service::service}, settings::servers};
    cx.executor().allow_parking();
    let (canvas, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas, cx);
    let (address, state) = service(false);
    servers::add(&store, &address, &Stop::default(), |_| panic!("nobody has to sign in")).unwrap();
    let (tools, _calls) = canvas.update(cx, |canvas, cx| canvas.tools_for_answer("The model", false, cx).unwrap());
    assert!(["read", "paper_search_search"].iter().all(|name| tools.list.iter().any(|tool| tool["name"] == *name)));
    assert_eq!(as_model(&tools, "paper_search_search", json!({ "query": "deltas" }), cx), json!({ "text": "Two papers." }));
    assert_eq!(state.lock().unwrap().calls.len(), 1);
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn the_menu_shows_what_the_model_may_use(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.toggle_web(cx));
    cx.run_until_parked();
    let button = cx.debug_bounds("reach").unwrap();
    cx.simulate_click(button.center(), Default::default());
    cx.run_until_parked();
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.menu.is_some()));
    cx.simulate_click(button.center(), Default::default());
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.menu.is_none()));
}

#[gpui::test]
fn the_person_changes_the_words_of_a_finding_before_applying_it(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::open(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "compact", "target": "a", "sources": ["b"], "text": "Rabbits dig" }]), cx);
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.edit_finding(window, cx));
    cx.run_until_parked();
    cx.simulate_input(" deep");
    // The words count although nobody finished the field.
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.apply_proposal(false, window, cx));
    cx.run_until_parked();
    let finding = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().children("a").find(|child| child.is_finding()).unwrap().markdown.clone());
    assert_eq!(finding, "Rabbits dig deep");
    // Enter ends the field, and the panel shows the new words.
    change(&mut agent, &canvas_view, "o2", json!([{ "op": "compact", "target": "a", "sources": ["d"], "text": "Moles" }]), cx);
    cx.run_until_parked();
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.edit_finding(window, cx));
    cx.run_until_parked();
    cx.simulate_input(" too");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.canvas.as_ref().unwrap().preview("o2").unwrap()[0].after, "Moles too"));
}

#[gpui::test]
fn the_question_that_is_being_answered_does_not_block_its_own_branch(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let mut agent = Agent::beside(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(canvas_view.index_of("b").unwrap(), None, "Bring this back and tidy", None, window, cx));
    let asked = canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.keys().next().unwrap().clone());
    canvas_view.update(cx, |canvas_view, cx| canvas_view.receive(&asked, crate::ai::Part::Text("I sug".into()), cx));
    cx.run_until_parked();
    let is_writing = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| matches!(canvas_view.cards[canvas_view.index_of(&asked).unwrap()].tail, card::Tail::Writing(_)));
    assert!(is_writing(cx));
    let moved = change(&mut agent, &canvas_view, "o1", json!([{ "op": "move", "id": "b", "dx": 7, "dy": 0, "scope": "branch" }]), cx);
    assert_eq!(moved["status"], "saved", "{moved}");
    assert!(is_writing(cx), "the card still shows that its answer is being written");
    let finding = change(&mut agent, &canvas_view, "o2", json!([{ "op": "compact", "target": "a", "sources": ["b"], "scope": "branch", "text": "Rabbits dig deep." }]), cx);
    assert_eq!(finding["status"], "needs_confirmation", "{finding}");
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.prepare_review();
        canvas_view.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
    assert!(is_writing(cx) && canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().children("a").any(|child| child.is_finding())));
    canvas_view.update(cx, |canvas_view, cx| {
        canvas_view.receive(&asked, crate::ai::Part::Text("gested it.".into()), cx);
        canvas_view.receive(&asked, crate::ai::Part::End(Ok("m".into())), cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&canvas_view, &asked, cx).unwrap(), "I suggested it.");
    let is_outdated = canvas_view.read_with(cx, |canvas_view, _| { let canvas = canvas_view.canvas.as_ref().unwrap(); canvas.is_outdated(&canvas.children("a").find(|child| child.is_finding()).unwrap().id) });
    assert!(!is_outdated);
}
