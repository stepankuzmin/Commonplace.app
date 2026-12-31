use super::*;
use crate::book::{Ask, state, read};

/// A plan of a person with two bids, and a note on one of them.
fn plan() -> Canvas {
    let mut canvas = Canvas::new("Plan", "Choose a bid.", None);
    let root = canvas.root_id.clone();
    let card = |id: &str, parent: &str, y: f64| New { id: id.into(), parent_id: Some(parent.into()), title: Some(id.into()), markdown: format!("The {id} bid is 18."), position: (600., y), size: Some((420., 200.)), ..Default::default() };
    canvas.create(card("east", &root, 0.), "1").unwrap();
    canvas.create(card("west", &root, 300.), "2").unwrap();
    canvas.create(card("freight", "east", 0.), "3").unwrap();
    canvas.update("freight", Update { position: Some((1100., 0.)), ..Default::default() });
    canvas
}

fn call(canvas: &Canvas, operation: &str, actions: Value) -> Value {
    json!({ "canvas": canvas.id, "revision": canvas.revision(), "operation_id": operation, "actions": actions })
}

fn run(canvas: &mut Canvas, operation: &str, actions: Value) -> Result<Value, Refusal> {
    let args = call(canvas, operation, actions);
    assert_eq!(crate::book::tools::check("change", &args), Some(Ok(())), "the arguments fit the schema");
    change(canvas, &args, "Claude Code", "now")
}

fn reopen(canvas: &Canvas) -> Canvas {
    state::read(state::write(canvas, &canvas.updated_at)).unwrap()
}

#[test]
fn cards_and_their_connection_come_together() {
    let mut canvas = plan();
    let result = run(&mut canvas, "o1", json!([
        { "op": "add", "text": "East is cheaper.", "title": "Answer", "alias": "a", "box": { "x": 0, "y": 900, "width": 400, "height": 200 } },
        { "op": "add", "text": "If freight is below 7.", "kind": "note", "parent": "a", "dock": true },
        { "op": "link", "source": "a", "target": "west", "label": "compares" },
    ])).unwrap();
    let id = result["aliases"]["a"].as_str().unwrap();
    assert_eq!((result["status"].as_str(), result["added"].as_array().unwrap().len()), (Some("saved"), 2));
    assert_eq!((canvas.documents[id].markdown.as_str(), canvas.documents[id].position), ("East is cheaper.", (0., 900.)));
    assert_eq!(result["revision"], canvas.revision());
    let again = reopen(&canvas);
    let link = again.references().next().unwrap();
    assert_eq!((&link["fromNode"], &link["toNode"], &link["label"]), (&json!(id), &json!("west"), &json!("compares")));
    assert_eq!(again.documents["west"].parent_id, canvas.documents["west"].parent_id);
    assert_eq!(canvas.state.log.find("o1").unwrap().words, "added a card, added a note, added a connection");
}

#[test]
fn a_connection_never_makes_a_parent() {
    let mut canvas = plan();
    let root = canvas.root_id.clone();
    let free = run(&mut canvas, "o1", json!([{ "op": "add", "text": "Free" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    run(&mut canvas, "o2", json!([{ "op": "link", "source": "west", "target": free }, { "op": "link", "source": root, "target": "east" }, { "op": "link", "source": "freight", "target": root }])).unwrap();
    for canvas in [&canvas, &reopen(&canvas)] {
        assert_eq!(canvas.documents[&free].parent_id, None);
        assert_eq!(canvas.documents["east"].parent_id.as_ref(), Some(&root));
        assert_eq!(canvas.references().count(), 3);
    }
}

#[test]
fn a_bad_action_leaves_the_canvas_as_it_was() {
    let mut canvas = plan();
    let before = canvas.clone();
    let refusal = run(&mut canvas, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 5 }, { "op": "collapse", "id": "north", "closed": true }])).unwrap_err();
    assert_eq!((refusal.code, refusal.message.as_str()), ("missing_source", "actions[1]: The canvas has no card north. Nothing was changed."));
    assert_eq!(canvas, before);
}

#[test]
fn a_repeated_call_changes_nothing_twice_also_after_reopening() {
    let mut canvas = plan();
    let args = call(&canvas, "o1", json!([{ "op": "add", "text": "Once" }]));
    let first = change(&mut canvas, &args, "Claude Code", "now").unwrap();
    let mut again = reopen(&canvas);
    let second = change(&mut again, &args, "Claude Code", "later").unwrap();
    assert_eq!((&second["duplicate"], &second["added"]), (&json!(true), &first["added"]));
    assert_eq!(again.documents.values().filter(|document| document.markdown == "Once").count(), 1);
    assert_eq!(run(&mut again, "o1", json!([{ "op": "add", "text": "Other" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn an_agent_rewrites_only_its_own_words() {
    let mut canvas = plan();
    let waits = |canvas: &Canvas, by: &str, action: Value| change(&mut canvas.clone(), &call(canvas, "w", json!([action])), by, "now").unwrap()["status"] == "needs_confirmation";
    assert!(waits(&canvas, "Claude Code", json!({ "op": "edit", "id": "east", "text": "x" })));
    assert!(waits(&canvas, "Claude Code", json!({ "op": "rename", "id": "east", "title": "x" })));
    let id = run(&mut canvas, "o2", json!([{ "op": "add", "text": "Draft", "title": "Mine" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    let mut canvas = reopen(&canvas);
    run(&mut canvas, "o3", json!([{ "op": "edit", "id": id, "text": "Better" }, { "op": "rename", "id": id, "title": "Still mine" }])).unwrap();
    run(&mut canvas, "o4", json!([{ "op": "edit", "id": id, "text": "Best" }])).unwrap();
    assert_eq!((canvas.documents[&id].markdown.as_str(), canvas.documents[&id].title.as_str()), ("Best", "Still mine"));
    // The person gives it another title. The text still belongs to the agent, and the title does not.
    canvas.update(&id, Update { title: Some("Ours".into()), ..Default::default() });
    let rename = json!({ "op": "rename", "id": id, "title": "x" });
    assert!(waits(&canvas, "Claude Code", rename.clone()));
    run(&mut canvas, "o6", json!([{ "op": "edit", "id": id, "text": "Best again" }])).unwrap();
    assert!(waits(&canvas, "Claude Code", rename), "an edit does not take the title over");
    let edit = json!({ "op": "edit", "id": id, "text": "x" });
    assert!(!waits(&canvas, "Claude Code", edit.clone()) && waits(&canvas, "Codex", edit.clone()));
    // A file from elsewhere cannot say who wrote what.
    let canvas = state::Saved::from_file(state::write(&canvas, &canvas.updated_at)).open().unwrap();
    assert!(waits(&canvas, "Claude Code", edit));
}

#[test]
fn an_agents_answer_keeps_its_versions() {
    let mut canvas = plan();
    canvas.ask(Ask { document_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    assert_eq!(run(&mut canvas, "o1", json!([{ "op": "edit", "id": "why", "text": "x" }])).unwrap_err().code, "busy");
    canvas.answer("why", None, Some("Because."), None);
    mark(canvas.document_mut("why").unwrap(), "Claude Code");
    run(&mut canvas, "o2", json!([{ "op": "edit", "id": "why", "text": "Because of freight." }])).unwrap();
    assert_eq!(canvas.versions("why").iter().map(|document| document.markdown.as_str()).collect::<Vec<_>>(), ["Because.", "Because of freight."]);
}

#[test]
fn a_branch_moves_collapses_and_gets_in_order() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "move", "id": "east", "dx": 10, "dy": 1000, "scope": "branch" }, { "op": "resize", "id": "west", "width": 300, "height": 160 }])).unwrap();
    assert_eq!((canvas.documents["east"].position, canvas.documents["freight"].position, canvas.documents["west"].size), ((610., 1000.), (1110., 1000.), Some((300., 160.))));
    assert!(canvas.documents["west"].has_fixed_height() && !canvas.documents["east"].has_fixed_height());
    run(&mut canvas, "o2", json!([{ "op": "collapse", "id": "east", "closed": true, "scope": "branch" }])).unwrap();
    assert!(canvas.documents["east"].collapsed && canvas.documents["freight"].collapsed && canvas.documents["freight"].position != (1110., 1000.));
    run(&mut canvas, "o3", json!([{ "op": "move", "id": "east", "dx": 100, "dy": 0, "scope": "branch" }, { "op": "collapse", "id": "east", "closed": false, "scope": "branch" }])).unwrap();
    assert_eq!(canvas.documents["freight"].position, (1210., 1000.), "a stack moves the places that it keeps");
    let root = canvas.root_id.clone();
    run(&mut canvas, "o4", json!([{ "op": "tidy", "id": root }])).unwrap();
    let frame = |id: &str| canvas.frame(&canvas.documents[id]);
    assert!(canvas.documents["east"].position == (550., 0.) && frame("west").y >= frame("east").bottom() && frame("freight").x >= frame("east").right());
}

#[test]
fn what_else_an_agent_can_set_is_set() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([
        { "op": "scale", "id": "east", "factor": 1.2 },
        { "op": "attention", "id": "east", "seen": true },
        { "op": "pin", "id": "west", "pinned": true, "box": { "x": 9, "y": 8, "width": 300, "height": 200 } },
        { "op": "react", "parent": "east", "glyph": "👍", "quote": "18" },
        { "op": "add", "kind": "note", "text": "Check", "parent": "east", "dock": true, "quote": "The east" },
    ])).unwrap();
    assert!(canvas.documents["east"].font_scale == 1.2 && !canvas.documents["east"].needs_reading());
    assert_eq!(canvas.documents["west"].extension("canvas")["pin"], json!({ "x": 9., "y": 8., "scale": 1, "w": 300., "h": 200. }));
    let reaction = canvas.documents.values().find(|document| document.is_reaction()).unwrap();
    assert_eq!((reaction.markdown.as_str(), &reaction.origin["selected_text"]), ("👍", &json!("18")));
    assert_eq!(canvas.unsettled().count(), 2, "the window looks for the places");
    run(&mut canvas, "o2", json!([{ "op": "pin", "id": "west", "pinned": false }])).unwrap();
    assert!(canvas.documents["west"].extension("canvas")["pin"].is_null());
    let refused = |canvas: &mut Canvas, action: Value| run(canvas, "o3", json!([action])).unwrap_err().code;
    assert_eq!(refused(&mut canvas, json!({ "op": "react", "parent": "east", "glyph": "👍", "quote": "nowhere" })), "missing_source");
    assert_eq!(refused(&mut canvas, json!({ "op": "add", "text": "x", "dock": true })), "invalid_action");
    let reaction = canvas.documents.values().find(|document| document.is_reaction()).unwrap().id.clone();
    assert_eq!(refused(&mut canvas, json!({ "op": "pin", "id": reaction, "pinned": true })), "invalid_action");
}

#[test]
fn a_change_elsewhere_in_the_canvas_does_not_matter() {
    let mut canvas = plan();
    let args = call(&canvas, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }]));
    canvas.remember(&canvas.revision());
    canvas.update("west", Update { position: Some((0., 5000.)), ..Default::default() });
    let mut other = canvas.clone();
    assert!(change(&mut canvas, &args, "Codex", "now").is_ok());
    // A card in the branch does matter, and so does a state that nobody remembers.
    other.update("freight", Update { position: Some((0., 1.)), ..Default::default() });
    let refusal = change(&mut other, &args, "Codex", "now").unwrap_err();
    assert!(refusal.code == "conflict" && refusal.message.contains("freight") && !refusal.message.contains("west"));
    other.live.seen.clear();
    assert_eq!(change(&mut other, &args, "Codex", "now").unwrap_err().code, "conflict");
}

#[test]
fn an_agent_waits_while_the_person_works_on_a_card() {
    let mut canvas = plan();
    canvas.live.busy.insert("freight".into());
    assert!(run(&mut canvas, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0 }])).is_ok());
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }])).unwrap_err().code, "busy");
}

#[test]
fn undo_brings_everything_back_also_after_reopening() {
    let mut canvas = plan();
    let (before, links) = (canvas.documents.clone(), canvas.references().count());
    run(&mut canvas, "o1", json!([
        { "op": "add", "text": "New", "alias": "n", "parent": "east" }, { "op": "link", "source": "n", "target": "west" }, { "op": "move", "id": "west", "dx": 7, "dy": 7 },
    ])).unwrap();
    let mut canvas = reopen(&canvas);
    run(&mut canvas, "o2", json!([{ "op": "undo", "operation": "o1" }])).unwrap();
    let states = |documents: &indexmap::IndexMap<String, Arc<Document>>| documents.values().map(|document| state(document)).collect::<Vec<_>>();
    assert_eq!((states(&canvas.documents), canvas.references().count()), (states(&before), links));
    // The undo can be undone.
    run(&mut canvas, "o3", json!([{ "op": "undo", "operation": "o2" }])).unwrap();
    assert_eq!((canvas.documents.len(), canvas.references().count()), (before.len() + 1, links + 1));
    assert_eq!(run(&mut canvas, "o4", json!([{ "op": "undo", "operation": "nothing" }])).unwrap_err().code, "missing_source");
    let both = json!([{ "op": "undo", "operation": "o3" }, { "op": "tidy", "id": "east" }]);
    assert_eq!(run(&mut canvas, "o5", both).unwrap_err().code, "invalid_action");
}

#[test]
fn undo_never_takes_away_what_came_later() {
    let mut canvas = plan();
    let id = run(&mut canvas, "o1", json!([{ "op": "add", "text": "New" }, { "op": "move", "id": "west", "dx": 7, "dy": 7 }])).unwrap()["added"][0].as_str().unwrap().to_string();
    let undo = |canvas: &Canvas| { let mut canvas = canvas.clone(); run(&mut canvas, "u", json!([{ "op": "undo", "operation": "o1" }])).map(|_| ()).map_err(|refusal| refusal.code) };
    assert_eq!(undo(&canvas), Ok(()));
    let mut moved = canvas.clone();
    moved.update("west", Update { position: Some((0., 0.)), ..Default::default() });
    assert_eq!(undo(&moved), Err("conflict"));
    let mut with_child = canvas.clone();
    with_child.create(New { id: "mine".into(), parent_id: Some(id.clone()), markdown: "My words".into(), ..Default::default() }, "9").unwrap();
    assert_eq!(undo(&with_child), Err("conflict"));
    let mut with_words = canvas.clone();
    with_words.set_unsent(crate::book::versions::Field::Below(&id), "half a question");
    assert_eq!(undo(&with_words), Err("conflict"));
    let args = call(&canvas, "u", json!([{ "op": "undo", "operation": "o1" }]));
    assert_eq!(change(&mut canvas, &args, "Codex", "now").unwrap_err().code, "forbidden");
}

#[test]
fn cards_on_top_of_each_other_are_named() {
    let mut canvas = plan();
    let result = run(&mut canvas, "o1", json!([{ "op": "move", "id": "west", "dx": 0, "dy": -250 }])).unwrap();
    assert_eq!(result["overlaps"], json!([["west", "east"]]));
}

#[test]
fn only_the_last_changes_are_kept() {
    let mut canvas = plan();
    for step in 0..25 {
        run(&mut canvas, &format!("o{step}"), json!([{ "op": "move", "id": "west", "dx": 1, "dy": 0 }])).unwrap();
    }
    assert!(canvas.state.log.find("o4").is_none() && canvas.state.log.find("o5").is_some());
    let file = state::write(&canvas, &canvas.updated_at);
    assert_eq!(state::read(file.clone()).unwrap().state.log, canvas.state.log);
    // A broken record goes, and the canvas stays.
    let mut broken = file;
    broken["commonplace"]["state"]["changes"][0]["before"] = json!([[0, 999]]);
    let read_again = state::read(broken).unwrap();
    assert!(read_again.state.log.find("o5").is_none() && read_again.state.log.find("o6").is_some());
    assert!(read::read(&read_again, &json!({})).is_ok());
}

/// A canvas of another app: a group, a link, a file, a text, and two connections.
fn board() -> Canvas {
    let document = |id: &str, kind: &str, field: &str, value: &str| json!({ "id": id, "type": kind, field: value, "x": 0, "y": 0, "width": 100, "height": 100 });
    let documents = vec![document("t", "text", "text", "Words"), document("g", "group", "label", "Bids"), document("l", "link", "url", "https://a.example/"), document("f", "file", "file", "a.png")];
    let edges = vec![json!({ "id": "p", "fromNode": "t", "toNode": "l" }), json!({ "id": "r", "fromNode": "l", "toNode": "t", "label": "back" })];
    state::read(json!({ "nodes": documents, "edges": edges })).unwrap()
}

#[test]
fn every_field_of_json_canvas_can_be_changed_and_comes_back_with_undo() {
    let fields = [("g", "label", "Offers"), ("g", "background", "b.png"), ("g", "backgroundStyle", "cover"), ("l", "url", "https://b.example/"), ("f", "file", "b.png"), ("f", "subpath", "#top"), ("t", "base_url", "https://c.example/"),
        ("r", "label", "see"), ("r", "fromSide", "left"), ("r", "toSide", "top"), ("r", "fromEnd", "arrow"), ("r", "toEnd", "none"), ("r", "fromNode", "f")];
    for (target, field, value) in fields {
        let mut canvas = board();
        let before = state::write(&canvas, &Value::Null);
        assert_eq!(run(&mut canvas, "o1", json!([{ "op": "revise", "target": target, "field": field, "value": value }])).unwrap()["status"], "needs_confirmation", "{field}");
        canvas.approve("o1", "now").unwrap();
        let file = state::write(&reopen(&canvas), &Value::Null);
        let changed = |list: &str| file[list].as_array().unwrap().iter().find(|one| one["id"] == target).cloned();
        let changed = changed("nodes").or(changed("edges")).unwrap();
        assert_eq!(if field == "base_url" { &changed["commonplace"][field] } else { &changed[field] }, value, "{field}");
        let mut canvas = reopen(&canvas);
        canvas.undo_for_person("o1").unwrap();
        let after = state::write(&canvas, &Value::Null);
        for list in ["nodes", "edges"] {
            let plain = |file: &Value| { let mut all = file[list].as_array().unwrap().clone(); all.iter_mut().for_each(|one| drop(one.as_object_mut().unwrap().shift_remove("commonplace"))); all.sort_by_key(|one| one["id"].to_string()); all };
            assert_eq!(plain(&after), plain(&before), "{field}");
        }
    }
    // A color only arranges.
    let mut canvas = board();
    for (target, color) in [("t", "3"), ("g", "#a0b1c2"), ("r", "5")] {
        assert_eq!(run(&mut canvas, target, json!([{ "op": "revise", "target": target, "field": "color", "value": color }])).unwrap()["status"], "saved");
    }
    assert_eq!(state::write(&canvas, &Value::Null)["nodes"][0]["color"], "3");
    canvas.undo_for_person("t").unwrap();
    assert!(state::write(&canvas, &Value::Null)["nodes"][0].get("color").is_none());
}

#[test]
fn a_wrong_field_or_value_changes_nothing() {
    let mut canvas = board();
    for (target, field, value, code) in [("t", "url", "https://a.example/", "invalid_action"), ("l", "url", "file:///etc/passwd", "invalid_action"), ("f", "file", "../secret", "invalid_action"), ("t", "color", "red", "invalid_action"),
        ("r", "toSide", "up", "invalid_action"), ("r", "url", "https://a.example/", "invalid_action"), ("r", "toNode", "nothing", "invalid_action"), ("nothing", "label", "x", "missing_source"), ("p", "label", "x", "missing_source")] {
        assert_eq!(run(&mut canvas, "o1", json!([{ "op": "revise", "target": target, "field": field, "value": value }])).unwrap_err().code, code, "{target} {field}");
    }
}

/// The plan with an answered question that has two versions.
fn answered() -> Canvas {
    let mut canvas = plan();
    canvas.ask(Ask { document_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    canvas.answer("why", Some("Reason"), Some("Because."), None);
    assert!(canvas.edit_answer("why", "Because of freight.", "5"));
    canvas
}

fn versions(canvas: &Canvas) -> Vec<String> {
    canvas.versions("why").into_iter().map(read::version).collect()
}

#[test]
fn an_older_version_can_be_shown_or_become_a_card() {
    let mut canvas = answered();
    let old = versions(&canvas)[0].clone();
    let fork = run(&mut canvas, "o1", json!([{ "op": "fork", "id": "why", "version": old, "text": "Because, probably.", "alias": "f" }, { "op": "link", "source": "f", "target": "why" }])).unwrap();
    let id = fork["aliases"]["f"].as_str().unwrap();
    assert_eq!((fork["status"].as_str(), canvas.documents[id].parent_id.as_deref(), canvas.documents[id].title.as_str()), (Some("saved"), Some("east"), "Reason"));
    assert_eq!(canvas.documents[id].extension("derived_from"), &json!({ "id": "why", "version": old }));
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "version", "id": "why", "version": old }])).unwrap()["status"], "needs_confirmation");
    canvas.approve("o2", "now").unwrap();
    assert_eq!((canvas.documents["why"].markdown.as_str(), canvas.versions("why").len()), ("Because.", 2));
    let mut canvas = reopen(&canvas);
    canvas.undo_for_person("o2").unwrap();
    assert_eq!(canvas.documents["why"].markdown, "Because of freight.");
    for action in [json!({ "op": "version", "id": "why", "version": "none" }), json!({ "op": "fork", "id": "why", "version": "none", "text": "x" })] {
        assert_eq!(run(&mut canvas, "o3", json!([action])).unwrap_err().code, "missing_source");
    }
}

#[test]
fn a_question_and_its_passage_wait_for_the_person() {
    let mut canvas = answered();
    let actions = json!([{ "op": "revise", "target": "why", "field": "question", "value": "Why so cheap?" }, { "op": "reanchor", "id": "why", "quote": "18" }, { "op": "revise", "target": "why", "field": "instruction", "value": "Be brief." }]);
    assert_eq!(run(&mut canvas, "o1", actions).unwrap()["status"], "needs_confirmation");
    canvas.approve("o1", "now").unwrap();
    let origin = &canvas.documents["why"].origin;
    assert_eq!((&origin["question"], &origin["selected_text"], &origin["instruction"]), (&json!("Why so cheap?"), &json!("18"), &json!("Be brief.")));
    let root = canvas.root_id.clone();
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "reanchor", "id": root, "quote": "x" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn an_agent_that_answered_a_question_changes_only_its_own_words_at_once() {
    let mut canvas = answered();
    // Every answer of an agent ends with this.
    canvas.wrote("why", "Claude Code");
    let origin = canvas.documents["why"].origin.clone();
    for (operation, action) in [
        ("question", json!({ "op": "revise", "target": "why", "field": "question", "value": "Why so cheap?" })),
        ("instruction", json!({ "op": "revise", "target": "why", "field": "instruction", "value": "Be brief." })),
        ("passage", json!({ "op": "reanchor", "id": "why", "quote": "18" })),
        ("image", json!({ "op": "attach", "id": "why", "name": "a.png" })),
    ] {
        assert_eq!(run(&mut canvas, operation, json!([action])).unwrap()["status"], "needs_confirmation", "{operation}");
        assert_eq!(canvas.documents["why"].origin, origin, "{operation}");
    }
    let own = json!([{ "op": "edit", "id": "why", "text": "Because of rail freight." }, { "op": "rename", "id": "why", "title": "Freight" }, { "op": "revise", "target": "why", "field": "base_url", "value": "https://example.com/a" }]);
    assert_eq!(run(&mut canvas, "own", own).unwrap()["status"], "saved");
    assert_eq!((canvas.documents["why"].markdown.as_str(), canvas.documents["why"].title.as_str()), ("Because of rail freight.", "Freight"));
}

#[test]
fn a_margin_note_gets_a_card_of_its_own() {
    let mut canvas = plan();
    let note = run(&mut canvas, "o1", json!([{ "op": "add", "kind": "note", "text": "Check", "parent": "east", "dock": true }])).unwrap()["added"][0].clone();
    let id = note.as_str().unwrap();
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "undock", "id": id, "x": 5, "y": 6 }])).unwrap()["status"], "saved");
    assert!(!canvas.documents[id].is_docked() && canvas.documents[id].position == (5., 6.));
    assert_eq!(run(&mut canvas, "o3", json!([{ "op": "undock", "id": id, "x": 5, "y": 6 }])).unwrap_err().code, "invalid_action");
}

#[test]
fn a_quiz_is_answered_only_with_the_person() {
    let mut canvas = Canvas::new("Quiz", "```check id=sum1\n{\"question\":\"2 + 2?\",\"options\":[\"3\",\"4\"],\"answer\":1}\n```", None);
    let root = canvas.root_id.clone();
    assert_eq!(run(&mut canvas, "o1", json!([{ "op": "quiz", "id": root, "block": "sum1", "option": 1 }])).unwrap()["status"], "needs_confirmation");
    canvas.approve("o1", "now").unwrap();
    assert_eq!(canvas.documents[&root].extension("learn")["sum1"]["last"], json!({ "option": 1, "correct": true }));
    for action in [json!({ "op": "quiz", "id": root, "block": "sum1", "option": 2 }), json!({ "op": "quiz", "id": root, "block": "none" })] {
        assert_eq!(run(&mut canvas, "o2", json!([action])).unwrap_err().code, "missing_source");
    }
}

#[test]
fn an_agent_writes_a_draft_only_where_the_person_has_none() {
    let mut canvas = answered();
    let draft = |field: &str, text: &str| json!([{ "op": "draft", "id": "why", "field": field, "text": text }]);
    run(&mut canvas, "o1", draft("followup", "And freight?")).unwrap();
    run(&mut canvas, "o2", draft("question", "Why so cheap?")).unwrap();
    let mut canvas = reopen(&canvas);
    assert_eq!((canvas.unsent(Field::Below("why")), canvas.draft("why")), ("And freight?", Some("Why so cheap?")));
    assert_eq!(run(&mut canvas, "o3", draft("followup", "x")).unwrap_err().code, "busy");
    assert_eq!(run(&mut canvas, "o3", draft("question", "x")).unwrap_err().code, "busy");
    canvas.undo_for_person("o1").unwrap();
    assert_eq!((canvas.unsent(Field::Below("why")), canvas.draft("why")), ("", Some("Why so cheap?")));
    canvas.set_draft("why", Some("My own words"));
    assert_eq!(canvas.undo_for_person("o2").unwrap_err().code, "conflict");
    assert_eq!(run(&mut canvas, "o4", json!([{ "op": "draft", "id": "east", "field": "question", "text": "x" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn an_image_joins_a_question_with_the_person() {
    let mut canvas = answered();
    let attach = |id: &str, name: &str| json!([{ "op": "attach", "id": id, "name": name }]);
    assert_eq!(run(&mut canvas, "o1", attach("why", "a.png")).unwrap()["status"], "needs_confirmation");
    canvas.approve("o1", "now").unwrap();
    assert_eq!(canvas.documents["why"].origin["attachment_assets"], json!(["a.png"]));
    for (id, name) in [("east", "a.png"), ("why", "a.pdf"), ("why", "../a.png")] {
        assert_eq!(run(&mut canvas, "o2", attach(id, name)).unwrap_err().code, "invalid_action");
    }
}

#[test]
fn a_branch_is_arranged_while_an_answer_arrives_in_it_and_undo_keeps_the_answer() {
    let mut canvas = plan();
    canvas.ask(Ask { document_id: "why".into(), parent_id: Some("east".into()), question: "Tidy this branch".into(), is_followup: true, position: (600., 900.), ..Default::default() }, "9").unwrap();
    canvas.live.answering.insert("why".into());
    let place = canvas.documents["why"].position;
    run(&mut canvas, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }, { "op": "collapse", "id": "east", "closed": true, "scope": "branch" }])).unwrap();
    assert!(canvas.documents["why"].position != place && canvas.documents["why"].collapsed);
    // Words and cards wait until the answer is there.
    for action in [json!({ "op": "remove", "id": "east" }), json!({ "op": "revise", "target": "why", "field": "question", "value": "x" }), json!({ "op": "reparent", "id": "why", "parent": "west" })] {
        assert_eq!(run(&mut canvas, "o2", json!([action])).unwrap_err().code, "busy");
    }
    canvas.live.answering.clear();
    canvas.answer("why", None, Some("Done."), None);
    let mut moved = canvas.clone();
    canvas.undo_for_person("o1").unwrap();
    assert_eq!((canvas.documents["why"].markdown.as_str(), canvas.documents["why"].is_pending, canvas.documents["why"].position, canvas.documents["why"].collapsed), ("Done.", false, place, false));
    moved.update("why", Update { position: Some((1., 1.)), ..Default::default() });
    assert_eq!(moved.undo_for_person("o1").unwrap_err().code, "conflict", "the person moved it since");
}

#[test]
fn undo_waits_while_the_person_works_on_a_card_of_the_change() {
    let mut canvas = plan();
    let id = run(&mut canvas, "o1", json!([{ "op": "add", "text": "New", "parent": "east" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    canvas.live.busy.insert(id.clone());
    let before = canvas.clone();
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "undo", "operation": "o1" }])).unwrap_err().code, "busy");
    assert_eq!(canvas.undo_for_person("o1").unwrap_err().code, "busy");
    assert_eq!(canvas, before);
    canvas.live.busy.clear();
    assert!(run(&mut canvas, "o2", json!([{ "op": "undo", "operation": "o1" }])).is_ok() && !canvas.documents.contains_key(&id));
}

/// Runs a call that waits for the person, who agrees.
fn agreed(canvas: &mut Canvas, operation: &str, actions: Value) {
    run(canvas, operation, actions).unwrap();
    canvas.approve(operation, "now").unwrap();
}

#[test]
fn undo_never_brings_a_card_back_without_its_parent_or_a_connection_without_its_end() {
    let mut canvas = plan();
    agreed(&mut canvas, "o1", json!([{ "op": "remove", "id": "freight" }]));
    agreed(&mut canvas, "o2", json!([{ "op": "remove", "id": "east" }]));
    let before = canvas.clone();
    assert_eq!(canvas.undo_for_person("o1").unwrap_err().code, "conflict");
    assert_eq!(canvas, before);
    // In the right order, both come back.
    canvas.undo_for_person("o2").unwrap();
    canvas.undo_for_person("o1").unwrap();
    assert!(canvas.documents.contains_key("freight"));
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "link", "source": "freight", "target": "west" }])).unwrap();
    agreed(&mut canvas, "o2", json!([{ "op": "remove", "id": "freight" }]));
    agreed(&mut canvas, "o3", json!([{ "op": "remove", "id": "west" }]));
    assert_eq!(canvas.undo_for_person("o2").unwrap_err().code, "conflict");
    // The old parent of a card that was moved goes away too.
    let mut canvas = plan();
    agreed(&mut canvas, "o1", json!([{ "op": "reparent", "id": "freight", "parent": "west" }]));
    agreed(&mut canvas, "o2", json!([{ "op": "remove", "id": "east" }]));
    assert_eq!(canvas.undo_for_person("o1").unwrap_err().code, "conflict");
}

#[test]
fn undo_never_replaces_a_title_of_the_canvas_that_came_later() {
    let mut canvas = plan();
    agreed(&mut canvas, "o1", json!([{ "op": "rename_canvas", "title": "Bids" }]));
    let mut unchanged = reopen(&canvas);
    unchanged.undo_for_person("o1").unwrap();
    assert_eq!(unchanged.title, "Plan");
    canvas.title = "Final bids".into();
    for mut canvas in [reopen(&canvas), canvas] {
        assert_eq!(canvas.undo_for_person("o1").unwrap_err().code, "conflict");
        assert_eq!(reopen(&canvas).title, "Final bids");
    }
}

#[test]
fn undo_never_takes_away_a_card_that_a_later_connection_leads_to() {
    let mut canvas = plan();
    let id = run(&mut canvas, "o1", json!([{ "op": "add", "text": "New" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    run(&mut canvas, "o2", json!([{ "op": "link", "source": "west", "target": id }])).unwrap();
    assert_eq!(canvas.undo_for_person("o1").unwrap_err().code, "conflict");
    assert_eq!(reopen(&canvas).undo_for_person("o1").unwrap_err().code, "conflict");
}

/// Deletes a branch for good, as the person does.
fn delete(canvas: &mut Canvas, id: &str) -> Vec<String> {
    let removed = canvas.take(&canvas.branch(id)).unwrap();
    let forgotten = canvas.forget_deleted(&removed, "now");
    forgotten.into_iter().map(|(_, document)| document.id.clone()).collect()
}

fn file(canvas: &Canvas) -> String {
    state::write(canvas, &canvas.updated_at).to_string()
}

#[test]
fn a_deleted_card_is_in_no_change_any_more_and_a_repeated_call_is_still_known() {
    let mut canvas = plan();
    let calls = [("o1", json!([{ "op": "move", "id": "freight", "dx": 5, "dy": 0 }])), ("o2", json!([{ "op": "add", "text": "New" }, { "op": "move", "id": "freight", "dx": 5, "dy": 0 }, { "op": "move", "id": "west", "dx": 5, "dy": 0 }])), ("o3", json!([{ "op": "draft", "id": "freight", "field": "followup", "text": "Half a thought" }]))];
    let calls = calls.map(|(operation, actions)| { let args = call(&canvas, operation, actions); (args.clone(), change(&mut canvas, &args, "Claude Code", "now").unwrap()) });
    agreed(&mut canvas, "o4", json!([{ "op": "remove", "id": "freight" }]));
    canvas.undo_for_person("o4").unwrap();
    assert_eq!(delete(&mut canvas, "freight"), ["freight", "freight", "freight"]);
    let places = |canvas: &Canvas| canvas.documents.values().map(|document| (document.id.clone(), document.position)).collect::<Vec<_>>();
    let before = places(&canvas);
    for mut canvas in [reopen(&canvas), canvas] {
        let file = file(&canvas);
        assert!(!file.contains("The freight bid") && !file.contains("Half a thought") && file.contains("The west bid"), "{file}");
        // Undo does not bring it back, and takes nothing else away.
        for operation in ["o1", "o2", "o3", "o4"] {
            assert_eq!(canvas.undo_for_person(operation).unwrap_err().code, "conflict", "{operation}");
        }
        for (args, result) in &calls {
            let again = change(&mut canvas, args, "Claude Code", "later").unwrap();
            assert_eq!((&again["duplicate"], &again["changed"], again.get("added")), (&json!(true), &result["changed"], result.get("added")));
        }
        assert_eq!(places(&canvas), before);
    }
}

#[test]
fn a_change_that_only_colored_or_connected_the_deleted_card_can_be_undone_for_the_others() {
    let mut canvas = board();
    run(&mut canvas, "o1", json!([{ "op": "revise", "target": "l", "field": "color", "value": "3" }, { "op": "revise", "target": "g", "field": "color", "value": "4" }])).unwrap();
    run(&mut canvas, "o2", json!([{ "op": "link", "source": "f", "target": "l", "label": "secret" }, { "op": "link", "source": "f", "target": "g", "label": "open" }])).unwrap();
    run(&mut canvas, "o3", json!([{ "op": "revise", "target": "l", "field": "color", "value": "5" }])).unwrap();
    delete(&mut canvas, "l");
    for mut canvas in [reopen(&canvas), canvas] {
        let saved = file(&canvas);
        assert!(!saved.contains("a.example") && !saved.contains("secret") && saved.contains("open"), "{saved}");
        assert_eq!(canvas.undo_for_person("o3").unwrap_err().code, "conflict", "there is nothing left of it");
        canvas.undo_for_person("o2").unwrap();
        canvas.undo_for_person("o1").unwrap();
        assert!(canvas.references().next().is_none() && canvas.json_fields()["g"].get("color").is_none());
        assert_eq!(canvas.documents.len(), 3);
    }
}

#[test]
fn what_an_agent_removed_stays_undoable_until_the_card_above_it_is_deleted() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "move", "id": "freight", "dx": 5, "dy": 0 }, { "op": "move", "id": "west", "dx": 5, "dy": 0 }])).unwrap();
    agreed(&mut canvas, "o2", json!([{ "op": "remove", "id": "freight" }]));
    canvas.set_unsent(Field::Below("freight"), "Half a thought");
    delete(&mut canvas, "west");
    let mut undone = reopen(&canvas);
    undone.undo_for_person("o2").unwrap();
    assert!(undone.documents.contains_key("freight"));
    assert_eq!(delete(&mut canvas, "east"), ["freight"]);
    let file = file(&canvas);
    assert!(!file.contains("The freight bid") && !file.contains("Half a thought"), "{file}");
    assert_eq!(canvas.undo_for_person("o2").unwrap_err().code, "conflict");
}

#[test]
fn a_card_that_an_older_version_still_has_is_not_gone() {
    let mut canvas = answered();
    canvas.create(New { id: "note".into(), parent_id: Some("why".into()), markdown: "Ask the driver.".into(), ..Default::default() }, "6").unwrap();
    assert!(canvas.edit_answer("why", "Because of the driver.", "7"));
    run(&mut canvas, "o1", json!([{ "op": "move", "id": "note", "dx": 5, "dy": 0 }])).unwrap();
    assert!(delete(&mut canvas, "note").is_empty());
    let mut back = reopen(&canvas);
    back.show_version("why", 1).unwrap();
    assert_eq!(back.documents["note"].markdown, "Ask the driver.");
    // With the question, its versions go too.
    assert_eq!(delete(&mut canvas, "why"), ["note"]);
    assert!(!file(&canvas).contains("Ask the driver."));
}

#[test]
fn a_suggestion_about_a_deleted_card_does_not_wait_any_more() {
    let mut canvas = plan();
    let edit = call(&canvas, "o1", json!([{ "op": "edit", "id": "freight", "text": "The freight bid is 19." }, { "op": "rename", "id": "west", "title": "x" }]));
    assert_eq!(change(&mut canvas, &edit, "Codex", "now").unwrap()["status"], "needs_confirmation");
    run(&mut canvas, "o2", json!([{ "op": "rename", "id": "west", "title": "West" }])).unwrap();
    let ask = json!({ "canvas": canvas.id, "operation_id": "o3", "action": { "op": "ask", "parent": "freight", "question": "Why 18?" } });
    canvas.propose_for_app(&ask, "Codex").unwrap();
    let compact = call(&canvas, "o4", json!([{ "op": "compact", "target": "east", "sources": ["freight"], "text": "Freight is 18." }]));
    change(&mut canvas, &compact, "Codex", "now").unwrap();
    canvas.edit_proposed_finding("o4", "My words");
    delete(&mut canvas, "freight");
    assert_eq!(canvas.proposals().keys().collect::<Vec<_>>(), ["o2", "o4"], "nothing that the person wrote is thrown away");
    assert!(!file(&canvas).contains("The freight bid") && !file(&canvas).contains("Why 18?"));
    assert_eq!(change(&mut canvas, &edit, "Codex", "later").unwrap()["status"], "discarded");
    canvas.approve("o2", "now").unwrap();
    assert_eq!(canvas.documents["west"].title, "West");
}

#[test]
fn merge_cards_preserves_the_tree_on_failure_and_undo_after_reopening() {
    let mut canvas = plan();
    let root = canvas.root_id.clone();
    assert!(canvas.merge_request(&root, Merge::Parent).is_none());
    assert!(canvas.merge_request("west", Merge::Children).is_none());
    let request = canvas.merge_request(&root, Merge::Children).unwrap();
    assert_eq!(request.content[0]["text"], "Choose a bid.");
    assert_eq!(request.sources, ["east", "west", "freight"]);
    let before = canvas.documents.clone();
    assert!(canvas.finish_merge(&request, " ", "empty").is_err());
    assert_eq!(canvas.documents, before);
    canvas.edit_text("freight", "Updated freight.", "now");
    assert!(canvas.finish_merge(&request, "Stale", "late").is_err());
    assert_eq!(canvas.documents["freight"].markdown, "Updated freight.");
    let request = canvas.merge_request(&root, Merge::Children).unwrap();
    canvas.finish_merge(&request, "Both bids are 18.", "merge").unwrap();
    let mut canvas = reopen(&canvas);
    assert_eq!(canvas.documents.len(), 1);
    assert_eq!(canvas.documents[&root].markdown, "Both bids are 18.");
    canvas.undo_for_person("merge").unwrap();
    assert_eq!(canvas.documents.len(), 4);
    assert_eq!(canvas.documents[&root].markdown, "Choose a bid.");
    assert_eq!(canvas.documents["freight"].markdown, "Updated freight.");
}
