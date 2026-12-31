//! What an agent changes in the open canvas, and how the person takes it back.

use super::{
    versions::{Agent, open_canvas, tree},
    *,
};
use crate::{settings::Choice, text::layout::Allow};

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
fn a_deleted_card_that_an_agent_had_changed_leaves_nothing_behind(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut canvas = tree();
    let write = |canvas: &mut Canvas, id: &str, text: &str| std::sync::Arc::make_mut(canvas.documents.get_mut(id).unwrap()).markdown = text.into();
    write(&mut canvas, "d", "My salary. ![](asset:old.png)");
    write(&mut canvas, "c", "Stays. ![](asset:both.png)");
    let id = canvas.id.clone();
    let (canvas_view, cx) = open_canvas(canvas, cx);
    let store = store_of(&canvas_view, cx);
    ["old.png", "new.png", "both.png"].iter().for_each(|name| store.put_asset(&id, name, b"x").unwrap());
    let mut agent = Agent::beside(&canvas_view, cx);
    change(&mut agent, &canvas_view, "o1", json!([{ "op": "move", "id": "d", "dx": 5, "dy": 5 }, { "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas_view.update(cx, |canvas_view, _| write(canvas_view.canvas.as_mut().unwrap(), "d", "My new salary. ![](asset:new.png) ![](asset:both.png)"));
    change(&mut agent, &canvas_view, "o2", json!([{ "op": "move", "id": "d", "dx": 5, "dy": 5 }]), cx);
    assert_eq!(change(&mut agent, &canvas_view, "o3", json!([{ "op": "edit", "id": "d", "text": "My salary, better." }]), cx)["status"], "needs_confirmation");
    let saved = |cx: &mut VisualTestContext| {
        canvas_view.update(cx, |canvas_view, _| (canvas_view.save(), drop(canvas_view.saver.flush())));
        let canvas = store.load(&id).unwrap().unwrap();
        crate::book::state::write(&canvas, &canvas.updated_at).to_string()
    };
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of("d").unwrap(), window, cx));
    assert!(saved(cx).contains("salary"), "it can still come back");
    cx.executor().advance_clock(Duration::from_secs(7));
    cx.run_until_parked();
    let file = saved(cx);
    assert!(!file.contains("salary") && file.contains("Stays."), "{file}");
    assert_eq!(store.files(&id).unwrap().keys().collect::<Vec<_>>(), ["both.png"]);
    drop(canvas_view.read_with(cx, |canvas_view, _| canvas_view.saver.flush()));
    std::fs::remove_dir_all(store.folder()).ok();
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
    assert!(canvas_view.read_with(cx, |canvas_view, _| !canvas_view.running.contains_key(&asked[0])));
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

#[gpui::test]
fn a_change_that_loads_web_images_names_their_sites(cx: &mut TestAppContext) {
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, cx| {
        let canvas = canvas_view.canvas.as_mut().unwrap();
        canvas.edit_text("a", "![](https://a.example/1.png) ![](https://b.example/2.png)", "2");
        canvas_view.sync_cards(&["a".into()], cx);
        let canvas = canvas_view.canvas.as_mut().unwrap();
        for (operation, action) in [("load", json!({ "op": "allow_pictures", "id": "a" })), ("stop", json!({ "op": "stop", "id": "a" }))] {
            canvas.propose_for_app(&json!({ "canvas": canvas.id, "operation_id": operation, "action": action }), "Codex").unwrap();
        }
        assert_eq!(canvas_view.sites_to_load("load").as_deref(), Some("a.example and b.example"));
        assert_eq!(canvas_view.sites_to_load("stop"), None);
    });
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
fn the_model_of_an_answer_works_only_on_the_canvas_of_its_window(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas_view, cx);
    let other = Canvas::new("Moles", "Moles dig deeper.", None);
    store.save(&other, &other.updated_at).unwrap();
    let own = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().id.clone());
    let (tools, _calls) = canvas_view.update(cx, |canvas_view, cx| canvas_view.tools_for_answer("b", Choice::OpenRouter, cx).unwrap());
    let read = as_model(&tools, "read", json!({ "canvas": own }), cx);
    let add = json!({ "canvas": own, "revision": read["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "Both dig." }, { "op": "move", "id": "c", "dx": 5, "dy": 5 }] });
    assert_eq!(as_model(&tools, "change", add, cx)["status"], "saved");
    assert_shown(&canvas_view, cx);
    assert!(said(&canvas_view, "The model added a card, arranged a card.", cx));
    assert_eq!(as_model(&tools, "read", json!({ "canvas": other.id }), cx)["error"], "forbidden");
    assert_eq!(as_model(&tools, "search", json!({ "canvas": other.id, "query": "deeper" }), cx)["error"], "forbidden");
    assert_eq!(as_model(&tools, "library", json!({}), cx)["error"], "invalid_action", "it does not learn which canvases there are");
    canvas_view.read_with(cx, |canvas_view, _| drop(canvas_view.saver.flush()));
    std::fs::remove_dir_all(store.folder()).ok();
}

/// An answer that wants to read a page, on a thread of its own as in the app.
struct Reading {
    id: String,
    _calls: gpui::Task<()>,
    result: std::thread::JoinHandle<Value>,
}

impl Reading {
    fn start(canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Reading {
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(canvas_view.index_of("b").unwrap(), None, "What is new?", None, window, cx));
        let known = canvas_view.read_with(cx, |canvas_view, _| canvas_view.canvas.as_ref().unwrap().documents.keys().next_back().unwrap().clone());
        Reading::go_on(known, canvas_view, cx)
    }

    /// The model wants the page only now, after the answer has begun.
    fn go_on(known: String, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Reading {
        let (tools, calls) = canvas_view.update(cx, |canvas_view, cx| canvas_view.tools_for_answer(&known, Choice::OpenRouter, cx).unwrap());
        assert!(tools.list.iter().any(|tool| tool["name"] == "web_page"), "the model knows from the start that there is a way to the web");
        let run = tools.run.clone();
        // This address leads into the local network, so nothing is ever loaded.
        let result = std::thread::spawn(move || run("web_page", &json!({ "url": "http://127.0.0.1/secret" })));
        Reading { id: known, _calls: calls, result }
    }

    fn wish(&self, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) -> Option<String> {
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| canvas_view.cards[canvas_view.index_of(&self.id).unwrap()].parsed.wish.clone())
    }

    fn wait_for_wish(&self, canvas_view: &Entity<CanvasView>, cx: &mut VisualTestContext) {
        for _ in 0..2000 {
            if self.wish(canvas_view, cx).is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the card asks nothing");
    }

    fn error(self, cx: &mut VisualTestContext) -> Value {
        while !self.result.is_finished() {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(1));
        }
        self.result.join().unwrap()["error"].clone()
    }
}

/// Clicks a button in the bar of a card.
fn press(canvas_view: &Entity<CanvasView>, id: &str, allow: Allow, cx: &mut VisualTestContext) {
    let place = canvas_view.update(cx, |canvas_view, cx| {
        let card = canvas_view.index_of(id).unwrap();
        canvas_view.dive_to(card, true, cx);
        canvas_view.allow_button(card, allow).unwrap().center()
    });
    cx.run_until_parked();
    let place = canvas_view.read_with(cx, |canvas_view, _| canvas_view.allow_button(canvas_view.index_of(id).unwrap(), allow)).map_or(place, |area| area.center());
    cx.simulate_mouse_move(place, None, Default::default());
    cx.simulate_click(place, Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn an_answer_asks_on_its_card_before_it_uses_the_web(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let tail = |id: &str, cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| matches!(canvas_view.cards[canvas_view.index_of(id).unwrap()].tail, card::Tail::Waiting(_)));
    // The address is refused only after the person has said yes.
    for (allow, error) in [(Allow::Search, "missing_source"), (Allow::NoSearch, "forbidden")] {
        let reading = Reading::start(&canvas_view, cx);
        reading.wait_for_wish(&canvas_view, cx);
        assert_eq!(reading.wish(&canvas_view, cx).unwrap(), "Use the web to read http://127.0.0.1/secret");
        assert!(tail(&reading.id, cx));
        press(&canvas_view, &reading.id, allow, cx);
        assert_eq!(reading.wish(&canvas_view, cx), None, "the bar is gone");
        assert!(!tail(&reading.id, cx));
        assert_eq!(reading.error(cx), error);
    }
    // A stopped answer asks nothing any more.
    let reading = Reading::start(&canvas_view, cx);
    reading.wait_for_wish(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&reading.id, cx));
    assert_eq!(reading.wish(&canvas_view, cx), None);
    assert_eq!(reading.error(cx), "forbidden");
}

#[gpui::test]
fn a_card_asks_nothing_after_its_answer_has_failed_or_gone_to_an_agent(cx: &mut TestAppContext) {
    use crate::ai::{Failure, Kind, Part};
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let reading = Reading::start(&canvas_view, cx);
    reading.wait_for_wish(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.receive(&reading.id, Part::End(Err(Failure::new(Kind::Provider, "No."))), cx));
    assert_eq!(reading.wish(&canvas_view, cx), None, "the answer has failed");
    assert_eq!(reading.error(cx), "forbidden");

    let reading = Reading::start(&canvas_view, cx);
    reading.wait_for_wish(&canvas_view, cx);
    let _agent = Agent::open(&canvas_view, cx);
    assert_eq!(reading.wish(&canvas_view, cx), None, "the agent answers now");
    assert_eq!(reading.error(cx), "forbidden");
}

#[gpui::test]
fn an_answer_that_asks_while_its_card_is_removed_asks_when_the_card_is_back(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let remove = |id: &str, cx: &mut VisualTestContext| canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of(id).unwrap(), window, cx));
    let undo = |cx: &mut VisualTestContext| canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    let reading = Reading::start(&canvas_view, cx);
    remove(&reading.id, cx);
    let waits = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.removal.as_ref().unwrap().running[&reading.id].waits.is_some());
    for _ in 0..2000 {
        cx.run_until_parked();
        if waits(cx) || reading.result.is_finished() {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!reading.result.is_finished(), "nobody has said no");
    undo(cx);
    assert!(reading.wish(&canvas_view, cx).is_some());
    canvas_view.read_with(cx, |canvas_view, _| assert!(matches!(canvas_view.cards[canvas_view.index_of(&reading.id).unwrap()].tail, card::Tail::Waiting(_))));
    // What the person allows in the meantime counts for this one too.
    remove(&reading.id, cx);
    cx.update(|_, cx| crate::settings::access::set(crate::settings::access::Kind::Search, true, cx));
    undo(cx);
    assert_eq!(reading.wish(&canvas_view, cx), None);
    assert_eq!(reading.error(cx), "missing_source");
}

#[gpui::test]
fn a_message_about_the_web_leaves_a_removed_branch_its_undo(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    canvas_view.update(cx, |canvas_view, _| canvas_view.camera.scale = 0.2);
    let reading = Reading::start(&canvas_view, cx);
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of("d").unwrap(), window, cx));
    reading.wait_for_wish(&canvas_view, cx);
    assert!(said(&canvas_view, "An answer asks to use the web.", cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
    assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.index_of("d").is_some()), "the button still brings the branch back");
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&reading.id, cx));
    assert_eq!(reading.error(cx), "forbidden");
}

#[gpui::test]
fn the_message_about_the_web_comes_when_a_removal_ends(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    // The branch with the answer comes back, or another branch comes back or is gone for good.
    for (is_own, comes_back) in [(true, true), (false, true), (false, false)] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        canvas_view.update(cx, |canvas_view, _| canvas_view.camera.scale = 0.2);
        let reading = Reading::start(&canvas_view, cx);
        let removed = if is_own { reading.id.clone() } else { "d".into() };
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.remove_branch(canvas_view.index_of(&removed).unwrap(), window, cx));
        let waits = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| {
            let running = canvas_view.running.get(&reading.id).or(canvas_view.removal.as_ref().unwrap().running.get(&reading.id));
            running.unwrap().waits.is_some()
        });
        for _ in 0..2000 {
            cx.run_until_parked();
            if waits(cx) {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(waits(cx));
        if comes_back {
            canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
        } else {
            cx.executor().advance_clock(Duration::from_secs(7));
        }
        cx.run_until_parked();
        assert!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.removal.is_none() && canvas_view.index_of(&removed).is_some() == comes_back));
        assert!(said(&canvas_view, "An answer asks to use the web.", cx), "own: {is_own}, back: {comes_back}");
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.press_toast(window, cx));
        assert_eq!(canvas_view.read_with(cx, |canvas_view, _| canvas_view.selected_card.clone()).as_ref(), Some(&reading.id));
        canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&reading.id, cx));
        assert_eq!(reading.error(cx), "forbidden");
    }
}

#[gpui::test]
fn the_message_about_the_web_leads_to_the_buttons_themselves(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for place in ["in sight", "collapsed", "scrolled", "scrolled in the reader", "below a long question", "below a long question in the reader", "at the lower edge"] {
        let (canvas_view, cx) = open_canvas(tree(), cx);
        let question = "What is new? ".repeat(if place.contains("long question") { 600 } else { 1 });
        canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.ask(canvas_view.index_of("b").unwrap(), None, &question, None, window, cx));
        let id = canvas_view.read_with(cx, |canvas_view, _| canvas_view.running.keys().next().unwrap().clone());
        canvas_view.update(cx, |canvas_view, cx| canvas_view.receive(&id, crate::ai::Part::Text("One more sentence. ".repeat(600)), cx));
        cx.run_until_parked();
        canvas_view.update_in(cx, |canvas_view, window, cx| {
            let card = canvas_view.index_of(&id).unwrap();
            canvas_view.dive_to(card, true, cx);
            match place {
                "collapsed" => canvas_view.collapse(card, crate::canvas::fold::Scope::Card, cx),
                "scrolled" => assert!(canvas_view.cards[card].scroll_by(900.)),
                "scrolled in the reader" => {
                    canvas_view.open_in_reader(&id, window, cx);
                    canvas_view.reader.flight = None;
                    let pane = canvas_view.reader.index_of(&id).unwrap();
                    canvas_view.scroll_pane(pane, 900., cx);
                }
                "below a long question in the reader" => {
                    canvas_view.open_in_reader(&id, window, cx);
                    canvas_view.reader.flight = None;
                    let pane = canvas_view.reader.index_of(&id).unwrap();
                    canvas_view.reader.panes[pane].is_strip_open = true;
                }
                // The bar would begin in the window, and its buttons would be below it.
                "at the lower edge" => canvas_view.camera.y += f32::from(canvas_view.area.bottom() - canvas_view.text_view(card).origin.y) - 10.,
                _ => {}
            }
        });
        cx.run_until_parked();
        let reading = Reading::go_on(id, &canvas_view, cx);
        reading.wait_for_wish(&canvas_view, cx);
        assert_eq!(said(&canvas_view, "An answer asks to use the web.", cx), place != "in sight", "{place}");
        let button = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            canvas_view.read_with(cx, |canvas_view, _| canvas_view.allow_button(canvas_view.index_of(&reading.id).unwrap(), Allow::Search).is_some_and(|button| canvas_view.area.contains(&button.center())))
        };
        assert_eq!(button(cx), place == "in sight", "{place}");
        if place != "in sight" {
            canvas_view.update_in(cx, |canvas_view, window, cx| {
                canvas_view.press_toast(window, cx);
                if let Some((_, to, _)) = canvas_view.glide.take() {
                    canvas_view.camera = to;
                }
            });
        }
        assert!(button(cx), "{place}");
        canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&reading.id, cx));
        assert_eq!(reading.error(cx), "forbidden");
    }
}

#[gpui::test]
fn the_web_that_is_allowed_until_the_person_quits_needs_no_question(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    // Two answers wait, and one yes is enough for both.
    let (first, second) = (Reading::start(&canvas_view, cx), Reading::start(&canvas_view, cx));
    first.wait_for_wish(&canvas_view, cx);
    second.wait_for_wish(&canvas_view, cx);
    press(&canvas_view, &first.id, Allow::AllSearch, cx);
    assert_eq!((first.error(cx), second.error(cx)), (json!("missing_source"), json!("missing_source")));
    assert_eq!(Reading::start(&canvas_view, cx).error(cx), "missing_source", "nobody is asked");
    // The palette says what it will do, and takes it back.
    let commands = |cx: &mut VisualTestContext| {
        cx.simulate_keystrokes("cmd-shift-p");
        cx.simulate_input("web");
        cx.run_until_parked();
        canvas_view.read_with(cx, |canvas_view, _| canvas_view.found_commands())
    };
    assert_eq!(commands(cx), ["Ask Before Web Search", "Allow Web Images Until I Quit"]);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(commands(cx), ["Allow Web Search Until I Quit", "Allow Web Images Until I Quit"]);
    cx.simulate_keystrokes("escape");
    let asked = Reading::start(&canvas_view, cx);
    asked.wait_for_wish(&canvas_view, cx);
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&asked.id, cx));
    assert_eq!(asked.error(cx), "forbidden");
}

#[gpui::test]
fn a_message_leads_to_an_answer_that_waits_where_nobody_sees_it(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas_view, cx) = open_canvas(tree(), cx);
    let has_message = |cx: &VisualTestContext| canvas_view.read_with(cx, |canvas_view, _| canvas_view.toasts.iter().any(|toast| toast.says("An answer asks to use the web.")));
    canvas_view.update(cx, |canvas_view, _| canvas_view.camera.scale = 0.2);
    let reading = Reading::start(&canvas_view, cx);
    reading.wait_for_wish(&canvas_view, cx);
    assert!(has_message(cx));
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        canvas_view.press_toast(window, cx);
        canvas_view.glide = None;
    });
    canvas_view.read_with(cx, |canvas_view, _| assert_eq!(canvas_view.selected_card.as_ref(), Some(&reading.id)));
    canvas_view.update(cx, |canvas_view, cx| canvas_view.stop(&reading.id, cx));
    assert_eq!(reading.error(cx), "forbidden");
}

#[gpui::test]
fn the_model_of_an_answer_uses_the_servers_that_the_person_added(cx: &mut TestAppContext) {
    use crate::{ai::{Stop, tests::service::service}, settings::servers};
    cx.executor().allow_parking();
    let (canvas, cx) = open_canvas(tree(), cx);
    let store = store_of(&canvas, cx);
    let (address, state) = service(false);
    servers::add(&store, &address, &Stop::default(), |_| panic!("nobody has to sign in")).unwrap();
    let (tools, _calls) = canvas.update(cx, |canvas, cx| canvas.tools_for_answer("b", Choice::OpenRouter, cx).unwrap());
    assert!(["read", "paper_search_search"].iter().all(|name| tools.list.iter().any(|tool| tool["name"] == *name)));
    assert_eq!(as_model(&tools, "paper_search_search", json!({ "query": "deltas" }), cx), json!({ "text": "Two papers." }));
    assert_eq!(state.lock().unwrap().calls.len(), 1);
    std::fs::remove_dir_all(store.folder()).ok();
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

#[gpui::test]
fn merge_cards_and_undo(cx: &mut TestAppContext) {
    let (view, cx) = open_canvas(tree(), cx);
    for (id, label, gone) in [("b", "Merge branch into parent", vec!["b", "c"]), ("a", "Merge children into this card", vec!["b", "c", "d", "n"])] {
        let before = view.read_with(cx, |view, _| view.canvas.as_ref().unwrap().documents.clone());
        view.update_in(cx, |view, window, cx| {
            view.toggle_card_menu(view.index_of(id).unwrap(), window, cx);
            view.choose_in_menu(label, window, cx);
        });
        cx.run_until_parked();
        assert_shown(&view, cx);
        view.read_with(cx, |view, _| {
            let canvas = view.canvas.as_ref().unwrap();
            assert_eq!(canvas.documents["a"].markdown, "Combined words.");
            assert_eq!(canvas.documents.len(), before.len() - gone.len());
            assert!(gone.iter().all(|id| canvas.document(id).is_none()));
        });
        view.update_in(cx, |view, window, cx| view.press_toast(window, cx));
        cx.run_until_parked();
        assert_shown(&view, cx);
        view.read_with(cx, |view, _| assert_eq!(view.canvas.as_ref().unwrap().documents, before));
    }
}
