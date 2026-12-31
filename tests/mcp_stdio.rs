use commonplace::{
    book::{Canvas, ids},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn saved_canvases_are_listed_read_and_published_over_stdio() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let canvas = Canvas::new("Solar system", "# Planets\n\nThere are eight.", None);
    store.save(&canvas, &canvas.updated_at).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_commonplace"))
        .arg("mcp")
        .env("COMMONPLACE_APP_DIR", store.folder())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let add = json!({"canvas":canvas.id,"revision":canvas.revision(),"operation_id":"learn","actions":[{"op":"add","title":"Mars","text":"A rocky planet."}]});
    let calls = [
        ("library", json!({"query":"SOLAR"})),
        ("read", json!({"canvas":format!(" '{} '",canvas.id),"view":"ancestors","ids":[canvas.root_id]})),
        ("change", add.clone()),
        ("change", add),
        ("search", json!({"canvas":canvas.id,"query":"rocky"})),
    ];
    for (index, (name, args)) in calls.into_iter().enumerate() {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":index,"method":"tools/call","params":{"name":name,"arguments":args}})
        )
        .unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies: Vec<Value> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let wire: Value = serde_json::from_str(line).unwrap();
            serde_json::from_str(wire["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
        })
        .collect();
    assert_eq!(replies.len(), 5);
    assert_eq!(replies[4]["rows"][0]["title"], "Mars");
    assert_eq!((&replies[0]["rows"][0]["canvas"], &replies[0]["rows"][0]["open"]), (&json!(canvas.id), &json!(false)));
    assert_eq!(replies[1]["rows"][0]["text"], "# Planets\n\nThere are eight.");
    assert_eq!(replies[2]["status"], "saved");
    assert_eq!(replies[3]["duplicate"], true);
    assert_eq!(replies[2]["added"], replies[3]["added"]);
    assert_eq!(
        store
            .load(&canvas.id)
            .unwrap()
            .unwrap()
            .document(replies[2]["added"][0].as_str().unwrap())
            .unwrap()
            .markdown,
        "A rocky planet."
    );
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_finding_waits_for_the_person_in_a_closed_canvas() {
    use commonplace::book::New;
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let mut canvas = Canvas::new("Plan", "Choose.", None);
    let root = canvas.root_id.clone();
    canvas.create(New { id: "east".into(), parent_id: Some(root.clone()), markdown: "18 before freight".into(), ..Default::default() }, "1").unwrap();
    store.save(&canvas, &canvas.updated_at).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_commonplace")).arg("mcp").env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let start = json!({"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"claude-code","version":"1"}});
    let args = json!({"canvas":canvas.id,"revision":canvas.revision(),"operation_id":"sum","target":root,"sources":["east"],"text":"East quoted 18 before freight."});
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":start})).unwrap();
    writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"compact","arguments":args}})).unwrap();
    drop(stdin);
    let output = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    let reply: Value = output.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).find(|line| line["id"] == 2).unwrap();
    assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("needs_confirmation"));
    let saved = store.load(&canvas.id).unwrap().unwrap();
    assert_eq!((saved.proposals()["sum"].by.as_str(), saved.documents.len()), ("Claude Code", 2));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn without_the_app_an_agent_hears_what_it_cannot_do() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_commonplace")).arg("mcp").env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let calls = [
        ("app", json!({"canvas":"a","operation_id":"o","action":{"op":"reload"}}), "session_closed"),
        ("next_question", json!({"canvas":"a"}), "session_closed"),
        ("answer", json!({"canvas":"a","request":"b","sequence":0,"text":"c","final":true}), "session_closed"),
        ("answer", json!({"canvas":"a","request":"b"}), "invalid_action"),
        ("generate_image", json!({"canvas":"a","request":"b","prompt":"c"}), "forbidden"),
        ("change", json!({"canvas":"a","revision":"b","operation_id":"o","actions":[{"op":"tidy","id":"c"}]}), "missing_source"),
        ("read", json!({"canvas":"a"}), "missing_source"),
        ("nothing", json!({}), "invalid_action"),
    ];
    for (index, (name, args, _)) in calls.iter().enumerate() {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":index,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
    }
    drop(stdin);
    let output = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    let replies: Vec<Value> = output.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    for (index, (name, _, code)) in calls.iter().enumerate() {
        let reply = replies.iter().find(|reply| reply["id"] == index).unwrap();
        let text: Value = serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!((&reply["result"]["isError"], &text["error"]), (&json!(true), &json!(code)), "{name}");
    }
    let _ = std::fs::remove_dir_all(store.folder());
}

#[test]
fn the_command_line_runs_the_same_tools() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let canvas = Canvas::new("Solar system", "There are eight planets.", None);
    store.save(&canvas, &canvas.updated_at).unwrap();
    let tool = |words: &[&str]| Command::new(env!("CARGO_BIN_EXE_commonplace")).arg("tool").args(words).env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::null()).output().unwrap();
    let found = tool(&["search", "--canvas", &canvas.id, r#"{"query":"eight"}"#]);
    let result: Value = serde_json::from_slice(&found.stdout).unwrap();
    assert!(found.status.success() && result["total"] == 1);
    let missing = tool(&["read", "--canvas", "nothing"]);
    assert!(!missing.status.success() && String::from_utf8_lossy(&missing.stdout).contains("missing_source"));
    let wrong = tool(&["format"]);
    assert!(!wrong.status.success() && String::from_utf8_lossy(&wrong.stderr).starts_with("Usage"));
    std::fs::remove_dir_all(store.folder()).unwrap();
}
