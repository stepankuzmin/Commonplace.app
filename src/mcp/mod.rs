//! Rabbithole's newline-delimited JSON-RPC endpoint.

mod stored;

use crate::store::Store;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

pub fn run(store: &Store, input: impl BufRead, mut output: impl Write) -> io::Result<()> {
    for line in input.lines() {
        let line = line?;
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => dispatch(store, request),
            Err(_) => Some(error(Value::Null, -32700, "Parse error")),
        };
        if let Some(response) = response {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
    Ok(())
}

fn error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn dispatch(store: &Store, request: Value) -> Option<Value> {
    let Some(method) = request["method"].as_str().filter(|_| request["jsonrpc"] == "2.0") else {
        return Some(error(request["id"].clone(), -32600, "Invalid Request"));
    };
    let id = request.get("id")?.clone();
    let params = &request["params"];
    let result = match method {
        "ping" => json!({}),
        "initialize" => {
            let version = params["protocolVersion"].as_str().unwrap_or_default();
            let version = match version {
                "2024-10-07" | "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => version,
                _ => "2025-11-25",
            };
            json!({"protocolVersion": version, "capabilities":{"tools":{"listChanged":true}},
                "serverInfo":{"name":"rabbithole","version":env!("CARGO_PKG_VERSION")}})
        }
        "tools/list" => {
            let mut tools: Vec<Value> = serde_json::from_str(include_str!("tools.json")).expect("tool definitions are valid JSON");
            tools.retain(|tool| matches!(tool["name"].as_str(), Some("list_rabbitholes" | "read_rabbithole" | "send_to_rabbithole")));
            json!({"tools":tools})
        }
        "tools/call" => {
            let args = &params["arguments"];
            let result = match params["name"].as_str() {
                Some("list_rabbitholes") => stored::list(store, args),
                Some("read_rabbithole") => stored::read(store, args),
                Some("send_to_rabbithole") => stored::publish(store, args),
                _ => return Some(error(id, -32602, "Unknown tool")),
            };
            match result {
                Ok(value) => json!({"content":[{"type":"text","text":value.to_string()}]}),
                Err(error) => json!({"content":[{"type":"text","text":format!("Error: {error}")}],"isError":true}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
