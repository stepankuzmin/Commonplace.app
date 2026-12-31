use super::*;
use crate::book::{Ask, json_canvas, read};

/// A plan of a person with two bids, and a note on one of them.
fn plan() -> Book {
    let mut book = Book::new("Plan", "Choose a bid.", None);
    let root = book.root_id.clone();
    let card = |id: &str, parent: &str, y: f64| New { id: id.into(), parent_id: Some(parent.into()), title: Some(id.into()), markdown: format!("The {id} bid is 18."), position: (600., y), size: Some((420., 200.)), ..Default::default() };
    book.create(card("east", &root, 0.), "1").unwrap();
    book.create(card("west", &root, 300.), "2").unwrap();
    book.create(card("freight", "east", 0.), "3").unwrap();
    book.update("freight", Update { position: Some((1100., 0.)), ..Default::default() });
    book
}

fn call(book: &Book, operation: &str, actions: Value) -> Value {
    json!({ "book": book.id, "revision": book.revision(), "operation_id": operation, "actions": actions })
}

fn run(book: &mut Book, operation: &str, actions: Value) -> Result<Value, Refusal> {
    let args = call(book, operation, actions);
    assert_eq!(crate::book::tools::check("change", &args), Some(Ok(())), "the arguments fit the schema");
    change(book, &args, "Claude Code", "now")
}

fn reopen(book: &Book) -> Book {
    json_canvas::read(json_canvas::write(book, &book.updated_at)).unwrap()
}

#[test]
fn cards_and_their_connection_come_together() {
    let mut book = plan();
    let result = run(&mut book, "o1", json!([
        { "op": "add", "text": "East is cheaper.", "title": "Answer", "alias": "a", "box": { "x": 0, "y": 900, "width": 400, "height": 200 } },
        { "op": "add", "text": "If freight is below 7.", "kind": "note", "parent": "a", "dock": true },
        { "op": "link", "source": "a", "target": "west", "label": "compares" },
    ])).unwrap();
    let id = result["aliases"]["a"].as_str().unwrap();
    assert_eq!((result["status"].as_str(), result["added"].as_array().unwrap().len()), (Some("saved"), 2));
    assert_eq!((book.nodes[id].markdown.as_str(), book.nodes[id].position), ("East is cheaper.", (0., 900.)));
    assert_eq!(result["revision"], book.revision());
    let again = reopen(&book);
    let link = again.references().next().unwrap();
    assert_eq!((&link["fromNode"], &link["toNode"], &link["label"]), (&json!(id), &json!("west"), &json!("compares")));
    assert_eq!(again.nodes["west"].parent_id, book.nodes["west"].parent_id);
    assert_eq!(book.log.find("o1").unwrap().words, "added a card, added a note, added a connection");
}

#[test]
fn a_connection_never_makes_a_parent() {
    let mut book = plan();
    let root = book.root_id.clone();
    let free = run(&mut book, "o1", json!([{ "op": "add", "text": "Free" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    run(&mut book, "o2", json!([{ "op": "link", "source": "west", "target": free }, { "op": "link", "source": root, "target": "east" }, { "op": "link", "source": "freight", "target": root }])).unwrap();
    for book in [&book, &reopen(&book)] {
        assert_eq!(book.nodes[&free].parent_id, None);
        assert_eq!(book.nodes["east"].parent_id.as_ref(), Some(&root));
        assert_eq!(book.references().count(), 3);
    }
}

#[test]
fn a_bad_action_leaves_the_book_as_it_was() {
    let mut book = plan();
    let before = book.clone();
    let refusal = run(&mut book, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 5 }, { "op": "fold", "id": "north", "closed": true }])).unwrap_err();
    assert_eq!((refusal.code, refusal.message.as_str()), ("missing_source", "actions[1]: The canvas has no card north. Nothing was changed."));
    assert_eq!(book, before);
}

#[test]
fn a_repeated_call_changes_nothing_twice_also_after_reopening() {
    let mut book = plan();
    let args = call(&book, "o1", json!([{ "op": "add", "text": "Once" }]));
    let first = change(&mut book, &args, "Claude Code", "now").unwrap();
    let mut again = reopen(&book);
    let second = change(&mut again, &args, "Claude Code", "later").unwrap();
    assert_eq!((&second["duplicate"], &second["added"]), (&json!(true), &first["added"]));
    assert_eq!(again.nodes.values().filter(|node| node.markdown == "Once").count(), 1);
    assert_eq!(run(&mut again, "o1", json!([{ "op": "add", "text": "Other" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn an_agent_rewrites_only_its_own_words() {
    let mut book = plan();
    let waits = |book: &Book, by: &str, action: Value| change(&mut book.clone(), &call(book, "w", json!([action])), by, "now").unwrap()["status"] == "needs_confirmation";
    assert!(waits(&book, "Claude Code", json!({ "op": "edit", "id": "east", "text": "x" })));
    assert!(waits(&book, "Claude Code", json!({ "op": "rename", "id": "east", "title": "x" })));
    let id = run(&mut book, "o2", json!([{ "op": "add", "text": "Draft", "title": "Mine" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    let mut book = reopen(&book);
    run(&mut book, "o3", json!([{ "op": "edit", "id": id, "text": "Better" }, { "op": "rename", "id": id, "title": "Still mine" }])).unwrap();
    run(&mut book, "o4", json!([{ "op": "edit", "id": id, "text": "Best" }])).unwrap();
    assert_eq!((book.nodes[&id].markdown.as_str(), book.nodes[&id].title.as_str()), ("Best", "Still mine"));
    // The person gives it another title. The text still belongs to the agent, and the title does not.
    book.update(&id, Update { title: Some("Ours".into()), ..Default::default() });
    let rename = json!({ "op": "rename", "id": id, "title": "x" });
    assert!(waits(&book, "Claude Code", rename.clone()));
    run(&mut book, "o6", json!([{ "op": "edit", "id": id, "text": "Best again" }])).unwrap();
    assert!(waits(&book, "Claude Code", rename), "an edit does not take the title over");
    let edit = json!({ "op": "edit", "id": id, "text": "x" });
    assert!(!waits(&book, "Claude Code", edit.clone()) && waits(&book, "Codex", edit.clone()));
    // A file from elsewhere cannot say who wrote what.
    book.forget_agents();
    assert!(waits(&book, "Claude Code", edit));
}

#[test]
fn an_agents_answer_keeps_its_versions() {
    let mut book = plan();
    book.ask(Ask { node_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    assert_eq!(run(&mut book, "o1", json!([{ "op": "edit", "id": "why", "text": "x" }])).unwrap_err().code, "busy");
    book.answer("why", None, Some("Because."), None);
    mark(book.node_mut("why").unwrap(), "Claude Code");
    run(&mut book, "o2", json!([{ "op": "edit", "id": "why", "text": "Because of freight." }])).unwrap();
    assert_eq!(book.versions("why").iter().map(|node| node.markdown.as_str()).collect::<Vec<_>>(), ["Because.", "Because of freight."]);
}

#[test]
fn a_branch_moves_folds_and_gets_in_order() {
    let mut book = plan();
    run(&mut book, "o1", json!([{ "op": "move", "id": "east", "dx": 10, "dy": 1000, "scope": "branch" }, { "op": "resize", "id": "west", "width": 300, "height": 160 }])).unwrap();
    assert_eq!((book.nodes["east"].position, book.nodes["freight"].position, book.nodes["west"].size), ((610., 1000.), (1110., 1000.), Some((300., 160.))));
    assert!(book.nodes["west"].has_fixed_height() && !book.nodes["east"].has_fixed_height());
    run(&mut book, "o2", json!([{ "op": "fold", "id": "east", "closed": true, "scope": "branch" }])).unwrap();
    assert!(book.nodes["east"].collapsed && book.nodes["freight"].collapsed && book.nodes["freight"].position != (1110., 1000.));
    run(&mut book, "o3", json!([{ "op": "move", "id": "east", "dx": 100, "dy": 0, "scope": "branch" }, { "op": "fold", "id": "east", "closed": false, "scope": "branch" }])).unwrap();
    assert_eq!(book.nodes["freight"].position, (1210., 1000.), "a stack moves the places that it keeps");
    let root = book.root_id.clone();
    run(&mut book, "o4", json!([{ "op": "tidy", "id": root }])).unwrap();
    let frame = |id: &str| book.frame(&book.nodes[id]);
    assert!(book.nodes["east"].position == (550., 0.) && frame("west").y >= frame("east").bottom() && frame("freight").x >= frame("east").right());
}

#[test]
fn what_else_an_agent_can_set_is_set() {
    let mut book = plan();
    run(&mut book, "o1", json!([
        { "op": "scale", "id": "east", "factor": 1.2 },
        { "op": "attention", "id": "east", "seen": true },
        { "op": "pin", "id": "west", "pinned": true, "box": { "x": 9, "y": 8, "width": 300, "height": 200 } },
        { "op": "react", "parent": "east", "glyph": "👍", "quote": "18" },
        { "op": "add", "kind": "note", "text": "Check", "parent": "east", "dock": true, "quote": "The east" },
    ])).unwrap();
    assert!(book.nodes["east"].font_scale == 1.2 && !book.nodes["east"].needs_reading());
    assert_eq!(book.nodes["west"].extension("canvas")["pin"], json!({ "x": 9., "y": 8., "scale": 1, "w": 300., "h": 200. }));
    let reaction = book.nodes.values().find(|node| node.is_reaction()).unwrap();
    assert_eq!((reaction.markdown.as_str(), &reaction.origin["selected_text"]), ("👍", &json!("18")));
    assert_eq!(book.unsettled().count(), 2, "the window looks for the places");
    run(&mut book, "o2", json!([{ "op": "pin", "id": "west", "pinned": false }])).unwrap();
    assert!(book.nodes["west"].extension("canvas")["pin"].is_null());
    let refused = |book: &mut Book, action: Value| run(book, "o3", json!([action])).unwrap_err().code;
    assert_eq!(refused(&mut book, json!({ "op": "react", "parent": "east", "glyph": "👍", "quote": "nowhere" })), "missing_source");
    assert_eq!(refused(&mut book, json!({ "op": "add", "text": "x", "dock": true })), "invalid_action");
    let reaction = book.nodes.values().find(|node| node.is_reaction()).unwrap().id.clone();
    assert_eq!(refused(&mut book, json!({ "op": "pin", "id": reaction, "pinned": true })), "invalid_action");
}

#[test]
fn a_change_elsewhere_in_the_book_does_not_matter() {
    let mut book = plan();
    let args = call(&book, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }]));
    book.remember(&book.revision());
    book.update("west", Update { position: Some((0., 5000.)), ..Default::default() });
    let mut other = book.clone();
    assert!(change(&mut book, &args, "Codex", "now").is_ok());
    // A card in the branch does matter, and so does a state that nobody remembers.
    other.update("freight", Update { position: Some((0., 1.)), ..Default::default() });
    let refusal = change(&mut other, &args, "Codex", "now").unwrap_err();
    assert!(refusal.code == "conflict" && refusal.message.contains("freight") && !refusal.message.contains("west"));
    other.live.seen.clear();
    assert_eq!(change(&mut other, &args, "Codex", "now").unwrap_err().code, "conflict");
}

#[test]
fn an_agent_waits_while_the_person_works_on_a_card() {
    let mut book = plan();
    book.live.busy.insert("freight".into());
    assert!(run(&mut book, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0 }])).is_ok());
    assert_eq!(run(&mut book, "o2", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }])).unwrap_err().code, "busy");
}

#[test]
fn undo_brings_everything_back_also_after_reopening() {
    let mut book = plan();
    let (before, links) = (book.nodes.clone(), book.references().count());
    run(&mut book, "o1", json!([
        { "op": "add", "text": "New", "alias": "n", "parent": "east" }, { "op": "link", "source": "n", "target": "west" }, { "op": "move", "id": "west", "dx": 7, "dy": 7 },
    ])).unwrap();
    let mut book = reopen(&book);
    run(&mut book, "o2", json!([{ "op": "undo", "operation": "o1" }])).unwrap();
    let states = |nodes: &indexmap::IndexMap<String, Arc<Node>>| nodes.values().map(|node| state(node)).collect::<Vec<_>>();
    assert_eq!((states(&book.nodes), book.references().count()), (states(&before), links));
    // The undo can be undone.
    run(&mut book, "o3", json!([{ "op": "undo", "operation": "o2" }])).unwrap();
    assert_eq!((book.nodes.len(), book.references().count()), (before.len() + 1, links + 1));
    assert_eq!(run(&mut book, "o4", json!([{ "op": "undo", "operation": "nothing" }])).unwrap_err().code, "missing_source");
    let both = json!([{ "op": "undo", "operation": "o3" }, { "op": "tidy", "id": "east" }]);
    assert_eq!(run(&mut book, "o5", both).unwrap_err().code, "invalid_action");
}

#[test]
fn undo_never_takes_away_what_came_later() {
    let mut book = plan();
    let id = run(&mut book, "o1", json!([{ "op": "add", "text": "New" }, { "op": "move", "id": "west", "dx": 7, "dy": 7 }])).unwrap()["added"][0].as_str().unwrap().to_string();
    let undo = |book: &Book| { let mut book = book.clone(); run(&mut book, "u", json!([{ "op": "undo", "operation": "o1" }])).map(|_| ()).map_err(|refusal| refusal.code) };
    assert_eq!(undo(&book), Ok(()));
    let mut moved = book.clone();
    moved.update("west", Update { position: Some((0., 0.)), ..Default::default() });
    assert_eq!(undo(&moved), Err("conflict"));
    let mut with_child = book.clone();
    with_child.create(New { id: "mine".into(), parent_id: Some(id.clone()), markdown: "My words".into(), ..Default::default() }, "9").unwrap();
    assert_eq!(undo(&with_child), Err("conflict"));
    let mut with_words = book.clone();
    with_words.set_unsent(crate::book::versions::Field::Below(&id), "half a question");
    assert_eq!(undo(&with_words), Err("conflict"));
    let args = call(&book, "u", json!([{ "op": "undo", "operation": "o1" }]));
    assert_eq!(change(&mut book, &args, "Codex", "now").unwrap_err().code, "forbidden");
}

#[test]
fn cards_on_top_of_each_other_are_named() {
    let mut book = plan();
    let result = run(&mut book, "o1", json!([{ "op": "move", "id": "west", "dx": 0, "dy": -250 }])).unwrap();
    assert_eq!(result["overlaps"], json!([["west", "east"]]));
}

#[test]
fn only_the_last_changes_are_kept() {
    let mut book = plan();
    for step in 0..25 {
        run(&mut book, &format!("o{step}"), json!([{ "op": "move", "id": "west", "dx": 1, "dy": 0 }])).unwrap();
    }
    assert!(book.log.find("o4").is_none() && book.log.find("o5").is_some());
    let file = json_canvas::write(&book, &book.updated_at);
    assert_eq!(json_canvas::read(file.clone()).unwrap().log, book.log);
    // A broken record goes, and the book stays.
    let mut broken = file;
    let root = broken["nodes"].as_array_mut().unwrap().iter_mut().find(|node| node["id"] == book.root_id).unwrap();
    root["commonplace"]["extensions"]["ask_archive"]["changes"][0]["before"] = json!([[0, 999]]);
    let read_again = json_canvas::read(broken).unwrap();
    assert!(read_again.log.find("o5").is_none() && read_again.log.find("o6").is_some());
    assert!(read::read(&read_again, &json!({})).is_ok());
}

/// A canvas of another app: a group, a link, a file, a text, and two connections.
fn board() -> Book {
    let node = |id: &str, kind: &str, field: &str, value: &str| json!({ "id": id, "type": kind, field: value, "x": 0, "y": 0, "width": 100, "height": 100 });
    let nodes = vec![node("t", "text", "text", "Words"), node("g", "group", "label", "Bids"), node("l", "link", "url", "https://a.example/"), node("f", "file", "file", "a.png")];
    let edges = vec![json!({ "id": "p", "fromNode": "t", "toNode": "l" }), json!({ "id": "r", "fromNode": "l", "toNode": "t", "label": "back" })];
    json_canvas::read(json!({ "nodes": nodes, "edges": edges })).unwrap()
}

#[test]
fn every_field_of_json_canvas_can_be_changed_and_comes_back_with_undo() {
    let fields = [("g", "label", "Offers"), ("g", "background", "b.png"), ("g", "backgroundStyle", "cover"), ("l", "url", "https://b.example/"), ("f", "file", "b.png"), ("f", "subpath", "#top"), ("t", "base_url", "https://c.example/"),
        ("r", "label", "see"), ("r", "fromSide", "left"), ("r", "toSide", "top"), ("r", "fromEnd", "arrow"), ("r", "toEnd", "none"), ("r", "fromNode", "f")];
    for (target, field, value) in fields {
        let mut book = board();
        let before = json_canvas::write(&book, &Value::Null);
        assert_eq!(run(&mut book, "o1", json!([{ "op": "revise", "target": target, "field": field, "value": value }])).unwrap()["status"], "needs_confirmation", "{field}");
        book.approve("o1", "now").unwrap();
        let file = json_canvas::write(&reopen(&book), &Value::Null);
        let changed = |list: &str| file[list].as_array().unwrap().iter().find(|one| one["id"] == target).cloned();
        let changed = changed("nodes").or(changed("edges")).unwrap();
        assert_eq!(if field == "base_url" { &changed["commonplace"][field] } else { &changed[field] }, value, "{field}");
        let mut book = reopen(&book);
        book.undo_for_person("o1").unwrap();
        let after = json_canvas::write(&book, &Value::Null);
        for list in ["nodes", "edges"] {
            let plain = |file: &Value| { let mut all = file[list].as_array().unwrap().clone(); all.iter_mut().for_each(|one| drop(one.as_object_mut().unwrap().shift_remove("commonplace"))); all.sort_by_key(|one| one["id"].to_string()); all };
            assert_eq!(plain(&after), plain(&before), "{field}");
        }
    }
    // A color only arranges.
    let mut book = board();
    for (target, color) in [("t", "3"), ("g", "#a0b1c2"), ("r", "5")] {
        assert_eq!(run(&mut book, target, json!([{ "op": "revise", "target": target, "field": "color", "value": color }])).unwrap()["status"], "saved");
    }
    assert_eq!(json_canvas::write(&book, &Value::Null)["nodes"][0]["color"], "3");
    book.undo_for_person("t").unwrap();
    assert!(json_canvas::write(&book, &Value::Null)["nodes"][0].get("color").is_none());
}

#[test]
fn a_wrong_field_or_value_changes_nothing() {
    let mut book = board();
    for (target, field, value, code) in [("t", "url", "https://a.example/", "invalid_action"), ("l", "url", "file:///etc/passwd", "invalid_action"), ("f", "file", "../secret", "invalid_action"), ("t", "color", "red", "invalid_action"),
        ("r", "toSide", "up", "invalid_action"), ("r", "url", "https://a.example/", "invalid_action"), ("r", "toNode", "nothing", "invalid_action"), ("nothing", "label", "x", "missing_source"), ("p", "label", "x", "missing_source")] {
        assert_eq!(run(&mut book, "o1", json!([{ "op": "revise", "target": target, "field": field, "value": value }])).unwrap_err().code, code, "{target} {field}");
    }
}

/// The plan with an answered question that has two versions.
fn answered() -> Book {
    let mut book = plan();
    book.ask(Ask { node_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    book.answer("why", Some("Reason"), Some("Because."), None);
    assert!(book.edit_answer("why", "Because of freight.", "5"));
    book
}

fn versions(book: &Book) -> Vec<String> {
    book.versions("why").into_iter().map(read::version).collect()
}

#[test]
fn an_older_version_can_be_shown_or_become_a_card() {
    let mut book = answered();
    let old = versions(&book)[0].clone();
    let fork = run(&mut book, "o1", json!([{ "op": "fork", "id": "why", "version": old, "text": "Because, probably.", "alias": "f" }, { "op": "link", "source": "f", "target": "why" }])).unwrap();
    let id = fork["aliases"]["f"].as_str().unwrap();
    assert_eq!((fork["status"].as_str(), book.nodes[id].parent_id.as_deref(), book.nodes[id].title.as_str()), (Some("saved"), Some("east"), "Reason"));
    assert_eq!(book.nodes[id].extension("derived_from"), &json!({ "id": "why", "version": old }));
    assert_eq!(run(&mut book, "o2", json!([{ "op": "version", "id": "why", "version": old }])).unwrap()["status"], "needs_confirmation");
    book.approve("o2", "now").unwrap();
    assert_eq!((book.nodes["why"].markdown.as_str(), book.versions("why").len()), ("Because.", 2));
    let mut book = reopen(&book);
    book.undo_for_person("o2").unwrap();
    assert_eq!(book.nodes["why"].markdown, "Because of freight.");
    for action in [json!({ "op": "version", "id": "why", "version": "none" }), json!({ "op": "fork", "id": "why", "version": "none", "text": "x" })] {
        assert_eq!(run(&mut book, "o3", json!([action])).unwrap_err().code, "missing_source");
    }
}

#[test]
fn a_question_and_its_passage_wait_for_the_person() {
    let mut book = answered();
    let actions = json!([{ "op": "revise", "target": "why", "field": "question", "value": "Why so cheap?" }, { "op": "reanchor", "id": "why", "quote": "18" }, { "op": "revise", "target": "why", "field": "instruction", "value": "Be brief." }]);
    assert_eq!(run(&mut book, "o1", actions).unwrap()["status"], "needs_confirmation");
    book.approve("o1", "now").unwrap();
    let origin = &book.nodes["why"].origin;
    assert_eq!((&origin["question"], &origin["selected_text"], &origin["instruction"]), (&json!("Why so cheap?"), &json!("18"), &json!("Be brief.")));
    let root = book.root_id.clone();
    assert_eq!(run(&mut book, "o2", json!([{ "op": "reanchor", "id": root, "quote": "x" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn a_margin_note_gets_a_card_of_its_own() {
    let mut book = plan();
    let note = run(&mut book, "o1", json!([{ "op": "add", "kind": "note", "text": "Check", "parent": "east", "dock": true }])).unwrap()["added"][0].clone();
    let id = note.as_str().unwrap();
    assert_eq!(run(&mut book, "o2", json!([{ "op": "undock", "id": id, "x": 5, "y": 6 }])).unwrap()["status"], "saved");
    assert!(!book.nodes[id].is_docked() && book.nodes[id].position == (5., 6.));
    assert_eq!(run(&mut book, "o3", json!([{ "op": "undock", "id": id, "x": 5, "y": 6 }])).unwrap_err().code, "invalid_action");
}

#[test]
fn a_quiz_is_answered_only_with_the_person() {
    let mut book = Book::new("Quiz", "```check id=sum1\n{\"question\":\"2 + 2?\",\"options\":[\"3\",\"4\"],\"answer\":1}\n```", None);
    let root = book.root_id.clone();
    assert_eq!(run(&mut book, "o1", json!([{ "op": "quiz", "id": root, "block": "sum1", "option": 1 }])).unwrap()["status"], "needs_confirmation");
    book.approve("o1", "now").unwrap();
    assert_eq!(book.nodes[&root].extension("learn")["sum1"]["last"], json!({ "option": 1, "correct": true }));
    for action in [json!({ "op": "quiz", "id": root, "block": "sum1", "option": 2 }), json!({ "op": "quiz", "id": root, "block": "none" })] {
        assert_eq!(run(&mut book, "o2", json!([action])).unwrap_err().code, "missing_source");
    }
}

#[test]
fn an_agent_writes_a_draft_only_where_the_person_has_none() {
    let mut book = answered();
    let draft = |field: &str, text: &str| json!([{ "op": "draft", "id": "why", "field": field, "text": text }]);
    run(&mut book, "o1", draft("followup", "And freight?")).unwrap();
    run(&mut book, "o2", draft("question", "Why so cheap?")).unwrap();
    let mut book = reopen(&book);
    assert_eq!((book.unsent(Field::Below("why")), book.draft("why")), ("And freight?", Some("Why so cheap?")));
    assert_eq!(run(&mut book, "o3", draft("followup", "x")).unwrap_err().code, "busy");
    assert_eq!(run(&mut book, "o3", draft("question", "x")).unwrap_err().code, "busy");
    book.undo_for_person("o1").unwrap();
    assert_eq!((book.unsent(Field::Below("why")), book.draft("why")), ("", Some("Why so cheap?")));
    book.set_draft("why", Some("My own words"));
    assert_eq!(book.undo_for_person("o2").unwrap_err().code, "conflict");
    assert_eq!(run(&mut book, "o4", json!([{ "op": "draft", "id": "east", "field": "question", "text": "x" }])).unwrap_err().code, "invalid_action");
}

#[test]
fn an_image_joins_a_question_with_the_person() {
    let mut book = answered();
    let attach = |id: &str, name: &str| json!([{ "op": "attach", "id": id, "name": name }]);
    assert_eq!(run(&mut book, "o1", attach("why", "a.png")).unwrap()["status"], "needs_confirmation");
    book.approve("o1", "now").unwrap();
    assert_eq!(book.nodes["why"].origin["attachment_assets"], json!(["a.png"]));
    for (id, name) in [("east", "a.png"), ("why", "a.pdf"), ("why", "../a.png")] {
        assert_eq!(run(&mut book, "o2", attach(id, name)).unwrap_err().code, "invalid_action");
    }
}

#[test]
fn a_branch_is_arranged_while_an_answer_arrives_in_it_and_undo_keeps_the_answer() {
    let mut book = plan();
    book.ask(Ask { node_id: "why".into(), parent_id: Some("east".into()), question: "Tidy this branch".into(), is_followup: true, position: (600., 900.), ..Default::default() }, "9").unwrap();
    book.live.answering.insert("why".into());
    let place = book.nodes["why"].position;
    run(&mut book, "o1", json!([{ "op": "move", "id": "east", "dx": 5, "dy": 0, "scope": "branch" }, { "op": "fold", "id": "east", "closed": true, "scope": "branch" }])).unwrap();
    assert!(book.nodes["why"].position != place && book.nodes["why"].collapsed);
    // Words and cards wait until the answer is there.
    for action in [json!({ "op": "remove", "id": "east" }), json!({ "op": "revise", "target": "why", "field": "question", "value": "x" }), json!({ "op": "reparent", "id": "why", "parent": "west" })] {
        assert_eq!(run(&mut book, "o2", json!([action])).unwrap_err().code, "busy");
    }
    book.live.answering.clear();
    book.answer("why", None, Some("Done."), None);
    let mut moved = book.clone();
    book.undo_for_person("o1").unwrap();
    assert_eq!((book.nodes["why"].markdown.as_str(), book.nodes["why"].is_pending, book.nodes["why"].position, book.nodes["why"].collapsed), ("Done.", false, place, false));
    moved.update("why", Update { position: Some((1., 1.)), ..Default::default() });
    assert_eq!(moved.undo_for_person("o1").unwrap_err().code, "conflict", "the person moved it since");
}

#[test]
fn undo_waits_while_the_person_works_on_a_card_of_the_change() {
    let mut book = plan();
    let id = run(&mut book, "o1", json!([{ "op": "add", "text": "New", "parent": "east" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    book.live.busy.insert(id.clone());
    let before = book.clone();
    assert_eq!(run(&mut book, "o2", json!([{ "op": "undo", "operation": "o1" }])).unwrap_err().code, "busy");
    assert_eq!(book.undo_for_person("o1").unwrap_err().code, "busy");
    assert_eq!(book, before);
    book.live.busy.clear();
    assert!(run(&mut book, "o2", json!([{ "op": "undo", "operation": "o1" }])).is_ok() && !book.nodes.contains_key(&id));
}

/// Runs a call that waits for the person, who agrees.
fn agreed(book: &mut Book, operation: &str, actions: Value) {
    run(book, operation, actions).unwrap();
    book.approve(operation, "now").unwrap();
}

#[test]
fn undo_never_brings_a_card_back_without_its_parent_or_a_connection_without_its_end() {
    let mut book = plan();
    agreed(&mut book, "o1", json!([{ "op": "remove", "id": "freight" }]));
    agreed(&mut book, "o2", json!([{ "op": "remove", "id": "east" }]));
    let before = book.clone();
    assert_eq!(book.undo_for_person("o1").unwrap_err().code, "conflict");
    assert_eq!(book, before);
    // In the right order, both come back.
    book.undo_for_person("o2").unwrap();
    book.undo_for_person("o1").unwrap();
    assert!(book.nodes.contains_key("freight"));
    let mut book = plan();
    run(&mut book, "o1", json!([{ "op": "link", "source": "freight", "target": "west" }])).unwrap();
    agreed(&mut book, "o2", json!([{ "op": "remove", "id": "freight" }]));
    agreed(&mut book, "o3", json!([{ "op": "remove", "id": "west" }]));
    assert_eq!(book.undo_for_person("o2").unwrap_err().code, "conflict");
    // The old parent of a card that was moved goes away too.
    let mut book = plan();
    agreed(&mut book, "o1", json!([{ "op": "reparent", "id": "freight", "parent": "west" }]));
    agreed(&mut book, "o2", json!([{ "op": "remove", "id": "east" }]));
    assert_eq!(book.undo_for_person("o1").unwrap_err().code, "conflict");
}

#[test]
fn undo_never_replaces_a_title_of_the_canvas_that_came_later() {
    let mut book = plan();
    agreed(&mut book, "o1", json!([{ "op": "rename_book", "title": "Bids" }]));
    let mut unchanged = reopen(&book);
    unchanged.undo_for_person("o1").unwrap();
    assert_eq!(unchanged.title, "Plan");
    book.title = "Final bids".into();
    for mut book in [reopen(&book), book] {
        assert_eq!(book.undo_for_person("o1").unwrap_err().code, "conflict");
        assert_eq!(reopen(&book).title, "Final bids");
    }
}

#[test]
fn undo_never_takes_away_a_card_that_a_later_connection_leads_to() {
    let mut book = plan();
    let id = run(&mut book, "o1", json!([{ "op": "add", "text": "New" }])).unwrap()["added"][0].as_str().unwrap().to_string();
    run(&mut book, "o2", json!([{ "op": "link", "source": "west", "target": id }])).unwrap();
    assert_eq!(book.undo_for_person("o1").unwrap_err().code, "conflict");
    assert_eq!(reopen(&book).undo_for_person("o1").unwrap_err().code, "conflict");
}
