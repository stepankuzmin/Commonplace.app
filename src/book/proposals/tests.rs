use super::*;
use crate::book::{New, Update, change::change, state, tools};

/// A plan of a person with two bids, a note below one of them, and a connection from another app.
fn plan() -> Canvas {
    let mut canvas = Canvas::new("Plan", "Choose a bid.", None);
    let root = canvas.root_id.clone();
    for (id, parent) in [("east", root.as_str()), ("west", root.as_str()), ("freight", "east")] {
        canvas.create(New { id: id.into(), parent_id: Some(parent.into()), title: Some(id.into()), markdown: format!("The {id} bid."), ..Default::default() }, id).unwrap();
    }
    let mut canvas = reopen(&canvas);
    canvas.edges_mut().push(json!({ "id": "see", "fromNode": "freight", "toNode": "west", "label": "see" }));
    canvas
}

fn reopen(canvas: &Canvas) -> Canvas {
    state::read(state::write(canvas, &canvas.updated_at)).unwrap()
}

fn call(canvas: &Canvas, operation: &str, actions: Value) -> Value {
    json!({ "canvas": canvas.id, "revision": canvas.revision(), "operation_id": operation, "actions": actions })
}

fn run(canvas: &mut Canvas, operation: &str, actions: Value) -> Value {
    let args = call(canvas, operation, actions);
    assert_eq!(tools::check("change", &args), Some(Ok(())));
    change(canvas, &args, "Codex", "now").unwrap_or_else(|refusal| refusal.write())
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
        json!({ "op": "rename_canvas", "title": "x" }),
    ] {
        let mut canvas = plan();
        let before = canvas.revision();
        // An action that would be fine alone waits with the other one.
        let result = run(&mut canvas, "o1", json!([{ "op": "add", "text": "New" }, action.clone()]));
        assert_eq!((&result["status"], canvas.revision()), (&json!("needs_confirmation"), before), "{action}");
        assert!(canvas.preview("o1").unwrap().len() >= 2);
        assert!(canvas.approve("o1", "now").is_ok());
        assert!(canvas.proposals().is_empty() && canvas.documents.contains_key(&canvas.root_id));
    }
}

#[test]
fn a_change_that_waited_under_the_old_names_of_the_tools_still_waits() {
    let mut canvas = plan();
    let actions = json!([{ "op": "rename_canvas", "title": "Bids" }, { "op": "collapse", "id": "east", "closed": true }]);
    let args = call(&canvas, "o1", actions.clone());
    run(&mut canvas, "o1", actions);
    for (operation, action) in [("o2", json!({ "op": "rewrite", "id": "east" })), ("o3", json!({ "op": "pdf", "id": "east", "do": "transcribe" }))] {
        canvas.propose_for_app(&json!({ "canvas": canvas.id, "operation_id": operation, "action": action }), "Codex").unwrap();
    }
    let new = state::write(&canvas, &canvas.updated_at).to_string();
    let names = [("\"canvas\":\"", "\"book\":\""), ("rename_canvas", "rename_book"), ("\"op\":\"collapse\"", "\"op\":\"fold\""), ("\"rewrite\"", "\"regenerate\""), ("\"transcribe\"", "\"convert\"")];
    let old = names.iter().fold(new.clone(), |file, (now, before)| {
        assert!(file.contains(now), "{now}");
        file.replace(now, before)
    });

    let mut canvas = state::read(serde_json::from_str(&old).unwrap()).unwrap();
    assert_eq!(state::write(&canvas, &canvas.updated_at).to_string(), new);
    assert_eq!(change(&mut canvas, &args, "Codex", "now").unwrap()["status"], "needs_confirmation");
    canvas.approve("o1", "now").unwrap();
    assert!(canvas.title == "Bids" && canvas.documents["east"].collapsed);
}

#[test]
fn the_person_sees_the_words_before_and_after() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([
        { "op": "edit", "id": "west", "text": "The west bid is 25." }, { "op": "rename", "id": "west", "title": "West" }, { "op": "remove", "id": "east" },
        { "op": "add", "text": "Done", "title": "Sum" }, { "op": "move", "id": "west", "dx": 1, "dy": 1 },
    ]));
    let steps = canvas.preview("o1").unwrap();
    let expected = [step("Remove “east”", "The east bid.", ""), step("Rename “west”", "west", "West"), step("Rewrite “West”", "The west bid.", "The west bid is 25."), step("Remove “freight”", "The freight bid.", ""), step("Add “Sum”", "", "Done")];
    assert_eq!(steps, expected);
    run(&mut canvas, "o2", json!([{ "op": "unlink", "edge": "see" }, { "op": "reparent", "id": "freight", "parent": "west" }, { "op": "rename_canvas", "title": "Bids" }, { "op": "move", "id": "east", "dx": 1, "dy": 1 }]));
    let expected = [step("Rename the canvas", "Plan", "Bids"), step("Put “freight” below another card", "“east”", "“west”"), step("Remove the connection from “freight” to “west”", "", "see"), step("Arrange a card", "", "")];
    assert_eq!(canvas.preview("o2").unwrap(), expected);
}

#[test]
fn a_change_that_waits_is_still_there_after_reopening() {
    let mut canvas = plan();
    let args = call(&canvas, "o1", json!([{ "op": "edit", "id": "east", "text": "18 before freight" }]));
    change(&mut canvas, &args, "Codex", "now").unwrap();
    let mut canvas = reopen(&canvas);
    assert_eq!(change(&mut canvas, &args, "Codex", "now").unwrap()["status"], "needs_confirmation");
    assert_eq!(run(&mut canvas, "o1", json!([{ "op": "tidy", "id": "east" }]))["error"], "invalid_action");
    assert_eq!(canvas.approve("o1", "now").unwrap(), ["east"]);
    assert_eq!(canvas.documents["east"].markdown, "18 before freight");
    let mut canvas = reopen(&canvas);
    let heard = change(&mut canvas, &args, "Codex", "now").unwrap();
    assert_eq!((&heard["status"], &heard["duplicate"]), (&json!("saved"), &json!(true)));
    assert_eq!(canvas.approve("o1", "now").unwrap_err().code, "missing_source", "nothing is applied twice");
    // The words are the person's now, and so is the choice to go back.
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "edit", "id": "east", "text": "x" }]))["status"], "needs_confirmation");
    assert_eq!(run(&mut canvas, "o3", json!([{ "op": "undo", "operation": "o1" }]))["status"], "needs_confirmation");
    canvas.approve("o3", "now").unwrap();
    assert_eq!(canvas.documents["east"].markdown, "The east bid.");
}

#[test]
fn a_change_that_the_person_does_not_want_goes_away() {
    let mut canvas = plan();
    let args = call(&canvas, "o1", json!([{ "op": "remove", "id": "east" }]));
    change(&mut canvas, &args, "Codex", "now").unwrap();
    canvas.discard("o1", "now");
    assert!(canvas.proposals().is_empty() && canvas.documents.contains_key("east"));
    assert_eq!(change(&mut canvas, &args, "Codex", "now").unwrap()["status"], "discarded");
    assert!(canvas.preview("o1").is_err());
}

#[test]
fn the_person_is_asked_again_when_a_card_has_changed() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "remove", "id": "east" }]));
    // The new card below is in the branch, and nobody showed it to the person.
    canvas.create(New { id: "mine".into(), parent_id: Some("freight".into()), markdown: "My words".into(), ..Default::default() }, "9").unwrap();
    assert_eq!(canvas.approve("o1", "now").unwrap_err().code, "conflict");
    assert!(canvas.preview("o1").unwrap().contains(&step("Remove “Answer”", "My words", "")) && canvas.documents.contains_key("mine"));
    canvas.live.busy.insert("mine".into());
    assert_eq!(canvas.approve("o1", "now").unwrap_err().code, "busy");
    canvas.live.busy.clear();
    // A change elsewhere does not matter.
    canvas.update("west", Update { position: Some((1., 1.)), ..Default::default() });
    assert_eq!(canvas.approve("o1", "now").unwrap().len(), 3);
}

#[test]
fn a_removed_branch_comes_back_with_its_connections_and_unsent_words() {
    let mut canvas = plan();
    canvas.set_unsent(crate::book::versions::Field::Below("freight"), "half a question");
    run(&mut canvas, "o1", json!([{ "op": "remove", "id": "east" }]));
    canvas.approve("o1", "now").unwrap();
    let mut canvas = reopen(&canvas);
    assert!(!canvas.documents.contains_key("freight") && canvas.references().next().is_none());
    canvas.undo_for_person("o1").unwrap();
    assert_eq!(canvas.documents["freight"].parent_id.as_deref(), Some("east"));
    assert_eq!((canvas.references().count(), canvas.unsent(crate::book::versions::Field::Below("freight"))), (1, "half a question"));
    let root = canvas.root_id.clone();
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "remove", "id": root }]))["error"], "invalid_action");
}

#[test]
fn a_card_stays_below_its_new_parent_after_reopening() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "reparent", "id": "freight", "parent": "west" }]));
    canvas.approve("o1", "now").unwrap();
    let free = json!({ "nodes": [json!({ "id": "a", "type": "text", "text": "a", "x": 0, "y": 0, "width": 9, "height": 9 }), json!({ "id": "b", "type": "text", "text": "b", "x": 0, "y": 0, "width": 9, "height": 9 }), json!({ "id": "c", "type": "text", "text": "c", "x": 0, "y": 0, "width": 9, "height": 9 })],
        "edges": [json!({ "id": "1", "fromNode": "a", "toNode": "c" }), json!({ "id": "2", "fromNode": "a", "toNode": "b" }), json!({ "id": "3", "fromNode": "b", "toNode": "c" })] });
    let mut other = state::read(free).unwrap();
    run(&mut other, "o1", json!([{ "op": "reparent", "id": "c", "parent": "b" }]));
    other.approve("o1", "now").unwrap();
    for (canvas, id, parent, links) in [(&canvas, "freight", "west", 1), (&reopen(&canvas), "freight", "west", 1), (&other, "c", "b", 1), (&reopen(&other), "c", "b", 1)] {
        assert_eq!((canvas.documents[id].parent_id.as_deref(), canvas.references().count()), (Some(parent), links));
    }
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "reparent", "id": "west", "parent": "freight" }]))["error"], "invalid_action", "a card cannot be below itself");
}

#[test]
fn only_a_few_changes_wait() {
    let mut canvas = plan();
    for step in 0..MOST {
        assert_eq!(run(&mut canvas, &format!("o{step}"), json!([{ "op": "rename_canvas", "title": "x" }]))["status"], "needs_confirmation");
    }
    assert_eq!(run(&mut canvas, "more", json!([{ "op": "rename_canvas", "title": "x" }]))["error"], "busy");
    let canvas = state::Saved::from_file(state::write(&canvas, &canvas.updated_at)).open().unwrap();
    assert!(canvas.proposals().is_empty(), "a file from elsewhere suggests nothing");
}

#[test]
fn the_person_sees_every_field_that_changes() {
    let mut canvas = plan();
    canvas.ask(crate::book::Ask { document_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "4").unwrap();
    canvas.answer("why", Some("Reason"), Some("```check id=sum1\n{\"question\":\"2 + 2?\",\"options\":[\"3\",\"4\"],\"answer\":1}\n```"), None);
    run(&mut canvas, "o1", json!([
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
    assert_eq!(canvas.preview("o1").unwrap(), expected);
    run(&mut canvas, "o2", json!([{ "op": "revise", "target": "why", "field": "question", "value": "Why so cheap?" }]));
    assert_eq!(canvas.preview("o2").unwrap(), [step("Rename “Reason”", "Reason", "Why so cheap?"), step("Change the question of “Why so cheap?”", "Why?", "Why so cheap?")]);
}

#[test]
fn what_only_the_app_can_do_waits_for_the_person_too() {
    let mut canvas = plan();
    let suggest = |canvas: &mut Canvas, operation: &str, action: Value| {
        let args = json!({ "canvas": canvas.id, "operation_id": operation, "action": action });
        assert_eq!(tools::check("app", &args), Some(Ok(())), "{args}");
        canvas.propose_for_app(&args, "Codex").unwrap_or_else(|refusal| refusal.write())
    };
    let ask = json!({ "op": "ask", "parent": "east", "question": "Per ton?", "quote": "east bid" });
    for (operation, action, title, after) in [
        ("a", ask.clone(), "Ask the model about “east”", "“east bid”\nPer ton?"),
        ("b", json!({ "op": "rewrite", "id": "east" }), "Rewrite the answer “east”", ""),
        ("c", json!({ "op": "rewrite", "id": "east", "scope": "siblings" }), "Rewrite the answer “east” and every other one about the same document", ""),
        ("d", json!({ "op": "rewrite", "id": "east", "scope": "branch" }), "Rewrite the answer “east” and every one below it", ""),
        ("e", json!({ "op": "rewrite", "id": "east", "scope": "tree" }), "Rewrite every answer of this canvas", ""),
        ("f", json!({ "op": "stop", "id": "east" }), "Stop the answer to “east”", ""),
        ("g", json!({ "op": "retry", "id": "east" }), "Retry “east”", ""),
        ("h", json!({ "op": "retry", "id": "east", "text_only": true }), "Retry “east” without its pictures", ""),
        ("i", json!({ "op": "convert_note", "id": "east" }), "Ask the note “east”", "The east bid."),
        ("j", json!({ "op": "pdf", "id": "east", "do": "transcribe" }), "Write the transcription of “east” with a model", ""),
        ("k", json!({ "op": "pdf", "id": "east", "do": "stop" }), "Stop the transcription of “east”", ""),
        ("l", json!({ "op": "allow_pictures", "id": "east" }), "Load web images in “east”", ""),
        ("m", json!({ "op": "reload" }), "Read the file of this canvas again", ""),
        ("n", json!({ "op": "save_as", "path": "/tmp/plan.canvas" }), "Save this canvas to another file", "/tmp/plan.canvas"),
    ] {
        assert_eq!(suggest(&mut canvas, operation, action.clone())["status"], "needs_confirmation");
        assert_eq!(canvas.preview(operation).unwrap(), [step(title, "", after)]);
        let mut again = reopen(&canvas);
        assert_eq!(again.take_for_app(operation, "now"), Some(action.clone()));
        assert_eq!(again.take_for_app(operation, "now"), None, "it happens once");
        assert_eq!(suggest(&mut again, operation, action)["status"], "agreed");
        canvas.discard(operation, "now");
    }
    assert_eq!(suggest(&mut canvas, "a", ask)["status"], "discarded");
    assert_eq!(suggest(&mut canvas, "o", json!({ "op": "stop", "id": "north" }))["error"], "missing_source");
    assert_eq!(suggest(&mut canvas, "o", json!({ "op": "ask", "parent": "east", "question": "?", "quote": "west" }))["error"], "missing_source");
    // A change of cards is nothing for the app.
    run(&mut canvas, "p", json!([{ "op": "remove", "id": "east" }]));
    assert_eq!(canvas.take_for_app("p", "now"), None);
}

#[test]
fn an_agreed_undo_waits_while_the_person_works_on_its_card() {
    let mut canvas = plan();
    run(&mut canvas, "o1", json!([{ "op": "edit", "id": "west", "text": "x" }]));
    canvas.approve("o1", "now").unwrap();
    assert_eq!(run(&mut canvas, "o2", json!([{ "op": "undo", "operation": "o1" }]))["status"], "needs_confirmation");
    canvas.live.busy.insert("west".into());
    assert_eq!(canvas.approve("o2", "now").unwrap_err().code, "busy");
    assert_eq!(canvas.documents["west"].markdown, "x");
    canvas.live.busy.clear();
    canvas.approve("o2", "now").unwrap();
    assert_eq!(canvas.documents["west"].markdown, "The west bid.");
}

#[test]
fn an_answer_that_arrives_below_a_card_is_not_removed_unseen() {
    let mut canvas = plan();
    canvas.ask(crate::book::Ask { document_id: "why".into(), parent_id: Some("east".into()), question: "Why?".into(), is_followup: true, ..Default::default() }, "9").unwrap();
    run(&mut canvas, "o1", json!([{ "op": "remove", "id": "east" }]));
    canvas.answer("why", None, Some("Because."), None);
    assert_eq!(canvas.approve("o1", "now").unwrap_err().code, "conflict");
}
