//! What is wrong with a key, before and after OpenRouter has seen it.

use crate::ai::web::{self, Request};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

/// The mistake that can be seen without asking anyone.
pub fn mistake(key: &str) -> Option<&'static str> {
    let is_whole = key.strip_prefix("sk-or-v1-").is_some_and(|rest| rest.len() >= 24 && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')));
    match key {
        _ if is_whole => None,
        _ if key.starts_with("sk-ant-") => Some("That looks like an Anthropic key — use an OpenRouter key here."),
        _ if key.starts_with("sk-") && !key.starts_with("sk-or-") => Some("That looks like an OpenAI key — use an OpenRouter key here."),
        _ if key.starts_with("sk-or-v1-") && key.len() < 30 => Some("That OpenRouter key looks truncated."),
        _ => Some("That OpenRouter key looks too short."),
    }
}

/// Asks OpenRouter about a key. Returns what to tell the person.
pub fn check(address: &str, key: &str) -> Result<String> {
    let headers = vec![("Authorization", format!("Bearer {key}"))];
    let response = web::send(Request { address: &format!("{address}/key"), headers, body: None, follows_redirects: false, patience: web::SOON }, |_| {}).context("Couldn't reach OpenRouter to check the key.")?;
    ensure!(!matches!(response.status, 401 | 403), "That key was rejected by OpenRouter.");
    ensure!(response.status == 200, "OpenRouter returned HTTP {}.", response.status);
    Ok(connected(&serde_json::from_slice(&response.all(1024 * 1024)?).unwrap_or_default()))
}

fn connected(answer: &Value) -> String {
    let data = if answer["data"].is_object() { &answer["data"] } else { answer };
    let label = ["label", "name", "key_name"].iter().find_map(|name| data[*name].as_str().filter(|text| !text.is_empty()));
    // OpenRouter names a key after its own first and last letters, and no part of a key is shown.
    let label = label.filter(|label| !label.starts_with("sk-")).map(str::to_string);
    let limit = ["limit", "usage_limit", "limit_remaining"].iter().find_map(|name| data[*name].as_f64().filter(|limit| *limit != 0.));
    let parts = ["Connected".to_string()].into_iter().chain(label).chain(limit.map(|limit| format!("limit {limit}")));
    parts.collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn mistakes_are_named_before_anyone_sees_the_key() {
        assert_eq!(mistake("sk-or-v1-abcdefghijklmnopqrstuvwx_-"), None);
        for (key, words) in [("sk-ant-api03-abc", "Anthropic"), ("sk-proj-abc", "OpenAI"), ("sk-or-v1-abc", "truncated"), ("hello", "too short"), ("sk-or-v1-abcdefghijklmnopqrstuvwx!!", "too short")] {
            assert!(mistake(key).unwrap().contains(words), "{key}");
        }
    }

    #[test]
    fn a_good_key_shows_its_name_and_limit_but_no_part_of_itself() {
        assert_eq!(connected(&json!({ "data": { "label": "Laptop", "limit": 10 } })), "Connected · Laptop · limit 10");
        assert_eq!(connected(&json!({ "data": { "label": "sk-or-v1-abc...xyz", "limit": null } })), "Connected");
    }
}
