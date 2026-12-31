//! OpenRouter and every server that speaks the same language, such as Ollama.

use super::{
    Failure, Kind,
    tools::{MOST_ROUNDS, Tools},
    web::{self, Cancel, Request},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    /// Such as `https://openrouter.ai/api/v1`.
    pub address: String,
    pub key: Option<String>,
    pub model: String,
    /// How hard the model thinks, or empty for the server's choice.
    pub reasoning: String,
}

/// Asks, and asks again with what the tools said, until the model has nothing more to do.
pub fn stream(server: &Server, messages: &Value, temperature: f64, tools: Option<&Tools>, started: impl Fn(Cancel), mut text: impl FnMut(&str)) -> Result<String, Failure> {
    let mut messages = messages.clone();
    let mut has_text = false;
    for round in 0.. {
        // The words of two rounds are two paragraphs.
        let mut is_first = has_text;
        let mut write = |part: &str| {
            if std::mem::take(&mut is_first) {
                text("\n\n");
            }
            has_text = true;
            text(part);
        };
        let events = ask(server, &messages, temperature, tools.map(|tools| (tools, round < MOST_ROUNDS)), &started, &mut write)?;
        let Some(tools) = tools.filter(|_| !events.calls.is_empty() && round < MOST_ROUNDS) else { return Ok(events.model.unwrap_or_else(|| server.model.clone())) };
        let list = messages.as_array_mut().expect("the messages are a list");
        list.push(events.message());
        for call in &events.calls {
            let result = tools.call(call["function"]["name"].as_str().unwrap_or_default(), &call["function"]["arguments"]);
            list.push(json!({ "role": "tool", "tool_call_id": call["id"], "content": result.to_string() }));
        }
    }
    unreachable!("the last round has no tools")
}

fn ask(server: &Server, messages: &Value, temperature: f64, tools: Option<(&Tools, bool)>, started: impl FnOnce(Cancel), mut text: impl FnMut(&str)) -> Result<Events, Failure> {
    let base = server.address.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(Failure::new(Kind::Settings, "A provider base URL is required."));
    }
    let address = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
    let body = body(server, &address, messages, temperature, tools);
    let mut headers = vec![("Content-Type", "application/json".to_string()), ("Accept", "text/event-stream".to_string())];
    headers.extend(server.key.as_ref().map(|key| ("Authorization", format!("Bearer {key}"))));
    if address.starts_with(OPENROUTER) {
        headers.push(("X-Title", "Commonplace".to_string()));
    }
    let request = Request { address: &address, headers, body: Some(body.to_string().into_bytes()), follows_redirects: false, patience: web::THINKING };
    let network = |error: anyhow::Error| Failure::new(Kind::Network, error.to_string());
    let mut response = web::send(request, started).map_err(network)?;
    if !(200..300).contains(&response.status) {
        let status = response.status;
        let failure = refusal(status, &String::from_utf8_lossy(&response.all(1024 * 1024).unwrap_or_default()));
        let is_about_tools = tools.is_some() && matches!(status, 400 | 404 | 422) && failure.message.to_lowercase().contains("tool");
        return Err(if is_about_tools { Failure::new(Kind::Model, "This model cannot use tools. Choose another model in Settings.") } else { failure });
    }
    let mut events = Events::default();
    while let Some(data) = response.next_chunk().map_err(network)? {
        events.push(&data, &mut text)?;
    }
    events.finish(&mut text)?;
    Ok(events)
}

const OPENROUTER: &str = "https://openrouter.ai/";

fn body(server: &Server, address: &str, messages: &Value, temperature: f64, tools: Option<(&Tools, bool)>) -> Value {
    let mut body = json!({ "model": server.model, "messages": messages, "stream": true, "temperature": temperature });
    if address.starts_with(OPENROUTER) {
        // OpenRouter passes the text on to other companies. Only those that do not store it or train on it may get it.
        body["provider"] = json!({ "data_collection": "deny" });
    }
    if !server.reasoning.is_empty() {
        body["reasoning_effort"] = server.reasoning.as_str().into();
    }
    if let Some((tools, may_call)) = tools {
        let searches = address.starts_with(OPENROUTER);
        body["tools"] = tools.functions(searches);
        if !may_call {
            body["tool_choice"] = "none".into();
        }
        if searches && tools.has_open_web() {
            body["tools"].as_array_mut().expect("the tools are a list").push(json!({ "type": "openrouter:web_search" }));
        }
    }
    body
}

/// Lines of `data: {…}`, which arrive in pieces that may end anywhere, even inside a letter.
#[derive(Default)]
struct Events {
    waiting: Vec<u8>,
    model: Option<String>,
    text: String,
    /// What the model wants to do. Its arguments arrive in pieces.
    calls: Vec<Value>,
    /// What some models want back with the results, so that they know how they got there.
    reasoning: Vec<Value>,
}

impl Events {
    fn push(&mut self, data: &[u8], text: &mut impl FnMut(&str)) -> Result<(), Failure> {
        self.waiting.extend(data);
        while let Some(end) = self.waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.waiting.drain(..=end).collect();
            self.read_line(&line, text)?;
        }
        Ok(())
    }

    fn finish(&mut self, text: &mut impl FnMut(&str)) -> Result<(), Failure> {
        let rest = std::mem::take(&mut self.waiting);
        self.read_line(&rest, text)
    }

    /// Everything the model said, to send it back.
    fn message(&self) -> Value {
        let mut message = json!({ "role": "assistant", "content": self.text, "tool_calls": self.calls });
        if !self.reasoning.is_empty() {
            message["reasoning_details"] = self.reasoning.clone().into();
        }
        message
    }

    fn add_call(&mut self, piece: &Value) {
        let at = piece["index"].as_u64().map_or(self.calls.len(), |at| at as usize);
        // A wrong number must not fill the memory.
        if at > self.calls.len() || at >= 64 {
            return;
        }
        if at == self.calls.len() {
            self.calls.push(json!({ "id": format!("call-{at}"), "type": "function", "function": { "name": "", "arguments": "" } }));
        }
        let call = &mut self.calls[at];
        if let Some(id) = piece["id"].as_str().filter(|id| !id.is_empty()) {
            call["id"] = id.into();
        }
        for name in ["name", "arguments"] {
            let part = match &piece["function"][name] {
                Value::String(part) => part.clone(),
                Value::Null => continue,
                // Some servers send the arguments as JSON and not as text.
                part => part.to_string(),
            };
            call["function"][name] = (call["function"][name].as_str().unwrap_or_default().to_string() + &part).into();
        }
    }

    fn read_line(&mut self, line: &[u8], text: &mut impl FnMut(&str)) -> Result<(), Failure> {
        let line = String::from_utf8_lossy(line);
        let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Ok(()) };
        // `[DONE]` and anything else that is not JSON say nothing.
        let Ok(event) = serde_json::from_str::<Value>(data) else { return Ok(()) };
        if !event["error"].is_null() {
            return Err(Failure::new(Kind::Provider, event["error"]["message"].as_str().unwrap_or("The provider returned an error.")));
        }
        if self.model.is_none() {
            self.model = event["model"].as_str().filter(|name| !name.trim().is_empty()).map(str::to_owned);
        }
        let choice = &event["choices"][0];
        let part = choice["delta"]["content"].as_str().filter(|part| !part.is_empty()).or(choice["message"]["content"].as_str());
        if let Some(part) = part.filter(|part| !part.is_empty()) {
            self.text += part;
            text(part);
        }
        for said in [&choice["delta"], &choice["message"]] {
            said["tool_calls"].as_array().into_iter().flatten().for_each(|piece| self.add_call(piece));
            self.reasoning.extend(said["reasoning_details"].as_array().into_iter().flatten().cloned());
        }
        Ok(())
    }
}

/// Asks a model to use a tool, to know whether it can. It costs a few words.
pub fn acts(server: &Server) -> Result<bool, Failure> {
    let was_used = Arc::new(AtomicBool::new(false));
    let used = was_used.clone();
    let run = move |_: &str, _: &Value| {
        used.store(true, Ordering::SeqCst);
        json!({ "ok": true })
    };
    let list = vec![json!({ "name": "ready", "description": "Says that you are ready.", "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false } })];
    let messages = json!([{ "role": "user", "content": "Call the tool ready once. Then reply with the word done." }]);
    match stream(server, &messages, 0., Some(&Tools { list, run: Arc::new(run), web: None }), |_| {}, |_| {}) {
        Err(failure) if failure.kind != Kind::Model && !was_used.load(Ordering::SeqCst) => Err(failure),
        _ => Ok(was_used.load(Ordering::SeqCst)),
    }
}

fn refusal(status: u16, body: &str) -> Failure {
    let json: Value = serde_json::from_str(body).unwrap_or_default();
    let detail = match json.is_null() {
        true => body.chars().take(180).collect(),
        false => json["error"]["message"].as_str().or(json["message"].as_str()).unwrap_or_default().to_string(),
    };
    if status == 404 && detail.contains("data policy") {
        return Failure::new(Kind::Model, "No company offers this model without storing your text. Choose another model in Settings.");
    }
    let (kind, reason) = match status {
        401 => (Kind::Refused, "Bad or missing API key".to_string()),
        403 => (Kind::Refused, format!("Provider returned HTTP {status}")),
        413 => (Kind::TooLarge, format!("Provider returned HTTP {status}")),
        429 => (Kind::Provider, "You reached the provider's request limit".to_string()),
        _ => (Kind::Provider, format!("Provider returned HTTP {status}")),
    };
    Failure::new(kind, if detail.is_empty() { reason } else { format!("{reason}: {detail}") })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    pub name: String,
    /// Whether it can look at pictures, if the server says so.
    pub sees: Option<bool>,
    /// Whether it can use tools, if the server says so.
    pub acts: Option<bool>,
    /// How hard it can think: the choices, and the one it takes by itself.
    pub reasoning: Vec<String>,
    pub default_reasoning: String,
    /// Dollars for a million tokens in and out.
    pub price: Option<(f64, f64)>,
}

/// The models a server offers.
pub fn models(address: &str, key: Option<&str>) -> Result<Vec<Model>, Failure> {
    let base = address.trim().trim_end_matches('/');
    if !base.starts_with("http://") && !base.starts_with("https://") {
        return Err(Failure::new(Kind::Settings, "Enter a full URL, like https://api.example.com/v1."));
    }
    let mut headers = vec![("Accept", "application/json".to_string())];
    headers.extend(key.map(|key| ("Authorization", format!("Bearer {key}"))));
    let network = |error: anyhow::Error| Failure::new(Kind::Network, error.to_string());
    let response = web::send(Request { address: &format!("{base}/models"), headers, body: None, follows_redirects: false, patience: web::SOON }, |_| {}).map_err(network)?;
    let status = response.status;
    let body = response.all(32 * 1024 * 1024).map_err(network)?;
    if status != 200 {
        let kind = if matches!(status, 401 | 403) { Kind::Key } else { Kind::Provider };
        return Err(Failure::new(kind, format!("Model endpoint returned HTTP {status}.")));
    }
    let json: Value = serde_json::from_slice(&body).unwrap_or_default();
    match &json["data"] {
        Value::Array(models) => Ok(models.iter().filter_map(read_model).collect()),
        Value::Null if json.is_object() => Ok(vec![]),
        _ => Err(Failure::new(Kind::Provider, "Model endpoint returned an invalid model list.")),
    }
}

fn read_model(model: &Value) -> Option<Model> {
    let id = model["id"].as_str().filter(|id| !id.is_empty())?.to_string();
    // OpenRouter puts the maker before the name.
    let name = model["name"].as_str().unwrap_or(&id);
    let name = name.split_once(": ").filter(|(maker, _)| (2..=24).contains(&maker.len())).map_or(name, |(_, name)| name).to_string();
    if format!("{id} {name}").to_lowercase().contains("embed") {
        return None; // It turns text into numbers and cannot answer.
    }
    let inputs = model["architecture"]["input_modalities"].as_array();
    let price = |name: &str| model["pricing"][name].as_str().and_then(|price| price.parse::<f64>().ok()).map(|price| price * 1e6);
    let options = model["reasoning"]["options"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>();
    Some(Model {
        acts: model["supported_parameters"].as_array().map(|names| names.iter().any(|name| name == "tools")).or(model["capabilities"].as_array().map(|names| names.iter().any(|name| name == "tools" || name == "tool_use"))),
        sees: inputs.map(|inputs| inputs.iter().any(|input| input == "image")).or(model["vision"].as_bool()),
        default_reasoning: model["reasoning"]["default"].as_str().map(str::to_string).or(options.first().cloned()).unwrap_or_default(),
        reasoning: options,
        price: price("prompt").zip(price("completion")),
        id,
        name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_may_end_inside_a_letter() {
        let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"漢\"}}]}\r\n\r\n: ping\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"字\"}}]}\n\ndata: [DONE]\n\n";
        for size in 1..12 {
            let (mut events, mut text) = (Events::default(), String::new());
            for piece in stream.as_bytes().chunks(size) {
                events.push(piece, &mut |part: &str| text += part).unwrap();
            }
            assert_eq!(text, "漢字");
        }
    }

    #[test]
    fn an_error_in_the_stream_ends_the_answer() {
        let failure = Events::default().push(b"data: {\"error\":{\"message\":\"No credit\"}}\n", &mut |_: &str| {}).unwrap_err();
        assert_eq!((failure.kind, failure.message.as_str()), (Kind::Provider, "No credit"));
    }

    #[test]
    fn openrouter_may_only_ask_companies_that_keep_no_text() {
        let server = |address: &str| Server { address: address.into(), key: None, model: "m".into(), reasoning: String::new() };
        let body = |address: &str| body(&server(address), &format!("{address}/chat/completions"), &json!([]), 0., None);
        assert_eq!(body("https://openrouter.ai/api/v1")["provider"], json!({ "data_collection": "deny" }));
        // Another server may refuse a field that it does not know.
        assert!(body("http://localhost:11434/v1").get("provider").is_none());
        let failure = refusal(404, r#"{"error":{"message":"No endpoints found matching your data policy. Configure: https://openrouter.ai/settings/privacy"}}"#);
        assert_eq!(failure, Failure::new(Kind::Model, "No company offers this model without storing your text. Choose another model in Settings."));
    }

    #[test]
    fn openrouter_searches_only_after_the_person_allowed_it() {
        use crate::ai::tools::{Web, Wish};
        let server = Server { address: String::new(), key: None, model: "m".into(), reasoning: String::new() };
        let web = Web::new(Arc::default(), |_| true);
        let tools = Tools { list: vec![], run: Arc::new(|_, _| Value::Null), web: Some(web.clone()) };
        let offered = |address: &str| body(&server, address, &json!([]), 0., Some((&tools, true)))["tools"].clone();
        let before = offered(OPENROUTER);
        assert_eq!((before.as_array().unwrap().len(), &before[0]["function"]["name"]), (1, &json!("use_web")));
        assert!(web.allows(Wish::Search("moles".into())));
        assert_eq!(offered(OPENROUTER), json!([{ "type": "openrouter:web_search" }]));
        assert_eq!(offered("http://localhost:11434/v1"), json!([]), "no other server has this search");
    }

    #[test]
    fn refusals_say_what_to_do() {
        assert_eq!(refusal(401, r#"{"error":{"message":"No auth"}}"#), Failure::new(Kind::Refused, "Bad or missing API key: No auth"));
        assert_eq!(refusal(500, "oops"), Failure::new(Kind::Provider, "Provider returned HTTP 500: oops"));
    }
}
