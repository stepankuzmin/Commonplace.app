use commonplace::{
    book::{Book, ids},
    store::Store,
};
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn saved_books_are_listed_read_and_published_over_stdio() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let book = Book::new("Solar system", "# Planets\n\nThere are eight.", None);
    store.save(&book, &book.updated_at).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_commonplace"))
        .arg("mcp")
        .env("COMMONPLACE_APP_DIR", store.folder())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let calls = [
        ("library", json!({"query":"SOLAR"})),
        ("read", json!({"book":format!(" '{} '",book.id),"view":"ancestors","ids":[book.root_id]})),
        (
            "send_to_book",
            json!({"book_id":book.id,"operation_id":"learn","title":"Mars","content":"A rocky planet."}),
        ),
        (
            "send_to_book",
            json!({"book_id":book.id,"operation_id":"learn","content":"This is a retry."}),
        ),
        ("search", json!({"book":book.id,"query":"rocky"})),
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
    assert_eq!((&replies[0]["rows"][0]["book"], &replies[0]["rows"][0]["open"]), (&json!(book.id), &json!(false)));
    assert_eq!(replies[1]["rows"][0]["text"], "# Planets\n\nThere are eight.");
    assert_eq!(replies[2]["duplicate"], false);
    assert_eq!(replies[3]["duplicate"], true);
    assert_eq!(replies[2]["node_id"], replies[3]["node_id"]);
    assert_eq!(
        store
            .load(&book.id)
            .unwrap()
            .unwrap()
            .node(replies[2]["node_id"].as_str().unwrap())
            .unwrap()
            .markdown,
        "A rocky planet."
    );
    std::fs::remove_dir_all(store.folder()).unwrap();
}
