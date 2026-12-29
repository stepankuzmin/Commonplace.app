//! OpenRouter and every server that speaks the same language, such as Ollama.

use super::{
    Failure, Kind,
    web::{self, Cancel, Request},
};
use serde_json::{Value, json};

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    /// Such as `https://openrouter.ai/api/v1`.
    pub address: String,
    pub key: Option<String>,
    pub model: String,
    /// How hard the model thinks, or empty for the server's choice.
    pub reasoning: String,
}

pub fn stream(server: &Server, messages: &Value, temperature: f64, started: impl FnOnce(Cancel), mut text: impl FnMut(&str)) -> Result<String, Failure> {
    let base = server.address.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err(Failure::new(Kind::Settings, "A provider base URL is required."));
    }
    let address = if base.ends_with("/chat/completions") { base.to_string() } else { format!("{base}/chat/completions") };
    let mut body = json!({ "model": server.model, "messages": messages, "stream": true, "temperature": temperature });
    if !server.reasoning.is_empty() {
        body["reasoning_effort"] = server.reasoning.as_str().into();
    }
    let mut headers = vec![("Content-Type", "application/json".to_string()), ("Accept", "text/event-stream".to_string())];
    headers.extend(server.key.as_ref().map(|key| ("Authorization", format!("Bearer {key}"))));
    if address.starts_with("https://openrouter.ai/") {
        headers.push(("X-Title", "Commonplace".to_string()));
    }
    let request = Request { address: &address, headers, body: Some(body.to_string().into_bytes()), follows_redirects: false, patience: web::THINKING };
    let network = |error: anyhow::Error| Failure::new(Kind::Network, error.to_string());
    let mut response = web::send(request, started).map_err(network)?;
    if !(200..300).contains(&response.status) {
        let status = response.status;
        return Err(refusal(status, &String::from_utf8_lossy(&response.all(1024 * 1024).unwrap_or_default())));
    }
    let mut events = Events::default();
    while let Some(data) = response.next().map_err(network)? {
        events.push(&data, &mut text)?;
    }
    events.finish(&mut text)?;
    Ok(events.model.unwrap_or_else(|| server.model.clone()))
}

/// Lines of `data: {…}`, which arrive in pieces that may end anywhere, even inside a letter.
#[derive(Default)]
struct Events {
    waiting: Vec<u8>,
    model: Option<String>,
}

impl Events {
    fn push(&mut self, data: &[u8], text: &mut impl FnMut(&str)) -> Result<(), Failure> {
        self.waiting.extend(data);
        while let Some(end) = self.waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.waiting.drain(..=end).collect();
            read_line(&line, &mut self.model, text)?;
        }
        Ok(())
    }

    fn finish(&mut self, text: &mut impl FnMut(&str)) -> Result<(), Failure> {
        read_line(&std::mem::take(&mut self.waiting), &mut self.model, text)
    }
}

fn read_line(line: &[u8], model: &mut Option<String>, text: &mut impl FnMut(&str)) -> Result<(), Failure> {
    let line = String::from_utf8_lossy(line);
    let Some(data) = line.strip_prefix("data:").map(str::trim) else { return Ok(()) };
    // `[DONE]` and anything else that is not JSON say nothing.
    let Ok(event) = serde_json::from_str::<Value>(data) else { return Ok(()) };
    if !event["error"].is_null() {
        return Err(Failure::new(Kind::Provider, event["error"]["message"].as_str().unwrap_or("The provider returned an error.")));
    }
    if model.is_none() {
        *model = event["model"].as_str().filter(|name| !name.trim().is_empty()).map(str::to_owned);
    }
    let choice = &event["choices"][0];
    let part = choice["delta"]["content"].as_str().filter(|part| !part.is_empty()).or(choice["message"]["content"].as_str());
    if let Some(part) = part.filter(|part| !part.is_empty()) {
        text(part);
    }
    Ok(())
}

fn refusal(status: u16, body: &str) -> Failure {
    let json: Value = serde_json::from_str(body).unwrap_or_default();
    let detail = match json.is_null() {
        true => body.chars().take(180).collect(),
        false => json["error"]["message"].as_str().or(json["message"].as_str()).unwrap_or_default().to_string(),
    };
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
    fn refusals_say_what_to_do() {
        assert_eq!(refusal(401, r#"{"error":{"message":"No auth"}}"#), Failure::new(Kind::Refused, "Bad or missing API key: No auth"));
        assert_eq!(refusal(500, "oops"), Failure::new(Kind::Provider, "Provider returned HTTP 500: oops"));
    }
}
