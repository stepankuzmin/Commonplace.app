//! What an agent changes in the open book, and how the person takes it back.

use super::{
    versions::{Agent, open_book, tree},
    *,
};

/// Changes the open book as an agent does, and returns what the agent hears.
fn change(agent: &mut Agent, canvas: &Entity<Canvas>, operation: &str, actions: Value, cx: &mut VisualTestContext) -> Value {
    let (book, revision) = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().map(|book| (book.id.clone(), book.revision())).unwrap());
    let sent = json!({ "book": book, "revision": revision, "operation_id": operation, "actions": actions });
    agent.call("change", json!({ "sent": sent, "by": "Claude Code" }), cx);
    agent.heard.try_iter().map(|said| said["value"].clone()).last().unwrap()
}

/// The canvas shows exactly what is in the document.
fn assert_shown(canvas: &Entity<Canvas>, cx: &mut VisualTestContext) {
    canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        assert_eq!(canvas.cards.len(), book.nodes.len());
        for card in &canvas.cards {
            let node = book.node(&card.id).unwrap();
            assert_eq!((card.x, card.y, card.is_collapsed, &card.parent, card.is_docked), (node.position.0 as f32, node.position.1 as f32, node.collapsed, &node.parent_id, node.is_docked()));
            assert_eq!(canvas.order.iter().filter(|shown| canvas.cards[**shown].id == card.id).count(), usize::from(!card.is_docked));
        }
    });
}

#[gpui::test]
fn the_window_shows_what_an_agent_changed_and_undo_takes_it_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let places = |cx: &mut VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes.values().map(|node| (node.id.clone(), node.position, node.collapsed, node.origin.clone())).collect::<Vec<_>>());
    let before = places(cx);
    let result = change(&mut agent, &canvas, "o1", json!([
        { "op": "add", "text": "Both dig.", "title": "Together", "alias": "t", "box": { "x": 100, "y": 900, "width": 300, "height": 200 } },
        { "op": "add", "kind": "note", "text": "Look here", "parent": "a", "dock": true, "quote": "rabbits" },
        { "op": "link", "source": "t", "target": "b" },
        { "op": "move", "id": "b", "dx": 40, "dy": 30, "scope": "branch" },
        { "op": "fold", "id": "d", "closed": true },
    ]), cx);
    assert_eq!(result["status"], "saved");
    assert_shown(&canvas, cx);
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.toasts.iter().any(|toast| toast.says("Claude Code added a card, added a note, added a connection, arranged a card, collapsed a card.")));
        let note = canvas.index_of(result["added"][1].as_str().unwrap()).unwrap();
        assert!(canvas.cards[note].anchor.is_some(), "the words of the note were found");
        assert!(canvas.saver.flush().is_none());
    });
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    assert_eq!(places(cx), before);
}

#[gpui::test]
fn a_card_has_the_size_that_an_agent_gives_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let frame = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| canvas.cards[canvas.index_of("c").unwrap()].frame());
    let before = frame(cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "resize", "id": "c", "width": 200, "height": 700 }]), cx);
    assert_eq!((frame(cx).w, frame(cx).h), (200., 700.));
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_eq!(frame(cx), before, "undo lets the text decide again");
}

#[gpui::test]
fn a_document_that_an_agent_added_gets_its_own_size_back(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "add", "text": "Both dig." }, { "op": "add", "kind": "note", "text": "Look here" }]), cx);
    for added in result["added"].as_array().unwrap() {
        canvas.update_in(cx, |canvas, window, cx| {
            let card = canvas.index_of(added.as_str().unwrap()).unwrap();
            let before = canvas.cards[card].frame();
            canvas.resize(card, (700., 700.), window);
            canvas.reset_size(card, window, cx);
            assert_eq!(canvas.cards[card].frame(), before);
        });
    }
}

#[gpui::test]
fn undo_keeps_a_card_while_the_person_renames_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "add", "text": "Both dig." }]), cx);
    let id = result["added"][0].as_str().unwrap();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.rename(canvas.index_of(id).unwrap(), window, cx);
        canvas.press_toast(window, cx);
        assert!(canvas.index_of(id).is_some());
        assert!(canvas.toasts.iter().any(|toast| toast.starts_with("Finish what you do")));
    });
}

#[gpui::test]
fn undo_says_when_the_person_has_gone_on(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.book.as_mut().unwrap().update("c", Update { position: Some((9., 9.)), ..Default::default() });
        canvas.press_toast(window, cx);
        assert!(canvas.toasts.iter().any(|toast| toast.starts_with("Card c has changed since.")));
        assert_eq!(canvas.book.as_ref().unwrap().nodes["c"].position, (9., 9.));
    });
}

#[gpui::test]
fn an_agent_does_not_touch_a_card_that_the_person_renames(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.rename(canvas.index_of("c").unwrap(), window, cx));
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5, "scope": "branch" }]), cx);
    assert_eq!(result["error"], "busy");
    assert_eq!(change(&mut agent, &canvas, "o2", json!([{ "op": "move", "id": "b", "dx": 5, "dy": 5 }]), cx)["status"], "saved");
}

#[gpui::test]
fn a_removed_branch_can_still_come_back_after_a_change(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.remove_branch(canvas.index_of("d").unwrap(), window, cx));
    change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "c", "dx": 5, "dy": 5 }]), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    assert!(canvas.read_with(cx, |canvas, _| canvas.index_of("d").is_some()));
}

fn said(canvas: &Entity<Canvas>, words: &str, cx: &VisualTestContext) -> bool {
    canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with(words)))
}

fn text(canvas: &Entity<Canvas>, id: &str, cx: &VisualTestContext) -> Option<String> {
    canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().node(id).map(|node| node.markdown.clone()))
}

#[gpui::test]
fn the_settings_close_while_a_suggested_change_is_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    // So narrow that both of them have the same place.
    cx.simulate_resize(gpui::size(px(700.), px(640.)));
    change(&mut agent, &canvas, "o1", json!([{ "op": "remove", "id": "c" }]), cx);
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
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "remove", "id": "c" }]), cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.toggle_menu(library::Menu::Share, window, cx));
    cx.run_until_parked();
    let (menu, panel) = (cx.debug_bounds("menu").expect("it is open"), cx.debug_bounds("review-panel").expect("the change is there"));
    let first = menu.origin + point(px(60.), px(20.));
    assert!(panel.contains(&first), "they have the same place: {menu:?} {panel:?}");
    cx.simulate_click(first, Modifiers::none());
    cx.run_until_parked();
    assert!(said(&canvas, "Copied", cx));
}

#[gpui::test]
fn the_person_decides_about_a_suggested_change(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    assert_eq!(cx.debug_bounds("review"), None);
    for (operation, id) in [("o1", "c"), ("o2", "d"), ("o3", "b")] {
        assert_eq!(change(&mut agent, &canvas, operation, json!([{ "op": "remove", "id": id }]), cx)["status"], "needs_confirmation");
    }
    cx.run_until_parked();
    assert!(text(&canvas, "c", cx).is_some() && cx.debug_bounds("review").is_some());
    canvas.update(cx, |canvas, cx| canvas.discard_proposal(cx));
    cx.run_until_parked();
    assert!(text(&canvas, "c", cx).is_some());
    canvas.update_in(cx, |canvas, window, cx| canvas.apply_proposal(false, window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    assert!(text(&canvas, "d", cx).is_none() && said(&canvas, "Claude Code removed a card.", cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.press_toast(window, cx));
    assert!(text(&canvas, "d", cx).is_some());
    // The last one waits in a book that is opened again.
    let saved = canvas.read_with(cx, |canvas, _| canvas.book.clone().unwrap());
    assert_eq!(saved.proposals().keys().collect::<Vec<_>>(), ["o3"]);
}

#[gpui::test]
fn a_change_that_does_not_fit_any_more_is_shown_again(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "edit", "id": "c", "text": "Moles dig too." }]), cx);
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.keep_answer("c", "My own words.", cx);
        canvas.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
    assert!(text(&canvas, "c", cx).unwrap() == "My own words." && said(&canvas, "The canvas has changed since.", cx));
    canvas.update_in(cx, |canvas, window, cx| canvas.apply_proposal(false, window, cx));
    assert_eq!(text(&canvas, "c", cx).unwrap(), "Moles dig too.");
    // What cannot happen at all can only be discarded.
    change(&mut agent, &canvas, "o2", json!([{ "op": "remove", "id": "c" }]), cx);
    canvas.update(cx, |canvas, _| drop(canvas.book.as_mut().unwrap().take(&["c".into()])));
    canvas.update_in(cx, |canvas, window, cx| canvas.apply_proposal(false, window, cx));
    cx.run_until_parked();
    canvas.update(cx, |canvas, cx| canvas.discard_proposal(cx));
    assert!(canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().proposals().is_empty()));
}

#[gpui::test]
fn an_agent_cannot_fill_the_branch_field_while_it_is_open(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.start_branch(canvas.index_of("c").unwrap(), window, cx));
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "draft", "id": "c", "field": "followup", "text": "How deep?" }]), cx);
    assert_eq!(result["error"], "busy");
}

#[gpui::test]
fn a_question_that_an_agent_drafted_stands_in_the_field_below_the_card(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    let result = change(&mut agent, &canvas, "o1", json!([{ "op": "draft", "id": "c", "field": "followup", "text": "How deep?" }]), cx);
    assert_eq!(result["status"], "saved");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.start_branch(canvas.index_of("c").unwrap(), window, cx);
        assert_eq!(canvas.writing_in().unwrap().read(cx).draft(cx), "How deep?");
    });
}

#[gpui::test]
fn a_branch_is_brought_back_into_the_card_above_and_folds(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "compact", "target": "a", "sources": ["b"], "scope": "branch", "text": "Rabbits dig **deep**." }]), cx);
    cx.run_until_parked();
    assert!(cx.debug_bounds("review").is_some() && text(&canvas, "b", cx).is_some());
    canvas.update_in(cx, |canvas, window, cx| canvas.apply_proposal(true, window, cx));
    cx.run_until_parked();
    assert_shown(&canvas, cx);
    let finding = canvas.read_with(cx, |canvas, _| {
        let book = canvas.book.as_ref().unwrap();
        assert!(book.nodes["b"].collapsed && book.nodes["c"].collapsed && !book.nodes["d"].collapsed);
        book.children("a").find(|child| child.is_finding()).unwrap().id.clone()
    });
    // The note names its sources, and each of them leads to its card.
    canvas.update_in(cx, |canvas, window, cx| canvas.open_note(canvas.index_of(&finding).unwrap(), true, false, window, cx));
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| {
        assert!(canvas.note.is_some());
        canvas.open_source("c", true, window, cx);
        assert!(canvas.note.is_none() && canvas.active.as_deref() == Some("c"));
        canvas.open_source("nothing", true, window, cx);
    });
    assert!(said(&canvas, "This card is not on the canvas any more.", cx));
}

/// Suggests something for the app as an agent does, and agrees to it as the person.
fn agree(agent: &mut Agent, canvas: &Entity<Canvas>, operation: &str, action: Value, cx: &mut VisualTestContext) {
    let book = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    agent.call("app", json!({ "sent": { "book": book, "operation_id": operation, "action": action }, "by": "Codex" }), cx);
    let said = agent.heard.try_iter().last().unwrap();
    assert_eq!(said["value"]["status"], "needs_confirmation", "{said}");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.prepare_review();
        canvas.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn the_app_asks_and_stops_for_an_agent_when_the_person_agrees(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    // The agent has another book, so the questions of this one go to the provider.
    let mut agent = Agent::beside(&canvas, cx);
    agree(&mut agent, &canvas, "o1", json!({ "op": "ask", "parent": "a", "question": "How deep?", "quote": "rabbits" }), cx);
    let asked = canvas.read_with(cx, |canvas, _| canvas.running.keys().cloned().collect::<Vec<_>>());
    let node = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().nodes[&asked[0]].clone());
    assert_eq!((asked.len(), &node.origin["question"], &node.origin["anchor"]["offset_start"]), (1, &json!("How deep?"), &json!(4)));
    agree(&mut agent, &canvas, "o2", json!({ "op": "stop", "id": asked[0] }), cx);
    assert!(canvas.read_with(cx, |canvas, _| canvas.running[&asked[0]].is_stopped()));
    canvas.update(cx, |canvas, cx| canvas.receive(&asked[0], crate::ai::Part::End(Err(crate::ai::Failure::new(crate::ai::Kind::Stopped, "Stopped."))), cx));
    agree(&mut agent, &canvas, "o3", json!({ "op": "retry", "id": asked[0] }), cx);
    assert!(canvas.read_with(cx, |canvas, _| canvas.running.contains_key(&asked[0])));
    for (operation, scope, count) in [("o4", "one", 2), ("o5", "siblings", 3)] {
        agree(&mut agent, &canvas, operation, json!({ "op": "regenerate", "id": "d", "scope": scope }), cx);
        if scope == "one" {
            assert_eq!(canvas.read_with(cx, |canvas, _| canvas.running.len()), count);
        } else {
            assert!(said(&canvas, "An answer here is still being written.", cx));
        }
    }
    // There is nothing to try again here.
    agree(&mut agent, &canvas, "o6", json!({ "op": "retry", "id": "c" }), cx);
    assert!(said(&canvas, "The app cannot do this with the document any more.", cx));
}

#[gpui::test]
fn the_app_asks_a_note_and_saves_to_a_new_file_for_an_agent(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::beside(&canvas, cx);
    let store = store_of(&canvas, cx);
    std::fs::create_dir_all(store.folder()).unwrap();
    agree(&mut agent, &canvas, "o1", json!({ "op": "reload" }), cx);
    assert!(said(&canvas, "This canvas has no file yet.", cx));
    let (path, other) = (store.folder().join("new.canvas"), store.folder().join("other.canvas"));
    std::fs::write(&other, "mine").unwrap();
    agree(&mut agent, &canvas, "o2", json!({ "op": "save_as", "path": other }), cx);
    assert!(std::fs::read_to_string(&other).unwrap() == "mine" && canvas.read_with(cx, |canvas, _| canvas.toasts.iter().any(|toast| toast.starts_with(&other.display().to_string()))));
    agree(&mut agent, &canvas, "o3", json!({ "op": "save_as", "path": path }), cx);
    assert!(std::fs::read_to_string(&path).unwrap().contains("All rabbits can dig."));
    agree(&mut agent, &canvas, "o4", json!({ "op": "reload" }), cx);
    agree(&mut agent, &canvas, "o5", json!({ "op": "convert_note", "id": "n", "question": "How do they dig?" }), cx);
    canvas.read_with(cx, |canvas, _| {
        assert!(canvas.running.contains_key("n") && !canvas.book.as_ref().unwrap().nodes["n"].is_note());
        canvas.saver.flush();
    });
    agree(&mut agent, &canvas, "o6", json!({ "op": "pdf", "id": "a", "do": "convert" }), cx);
    agree(&mut agent, &canvas, "o7", json!({ "op": "pdf", "id": "a", "do": "stop" }), cx);
    agree(&mut agent, &canvas, "o8", json!({ "op": "allow_pictures", "id": "a" }), cx);
    assert_eq!(text(&canvas, "a", cx).unwrap(), "All rabbits can dig.");
    canvas.read_with(cx, |canvas, _| drop(canvas.saver.flush()));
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
fn the_model_of_an_answer_works_on_the_open_book_and_on_those_it_was_given(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (canvas, cx) = open_book(tree(), cx);
    let store = store_of(&canvas, cx);
    let other = Book::new("Moles", "Moles dig deeper.", None);
    store.save(&other, &other.updated_at).unwrap();
    let own = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().id.clone());
    let tools = |cx: &mut VisualTestContext| canvas.update(cx, |canvas, cx| canvas.tools_for_answer("The model", false, cx).unwrap());
    let (before, _calls) = tools(cx);
    let read = as_model(&before, "read", json!({ "book": own }), cx);
    let add = json!({ "book": own, "revision": read["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "Both dig." }, { "op": "move", "id": "c", "dx": 5, "dy": 5 }] });
    assert_eq!(as_model(&before, "change", add, cx)["status"], "saved");
    assert_shown(&canvas, cx);
    assert!(said(&canvas, "The model added a card, arranged a card.", cx));
    assert_eq!(as_model(&before, "read", json!({ "book": other.id }), cx)["error"], "forbidden");
    assert!(!before.list.iter().any(|tool| tool["name"] == "web_page"));
    assert_eq!(as_model(&before, "web_page", json!({ "url": "https://example.com" }), cx)["error"], "invalid_action", "nobody turned the web on");

    canvas.update(cx, |canvas, cx| {
        canvas.give_book(&other.id, "Moles", cx);
        canvas.toggle_web(cx);
    });
    cx.run_until_parked();
    let (after, _calls) = tools(cx);
    assert_eq!(as_model(&after, "search", json!({ "book": other.id, "query": "deeper" }), cx)["total"], 1);
    assert_eq!(as_model(&after, "library", json!({}), cx)["total"], 2);
    assert!(after.web && after.list.iter().any(|tool| tool["name"] == "web_page"));
    canvas.update(cx, |canvas, cx| {
        canvas.give_book(&other.id, "Moles", cx);
        canvas.toggle_web(cx);
    });
    let (last, _calls) = tools(cx);
    assert!(!last.web);
    assert_eq!(as_model(&last, "read", json!({ "book": other.id }), cx)["error"], "forbidden");
    canvas.read_with(cx, |canvas, _| drop(canvas.saver.flush()));
    std::fs::remove_dir_all(store.folder()).ok();
}

#[gpui::test]
fn the_menu_shows_what_the_model_may_use(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    canvas.update(cx, |canvas, cx| canvas.toggle_web(cx));
    cx.run_until_parked();
    let button = cx.debug_bounds("reach").unwrap();
    cx.simulate_click(button.center(), Default::default());
    cx.run_until_parked();
    assert!(canvas.read_with(cx, |canvas, _| canvas.menu.is_some()));
    cx.simulate_click(button.center(), Default::default());
    assert!(canvas.read_with(cx, |canvas, _| canvas.menu.is_none()));
}

#[gpui::test]
fn the_person_changes_the_words_of_a_finding_before_applying_it(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::open(&canvas, cx);
    change(&mut agent, &canvas, "o1", json!([{ "op": "compact", "target": "a", "sources": ["b"], "text": "Rabbits dig" }]), cx);
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.edit_finding(window, cx));
    cx.run_until_parked();
    cx.simulate_input(" deep");
    // The words count although nobody finished the field.
    canvas.update_in(cx, |canvas, window, cx| canvas.apply_proposal(false, window, cx));
    cx.run_until_parked();
    let finding = canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().children("a").find(|child| child.is_finding()).unwrap().markdown.clone());
    assert_eq!(finding, "Rabbits dig deep");
    // Enter ends the field, and the panel shows the new words.
    change(&mut agent, &canvas, "o2", json!([{ "op": "compact", "target": "a", "sources": ["d"], "text": "Moles" }]), cx);
    cx.run_until_parked();
    canvas.update_in(cx, |canvas, window, cx| canvas.edit_finding(window, cx));
    cx.run_until_parked();
    cx.simulate_input(" too");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    canvas.read_with(cx, |canvas, _| assert_eq!(canvas.book.as_ref().unwrap().preview("o2").unwrap()[0].after, "Moles too"));
}

#[gpui::test]
fn the_question_that_is_being_answered_does_not_block_its_own_branch(cx: &mut TestAppContext) {
    let (canvas, cx) = open_book(tree(), cx);
    let mut agent = Agent::beside(&canvas, cx);
    canvas.update_in(cx, |canvas, window, cx| canvas.ask(canvas.index_of("b").unwrap(), None, "Bring this back and tidy", None, window, cx));
    let asked = canvas.read_with(cx, |canvas, _| canvas.running.keys().next().unwrap().clone());
    canvas.update(cx, |canvas, cx| canvas.receive(&asked, crate::ai::Part::Text("I sug".into()), cx));
    cx.run_until_parked();
    let is_writing = |cx: &VisualTestContext| canvas.read_with(cx, |canvas, _| matches!(canvas.cards[canvas.index_of(&asked).unwrap()].tail, card::Tail::Writing(_)));
    assert!(is_writing(cx));
    let moved = change(&mut agent, &canvas, "o1", json!([{ "op": "move", "id": "b", "dx": 7, "dy": 0, "scope": "branch" }]), cx);
    assert_eq!(moved["status"], "saved", "{moved}");
    assert!(is_writing(cx), "the card still shows that its answer is being written");
    let finding = change(&mut agent, &canvas, "o2", json!([{ "op": "compact", "target": "a", "sources": ["b"], "scope": "branch", "text": "Rabbits dig deep." }]), cx);
    assert_eq!(finding["status"], "needs_confirmation", "{finding}");
    canvas.update_in(cx, |canvas, window, cx| {
        canvas.prepare_review();
        canvas.apply_proposal(false, window, cx);
    });
    cx.run_until_parked();
    assert!(is_writing(cx) && canvas.read_with(cx, |canvas, _| canvas.book.as_ref().unwrap().children("a").any(|child| child.is_finding())));
    canvas.update(cx, |canvas, cx| {
        canvas.receive(&asked, crate::ai::Part::Text("gested it.".into()), cx);
        canvas.receive(&asked, crate::ai::Part::End(Ok("m".into())), cx);
    });
    cx.run_until_parked();
    assert_eq!(text(&canvas, &asked, cx).unwrap(), "I suggested it.");
    let is_outdated = canvas.read_with(cx, |canvas, _| { let book = canvas.book.as_ref().unwrap(); book.is_outdated(&book.children("a").find(|child| child.is_finding()).unwrap().id) });
    assert!(!is_outdated);
}
