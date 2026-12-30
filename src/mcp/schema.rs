//! Checks the arguments of a tool against its schema and reports what is wrong.

use crate::book::tools;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

/// The tools that need a session with an agent, with and without AI images. Behind them come the tools that work on any book.
static WIRE: LazyLock<Value> = LazyLock::new(|| {
    let mut wire: Value = serde_json::from_str(include_str!("wire.json")).expect("the tool definitions are valid JSON");
    for side in ["on", "off"] {
        wire[side]["tools"].as_array_mut().expect("the tools are a list").extend_from_slice(tools::tools());
    }
    wire
});

fn wire(has_images: bool) -> &'static Value {
    &WIRE[if has_images { "on" } else { "off" }]
}

pub fn instructions(has_images: bool) -> &'static Value {
    &wire(has_images)["instructions"]
}

pub fn tools(has_images: bool) -> &'static Value {
    &wire(has_images)["tools"]
}

/// A list of problems, as JSON.
fn print(problems: &[Value]) -> String {
    serde_json::to_string_pretty(problems).expect("problems are plain JSON")
}

fn kind(value: Option<&Value>) -> &'static str {
    match value {
        None => "undefined",
        Some(Value::Null) => "null",
        Some(Value::Bool(_)) => "boolean",
        Some(Value::Number(_)) => "number",
        Some(Value::String(_)) => "string",
        Some(Value::Array(_)) => "array",
        Some(Value::Object(_)) => "object",
    }
}

fn wrong_kind(expected: &str, value: Option<&Value>, path: &[Value]) -> Value {
    let message = if value.is_none() { "Required".to_string() } else { format!("Expected {expected}, received {}", kind(value)) };
    json!({ "code": "invalid_type", "expected": expected, "received": kind(value), "path": path, "message": message })
}

fn too_big(limit: &Value, kind: &str, path: &[Value]) -> Value {
    let what = if kind == "string" { "String must contain at most" } else { "Array must contain at most" };
    let unit = if kind == "string" { "character(s)" } else { "element(s)" };
    json!({ "code": "too_big", "maximum": limit, "type": kind, "inclusive": true, "exact": false, "message": format!("{what} {limit} {unit}"), "path": path })
}

fn check_value(schema: &Value, value: Option<&Value>, path: &mut Vec<Value>, problems: &mut Vec<Value>) {
    let expected = schema["type"].as_str().unwrap_or_default();
    if let Some(options) = schema["enum"].as_array() {
        let names: Vec<String> = options.iter().map(|option| format!("'{}'", option.as_str().unwrap_or_default())).collect();
        let names = names.join(" | ");
        match value {
            Some(Value::String(text)) if !options.contains(&json!(text)) => {
                let message = format!("Invalid enum value. Expected {names}, received '{text}'");
                problems.push(json!({ "received": text, "code": "invalid_enum_value", "options": options, "path": path, "message": message }));
            }
            Some(Value::String(_)) => {}
            _ => problems.push(json!({ "expected": names, "received": kind(value), "code": "invalid_type", "path": path, "message": format!("Expected {names}, received {}", kind(value)) })),
        }
        return;
    }
    if kind(value) != expected {
        return problems.push(wrong_kind(expected, value, path));
    }
    match value {
        Some(Value::String(text)) if schema["maxLength"].as_u64().is_some_and(|limit| text.encode_utf16().count() as u64 > limit) => problems.push(too_big(&schema["maxLength"], expected, path)),
        Some(Value::Array(items)) => {
            if schema["maxItems"].as_u64().is_some_and(|limit| items.len() as u64 > limit) {
                problems.push(too_big(&schema["maxItems"], expected, path));
            }
            for (index, item) in items.iter().enumerate() {
                path.push(index.into());
                check_value(&schema["items"], Some(item), path, problems);
                path.pop();
            }
        }
        Some(Value::Object(fields)) => check_fields(schema, fields, path, problems),
        _ => {}
    }
}

fn check_fields(schema: &Value, fields: &Map<String, Value>, path: &mut Vec<Value>, problems: &mut Vec<Value>) {
    let required = schema["required"].as_array().map_or(&[][..], Vec::as_slice);
    // Every limit is accepted here and corrected later.
    for (name, field) in schema["properties"].as_object().into_iter().flatten().filter(|(name, _)| *name != "limit") {
        if fields.contains_key(name) || required.contains(&json!(name)) {
            path.push(name.as_str().into());
            check_value(field, fields.get(name), path, problems);
            path.pop();
        }
    }
}

/// Checks a call. `Err` is the text of the answer that says why the tool does not run.
pub fn check(name: &str, arguments: Option<&Value>, has_images: bool) -> Result<(), String> {
    if let Some(checked) = tools::check(name, arguments.unwrap_or(&json!({}))) {
        return checked.map_err(|refusal| refusal.write().to_string());
    }
    let find = |has_images| tools(has_images).as_array().into_iter().flatten().find(|tool| tool["name"] == name);
    let Some(tool) = find(true) else { return Err(format!("MCP error -32602: Tool {name} not found")) };
    if find(has_images).is_none() {
        return Err(format!("MCP error -32602: Tool {name} disabled"));
    }
    let mut problems = vec![];
    check_value(&tool["inputSchema"], arguments, &mut vec![], &mut problems);
    if problems.is_empty() { Ok(()) } else { Err(format!("MCP error -32602: Input validation error: Invalid arguments for tool {name}: {}", print(&problems))) }
}

/// Checks the parts of a request that the protocol itself needs. `Err` is the message of the protocol error.
pub fn check_params(request: &Value, fields: &[(&str, &str, bool)]) -> Result<(), String> {
    let wrong = |expected: &str, path: Value, value: Option<&Value>| {
        json!({ "expected": expected, "code": "invalid_type", "path": path, "message": format!("Invalid input: expected {expected}, received {}", kind(value)) })
    };
    let Some(params) = request.get("params").filter(|params| params.is_object()) else {
        return Err(print(&[wrong("object", json!(["params"]), request.get("params"))]));
    };
    let is_wrong = |expected: &str, value: Option<&Value>, is_required: bool| if value.is_none() { is_required } else { kind(value) != if expected == "record" { "object" } else { expected } };
    let problems: Vec<Value> = fields
        .iter()
        .filter(|(name, expected, is_required)| is_wrong(expected, params.get(*name), *is_required))
        .map(|(name, expected, _)| wrong(expected, json!(["params", name]), params.get(*name)))
        .collect();
    if problems.is_empty() { Ok(()) } else { Err(print(&problems)) }
}
