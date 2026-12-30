use super::*;
use crate::book::{New, Update, change::change, json_canvas, tools};

/// A plan of a person with two bids, a note below one of them, and a connection from another app.
fn plan() -> Book {
    let mut book = Book::new("Plan", "Choose a bid.", None);
    let root = book.root_id.clone();
    for (id, parent) in [("east", root.as_str()), ("west", root.as_str()), ("freight", "east")] {
        book.create(New { id: id.into(), parent_id: Some(parent.into()), title: Some(id.into()), markdown: format!("The {id} bid."), ..Default::default() }, id).unwrap();
    }
    let mut book = reopen(&book);
    book.edges_mut().push(json!({ "id": "see", "fromNode": "freight", "toNode": "west", "label": "see" }));
    book
}

fn reopen(book: &Book) -> Book {
    json_canvas::read(json_canvas::write(book, &book.updated_at)).unwrap()
}

fn call(book: &Book, operation: &str, actions: Value) -> Value {
    json!({ "book": book.id, "revision": book.revision(), "operation_id": operation, "actions": actions })
}

fn run(book: &mut Book, operation: &str, actions: Value) -> Value {
    let args = call(book, operation, actions);
    assert_eq!(tools::check("change", &args), Some(Ok(())));
    change(book, &args, "Codex", "now").unwrap_or_else(|refusal| refusal.write())
}

fn step(title: &str, before: &str, after: &str) -> Step {
    Step { title: title.into(), before: before.into(), after: after.into() }
}

#[test]
fn everything_that_takes_something_away_waits_for_the_person() {
    for action in [
        json!({ "op": "edit", "id": "east", "text": "x" }),
        json!({ "op": "rename", "id": "east", "title": "x" }),
        json!({ "op": "remove", "id": "east" }),
        json!({ "op": "unlink", "edge": "see" }),
        json!({ "op": "reparent", "id": "freight", "parent": "west" }),
        json!({ "op": "rename_book", "title": "x" }),
    ] {
        let mut book = plan();
        let before = book.revision();
        // An action that would be fine alone waits with the other one.
        let result = run(&mut book, "o1", json!([{ "op": "add", "text": "New" }, action.clone()]));
        assert_eq!((&result["status"], book.revision()), (&json!("needs_confirmation"), before), "{action}");
        assert!(book.preview("o1").unwrap().len() >= 2);
        assert!(book.approve("o1", "now").is_ok());
        assert!(book.proposals().is_empty() && book.nodes.contains_key(&book.root_id));
    }
}

#[test]
fn the_person_sees_the_words_before_and_after() {
    let mut book = plan();
    run(&mut book, "o1", json!([
        { "op": "edit", "id": "west", "text": "The west bid is 25." }, { "op": "rename", "id": "west", "title": "West" }, { "op": "remove", "id": "east" },
        { "op": "add", "text": "Done", "title": "Sum" }, { "op": "move", "id": "west", "dx": 1, "dy": 1 },
    ]));
    let steps = book.preview("o1").unwrap();
    let expected = [step("Remove “east”", "The east bid.", ""), step("Rename “west”", "west", "West"), step("Rewrite “West”", "The west bid.", "The west bid is 25."), step("Remove “freight”", "The freight bid.", ""), step("Add “Sum”", "", "Done")];
    assert_eq!(steps, expected);
    run(&mut book, "o2", json!([{ "op": "unlink", "edge": "see" }, { "op": "reparent", "id": "freight", "parent": "west" }, { "op": "rename_book", "title": "Bids" }, { "op": "move", "id": "east", "dx": 1, "dy": 1 }]));
    let expected = [step("Rename the canvas", "Plan", "Bids"), step("Put “freight” below another card", "“east”", "“west”"), step("Remove the connection from “freight” to “west”", "", "see"), step("Arrange a card", "", "")];
    assert_eq!(book.preview("o2").unwrap(), expected);
}

#[test]
fn a_change_that_waits_is_still_there_after_reopening() {
    let mut book = plan();
    let args = call(&book, "o1", json!([{ "op": "edit", "id": "east", "text": "18 before freight" }]));
    change(&mut book, &args, "Codex", "now").unwrap();
    let mut book = reopen(&book);
    assert_eq!(change(&mut book, &args, "Codex", "now").unwrap()["status"], "needs_confirmation");
    assert_eq!(run(&mut book, "o1", json!([{ "op": "tidy", "id": "east" }]))["error"], "invalid_action");
    assert_eq!(book.approve("o1", "now").unwrap(), ["east"]);
    assert_eq!(book.nodes["east"].markdown, "18 before freight");
    let mut book = reopen(&book);
    let heard = change(&mut book, &args, "Codex", "now").unwrap();
    assert_eq!((&heard["status"], &heard["duplicate"]), (&json!("saved"), &json!(true)));
    assert_eq!(book.approve("o1", "now").unwrap_err().code, "missing_source", "nothing is applied twice");
    // The words are the person's now, and so is the choice to go back.
    assert_eq!(run(&mut book, "o2", json!([{ "op": "edit", "id": "east", "text": "x" }]))["status"], "needs_confirmation");
    assert_eq!(run(&mut book, "o3", json!([{ "op": "undo", "operation": "o1" }]))["status"], "needs_confirmation");
    book.approve("o3", "now").unwrap();
    assert_eq!(book.nodes["east"].markdown, "The east bid.");
}

#[test]
fn a_change_that_the_person_does_not_want_goes_away() {
    let mut book = plan();
    let args = call(&book, "o1", json!([{ "op": "remove", "id": "east" }]));
    change(&mut book, &args, "Codex", "now").unwrap();
    book.discard("o1", "now");
    assert!(book.proposals().is_empty() && book.nodes.contains_key("east"));
    assert_eq!(change(&mut book, &args, "Codex", "now").unwrap()["status"], "discarded");
    assert!(book.preview("o1").is_err());
}

#[test]
fn the_person_is_asked_again_when_a_card_has_changed() {
    let mut book = plan();
    run(&mut book, "o1", json!([{ "op": "remove", "id": "east" }]));
    // The new card below is in the branch, and nobody showed it to the person.
    book.create(New { id: "mine".into(), parent_id: Some("freight".into()), markdown: "My words".into(), ..Default::default() }, "9").unwrap();
    assert_eq!(book.approve("o1", "now").unwrap_err().code, "conflict");
    assert!(book.preview("o1").unwrap().contains(&step("Remove “Answer”", "My words", "")) && book.nodes.contains_key("mine"));
    book.live.busy.insert("mine".into());
    assert_eq!(book.approve("o1", "now").unwrap_err().code, "busy");
    book.live.busy.clear();
    // A change elsewhere does not matter.
    book.update("west", Update { position: Some((1., 1.)), ..Default::default() });
    assert_eq!(book.approve("o1", "now").unwrap().len(), 3);
}

#[test]
fn a_removed_branch_comes_back_with_its_connections_and_unsent_words() {
    let mut book = plan();
    book.set_unsent(crate::book::versions::Field::Below("freight"), "half a question");
    run(&mut book, "o1", json!([{ "op": "remove", "id": "east" }]));
    book.approve("o1", "now").unwrap();
    let mut book = reopen(&book);
    assert!(!book.nodes.contains_key("freight") && book.references().next().is_none());
    book.undo_for_person("o1").unwrap();
    assert_eq!(book.nodes["freight"].parent_id.as_deref(), Some("east"));
    assert_eq!((book.references().count(), book.unsent(crate::book::versions::Field::Below("freight"))), (1, "half a question"));
    let root = book.root_id.clone();
    assert_eq!(run(&mut book, "o2", json!([{ "op": "remove", "id": root }]))["error"], "invalid_action");
}

#[test]
fn a_card_stays_below_its_new_parent_after_reopening() {
    let mut book = plan();
    run(&mut book, "o1", json!([{ "op": "reparent", "id": "freight", "parent": "west" }]));
    book.approve("o1", "now").unwrap();
    let free = json!({ "nodes": [json!({ "id": "a", "type": "text", "text": "a", "x": 0, "y": 0, "width": 9, "height": 9 }), json!({ "id": "b", "type": "text", "text": "b", "x": 0, "y": 0, "width": 9, "height": 9 }), json!({ "id": "c", "type": "text", "text": "c", "x": 0, "y": 0, "width": 9, "height": 9 })],
        "edges": [json!({ "id": "1", "fromNode": "a", "toNode": "c" }), json!({ "id": "2", "fromNode": "a", "toNode": "b" }), json!({ "id": "3", "fromNode": "b", "toNode": "c" })] });
    let mut other = json_canvas::read(free).unwrap();
    run(&mut other, "o1", json!([{ "op": "reparent", "id": "c", "parent": "b" }]));
    other.approve("o1", "now").unwrap();
    for (book, id, parent, links) in [(&book, "freight", "west", 1), (&reopen(&book), "freight", "west", 1), (&other, "c", "b", 1), (&reopen(&other), "c", "b", 1)] {
        assert_eq!((book.nodes[id].parent_id.as_deref(), book.references().count()), (Some(parent), links));
    }
    assert_eq!(run(&mut book, "o2", json!([{ "op": "reparent", "id": "west", "parent": "freight" }]))["error"], "invalid_action", "a card cannot be below itself");
}

#[test]
fn only_a_few_changes_wait() {
    let mut book = plan();
    for step in 0..MOST {
        assert_eq!(run(&mut book, &format!("o{step}"), json!([{ "op": "rename_book", "title": "x" }]))["status"], "needs_confirmation");
    }
    assert_eq!(run(&mut book, "more", json!([{ "op": "rename_book", "title": "x" }]))["error"], "busy");
    book.forget_agents();
    assert!(book.proposals().is_empty(), "a file from elsewhere suggests nothing");
}

#[test]
fn the_person_sees_every_field_that_changes() {
    let mut book = plan();
    book.ask(crate::book::Ask { node_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    book.answer("why", Some("Reason"), Some("```check id=sum1\n{\"question\":\"2 + 2?\",\"options\":[\"3\",\"4\"],\"answer\":1}\n```"), None);
    run(&mut book, "o1", json!([
        { "op": "revise", "target": "why", "field": "instruction", "value": "Be brief." },
        { "op": "revise", "target": "why", "field": "base_url", "value": "https://a.example/" },
        { "op": "revise", "target": "why", "field": "color", "value": "2" },
        { "op": "quiz", "id": "why", "block": "sum1", "option": 1 },
        { "op": "reanchor", "id": "why", "quote": "east" },
        { "op": "revise", "target": "see", "field": "label", "value": "compares" },
        { "op": "revise", "target": "see", "field": "toEnd", "value": "none" },
    ]));
    let expected = [
        step("Change the color of “Reason”", "", "2"),
        step("Change the instruction of “Reason”", "", "Be brief."),
        step("Change the passage of “Reason”", "", "east"),
        step("Change the base address of “Reason”", "", "https://a.example/"),
        step("Change the quiz of “Reason”", "", "sum1: option 2"),
        step("Change a connection", "“freight” to “west”, see", "“freight” to “west”, compares, toEnd none"),
    ];
    assert_eq!(book.preview("o1").unwrap(), expected);
    run(&mut book, "o2", json!([{ "op": "revise", "target": "why", "field": "question", "value": "Why so cheap?" }]));
    assert_eq!(book.preview("o2").unwrap(), [step("Rename “Reason”", "Reason", "Why so cheap?"), step("Change the question of “Why so cheap?”", "Why?", "Why so cheap?")]);
}

#[test]
fn what_only_the_app_can_do_waits_for_the_person_too() {
    let mut book = plan();
    let suggest = |book: &mut Book, operation: &str, action: Value| {
        let args = json!({ "book": book.id, "operation_id": operation, "action": action });
        assert_eq!(tools::check("app", &args), Some(Ok(())), "{args}");
        book.propose_for_app(&args, "Codex").unwrap_or_else(|refusal| refusal.write())
    };
    let ask = json!({ "op": "ask", "parent": "east", "question": "Per ton?", "quote": "east bid" });
    for (operation, action, title, after) in [
        ("a", ask.clone(), "Ask the model about “east”", "“east bid”\nPer ton?"),
        ("b", json!({ "op": "regenerate", "id": "east" }), "Ask “east” again", ""),
        ("c", json!({ "op": "regenerate", "id": "east", "scope": "siblings" }), "Ask “east” and every question about the same document again", ""),
        ("d", json!({ "op": "regenerate", "id": "east", "scope": "branch" }), "Ask “east” and every question below it again", ""),
        ("e", json!({ "op": "regenerate", "id": "east", "scope": "tree" }), "Ask every question of this canvas again", ""),
        ("f", json!({ "op": "stop", "id": "east" }), "Stop the answer to “east”", ""),
        ("g", json!({ "op": "retry", "id": "east" }), "Try “east” again", ""),
        ("h", json!({ "op": "retry", "id": "east", "text_only": true }), "Try “east” again without its pictures", ""),
        ("i", json!({ "op": "convert_note", "id": "east" }), "Ask the note “east”", "The east bid."),
        ("j", json!({ "op": "pdf", "id": "east", "do": "convert" }), "Write the text of “east” with a model", ""),
        ("k", json!({ "op": "pdf", "id": "east", "do": "stop" }), "Stop writing the text of “east”", ""),
        ("l", json!({ "op": "allow_pictures", "id": "east" }), "Load web images in “east”", ""),
        ("m", json!({ "op": "reload" }), "Read the file of this canvas again", ""),
        ("n", json!({ "op": "save_as", "path": "/tmp/plan.canvas" }), "Save this canvas to another file", "/tmp/plan.canvas"),
    ] {
        assert_eq!(suggest(&mut book, operation, action.clone())["status"], "needs_confirmation");
        assert_eq!(book.preview(operation).unwrap(), [step(title, "", after)]);
        let mut again = reopen(&book);
        assert_eq!(again.take_for_app(operation, "now"), Some(action.clone()));
        assert_eq!(again.take_for_app(operation, "now"), None, "it happens once");
        assert_eq!(suggest(&mut again, operation, action)["status"], "agreed");
        book.discard(operation, "now");
    }
    assert_eq!(suggest(&mut book, "a", ask)["status"], "discarded");
    assert_eq!(suggest(&mut book, "o", json!({ "op": "stop", "id": "north" }))["error"], "missing_source");
    assert_eq!(suggest(&mut book, "o", json!({ "op": "ask", "parent": "east", "question": "?", "quote": "west" }))["error"], "missing_source");
    // A change of cards is nothing for the app.
    run(&mut book, "p", json!([{ "op": "remove", "id": "east" }]));
    assert_eq!(book.take_for_app("p", "now"), None);
}

#[test]
fn an_agreed_undo_waits_while_the_person_works_on_its_card() {
    let mut book = plan();
    run(&mut book, "o1", json!([{ "op": "edit", "id": "west", "text": "x" }]));
    book.approve("o1", "now").unwrap();
    assert_eq!(run(&mut book, "o2", json!([{ "op": "undo", "operation": "o1" }]))["status"], "needs_confirmation");
    book.live.busy.insert("west".into());
    assert_eq!(book.approve("o2", "now").unwrap_err().code, "busy");
    assert_eq!(book.nodes["west"].markdown, "x");
    book.live.busy.clear();
    book.approve("o2", "now").unwrap();
    assert_eq!(book.nodes["west"].markdown, "The west bid.");
}

#[test]
fn an_answer_that_arrives_below_a_card_is_not_removed_unseen() {
    let mut book = plan();
    book.ask(crate::book::Ask { node_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "9").unwrap();
    run(&mut book, "o1", json!([{ "op": "remove", "id": "east" }]));
    book.answer("why", None, Some("Because."), None);
    assert_eq!(book.approve("o1", "now").unwrap_err().code, "conflict");
}
