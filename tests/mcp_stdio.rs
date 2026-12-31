use commonplace::{
    book::{Canvas, ids},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
    time::Duration,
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
    let calls = [("library", json!({"query":"SOLAR"})), ("read", json!({"canvas":canvas.id})), ("change", add.clone())];
    for (index, (name, args)) in calls.into_iter().enumerate() {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":index,"method":"tools/call","params":{"name":name,"arguments":args}})).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let said = |line: &str| {
        let wire: Value = serde_json::from_str(line).unwrap();
        serde_json::from_str::<Value>(wire["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let mut replies: Vec<Value> = String::from_utf8(output.stdout).unwrap().lines().map(said).collect();
    // An agent sees the title of a canvas that it did not open, and nothing else.
    assert_eq!((&replies[1]["error"], &replies[2]["error"]), (&json!("session_closed"), &json!("session_closed")));
    assert!(!replies[1].to_string().contains("eight"));
    replies.truncate(1);
    // A script names the canvas, so it needs nobody to open it.
    let id = format!(" '{} '", canvas.id);
    let mut change = add;
    change.as_object_mut().unwrap().shift_remove("canvas");
    for (name, args) in [("read", json!({"view":"ancestors","ids":[canvas.root_id]})), ("change", change.clone()), ("change", change), ("search", json!({"query":"rocky"}))] {
        let output = Command::new(env!("CARGO_BIN_EXE_commonplace")).args(["tool", name, "--canvas", &id, &args.to_string()]).env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::null()).output().unwrap();
        replies.push(serde_json::from_slice(&output.stdout).unwrap());
    }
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
    let args = json!({"revision":canvas.revision(),"operation_id":"sum","target":root,"sources":["east"],"text":"East quoted 18 before freight."});
    let output = Command::new(env!("CARGO_BIN_EXE_commonplace")).args(["tool", "compact", "--canvas", &canvas.id, &args.to_string()]).env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::null()).output().unwrap();
    assert!(String::from_utf8(output.stdout).unwrap().contains("needs_confirmation"));
    let saved = store.load(&canvas.id).unwrap().unwrap();
    assert_eq!((saved.proposals()["sum"].by.as_str(), saved.documents.len()), ("The command line", 2));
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
        ("change", json!({"canvas":"a","revision":"b","operation_id":"o","actions":[{"op":"tidy","id":"c"}]}), "session_closed"),
        ("read", json!({"canvas":"a"}), "session_closed"),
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
fn a_path_that_is_no_file_does_not_take_the_messages_of_the_agent() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let mut child = Command::new(env!("CARGO_BIN_EXE_commonplace")).arg("mcp").env("COMMONPLACE_APP_DIR", store.folder()).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut stdin, stdout) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let (sender, replies) = std::sync::mpsc::channel();
    std::thread::spawn(move || BufReader::new(stdout).lines().map_while(Result::ok).try_for_each(|line| sender.send(line)));
    for (args, says) in [(json!({"path":"/dev/stdin"}), "title is required"), (json!({"path":"/dev/stdin","title":"A"}), "path must be a file")] {
        writeln!(stdin, "{}", json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"open_canvas","arguments":args}})).unwrap();
        let reply = replies.recv_timeout(Duration::from_secs(10)).expect("the server still answers");
        assert!(reply.contains(says), "{reply}");
    }
    drop(stdin);
    assert!(child.wait().unwrap().success());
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
