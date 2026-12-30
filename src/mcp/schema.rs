//! What an agent hears when it connects, and the checks of what the protocol itself needs.

use serde_json::{Value, json};

pub const INSTRUCTIONS: &str = include_str!("../../assets/prompts/agent.txt");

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
