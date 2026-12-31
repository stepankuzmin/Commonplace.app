//! What Ollama can do besides answering: say which models see pictures, and download one.

use super::{
    Failure, Kind,
    openai::{self, Model},
    web::{self, Cancel, Request, Response},
};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::time::Duration;

/// A model that fits most Macs, reads both text and pictures and can use tools.
pub const RECOMMENDED: &str = "qwen3-vl:4b";
pub const RECOMMENDED_SIZE: &str = "3.3 GB";
pub const DOWNLOAD_PAGE: &str = "https://ollama.com/download/mac";

/// The address of Ollama's own language, beside the one of OpenAI.
fn native(address: &str, path: &str) -> String {
    let base = address.trim().trim_end_matches('/');
    format!("{}/api/{path}", base.strip_suffix("/v1").unwrap_or(base))
}

fn post(address: &str, body: Value, patience: Duration, started: impl FnOnce(Cancel)) -> Result<Response> {
    let headers = vec![("Accept", "application/json".to_string()), ("Content-Type", "application/json".to_string())];
    web::send(Request { address, headers, body: Some(body.to_string().into_bytes()), follows_redirects: false, patience }, started)
}

/// The installed models, with whether each one can look at pictures and use tools.
pub fn models(address: &str) -> Result<Vec<Model>, Failure> {
    let version = web::send(Request { address: &native(address, "version"), headers: vec![], body: None, follows_redirects: false, patience: Duration::from_secs(5) }, |_| {});
    let version = version.map_err(|_| Failure::new(Kind::Network, "Couldn't reach Ollama. Open it, or download it if it isn't installed on this Mac."))?;
    let is_ollama = version.status == 200 && version.all(64 * 1024).is_ok_and(|body| serde_json::from_slice::<Value>(&body).is_ok_and(|json| json["version"].is_string()));
    if !is_ollama {
        return Err(Failure::new(Kind::Settings, "Ollama is not at this address. Check the endpoint in Connection settings."));
    }
    let show = native(address, "show");
    let abilities = |model: &Model| {
        let response = post(&show, json!({ "model": model.id }), web::SOON, |_| {}).ok().filter(|response| response.status == 200)?;
        let detail: Value = serde_json::from_slice(&response.all(16 * 1024 * 1024).ok()?).ok()?;
        let known = detail["capabilities"].as_array()?;
        Some(["vision", "tools"].map(|name| known.iter().any(|capability| capability == name)))
    };
    let mut models = openai::models(address, None)?;
    std::thread::scope(|scope| {
        for model in &mut models {
            scope.spawn(|| (model.sees, model.acts) = abilities(model).map_or((None, None), |[sees, acts]| (Some(sees), Some(acts))));
        }
    });
    Ok(models)
}

/// How far a download is, in words and as a share of the whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    pub words: String,
    pub share: Option<f32>,
}

/// Follows a download. Only its largest part says how far it is.
#[derive(Default)]
struct Reader {
    waiting: Vec<u8>,
    largest: f64,
    last: Option<f32>,
}

impl Reader {
    fn push(&mut self, data: &[u8], progress: &mut impl FnMut(Progress)) -> Result<()> {
        self.waiting.extend(data);
        while let Some(end) = self.waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.waiting.drain(..=end).collect();
            let Ok(update) = serde_json::from_slice::<Value>(&line) else { continue };
            if let Some(error) = update["error"].as_str() {
                bail!("{error}");
            }
            progress(self.read(&update));
        }
        Ok(())
    }

    fn read(&mut self, update: &Value) -> Progress {
        let number = |name: &str| update[name].as_f64().unwrap_or_default();
        let (total, completed) = (number("total"), number("completed"));
        let status = update["status"].as_str().unwrap_or_default().to_lowercase();
        let word = match status.as_str() {
            status if status.contains("writing") || status.contains("removing") || status.contains("success") => "Finishing",
            status if status.contains("manifest") => "Preparing",
            status if status.contains("verifying") => "Verifying",
            _ => "Downloading",
        };
        if total > 0. && total >= self.largest {
            self.largest = total;
            self.last = Some((completed / total).clamp(0., 1.) as f32);
            return Progress { words: format!("{word} · {} of {}", size(completed), size(total)), share: self.last };
        }
        Progress { words: format!("{word}…"), share: self.last }
    }
}

fn size(bytes: f64) -> String {
    match bytes {
        _ if bytes >= 9.95e9 => format!("{:.0} GB", bytes / 1e9),
        _ if bytes >= 1e9 => format!("{:.1} GB", bytes / 1e9),
        _ if bytes >= 1e6 => format!("{:.0} MB", bytes / 1e6),
        _ if bytes > 0. => format!("{:.0} KB", (bytes / 1e3).max(1.)),
        _ => "0 MB".to_string(),
    }
}

pub fn download(address: &str, model: &str, started: impl FnOnce(Cancel), mut progress: impl FnMut(Progress)) -> Result<()> {
    let mut response = post(&native(address, "pull"), json!({ "name": model, "stream": true }), web::THINKING, started)?;
    ensure!(response.status == 200, "Ollama returned HTTP {} while downloading the model.", response.status);
    let mut reader = Reader::default();
    while let Some(data) = response.next_chunk()? {
        reader.push(&data, &mut progress)?;
    }
    reader.push(b"\n", &mut progress)
}

/// Loads a model and waits for its first word.
pub fn wake(address: &str, model: &str) -> Result<()> {
    let body = json!({ "model": model, "messages": [{ "role": "user", "content": "Reply with the single word ready." }], "stream": false, "temperature": 0, "max_tokens": 8 });
    let response = post(&format!("{}/chat/completions", address.trim().trim_end_matches('/')), body, Duration::from_secs(120), |_| {})?;
    ensure!(response.status == 200, "Ollama returned HTTP {} while checking {model}.", response.status);
    let json: Value = serde_json::from_slice(&response.all(1024 * 1024)?)?;
    ensure!(json["choices"][0]["message"]["content"].as_str().is_some_and(|text| !text.trim().is_empty()), "The model loaded, but did not return a response.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_largest_part_of_a_download_moves_the_bar() {
        let (mut reader, mut seen) = (Reader::default(), vec![]);
        let lines = "{\"status\":\"pulling manifest\"}\n{\"status\":\"pulling a\",\"total\":4000000000,\"completed\":1000000000}\n{\"status\":\"pulling b\",\"total\":500,\"completed\":500}\n{\"status\":\"success\"}\n";
        for piece in lines.as_bytes().chunks(7) {
            reader.push(piece, &mut |progress| seen.push((progress.words, progress.share))).unwrap();
        }
        let expected = [("Preparing…", None), ("Downloading · 1.0 GB of 4.0 GB", Some(0.25)), ("Downloading…", Some(0.25)), ("Finishing…", Some(0.25))];
        assert_eq!(seen, expected.map(|(words, share)| (words.to_string(), share)));
        assert_eq!(reader.push(b"{\"error\":\"no space\"}\n", &mut |_| {}).unwrap_err().to_string(), "no space");
    }

    #[test]
    fn its_own_address_is_beside_the_one_of_openai() {
        assert_eq!(native("http://localhost:11434/v1/", "pull"), "http://localhost:11434/api/pull");
        assert_eq!(native("http://box:1", "show"), "http://box:1/api/show");
    }
}
