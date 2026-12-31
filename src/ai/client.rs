//! The other side of an MCP server on the web that the person has added: which tools it has, and calls to them. The app opens a
//! session with a handshake, as the versions of the protocol up to 2025-11-25 want it.

use super::web::{self, Request, Response};
use regex::Regex;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};

const VERSION: &str = "2025-11-25";
/// How long a tool may work without a word.
const WORKING: Duration = Duration::from_secs(120);
/// The most bytes that the model gets from one call. Claude Code keeps results of more than about 25,000 tokens from the model.
const LONGEST: usize = 80_000;
/// The most letters of a reason that a server gives.
const LONGEST_REASON: usize = 180;
/// The most bytes that a server may send at once.
const LARGEST: usize = 16 * 1024 * 1024;
/// The most pages of tools that the app asks for.
const MOST_PAGES: usize = 100;

/// Where a server says how to sign in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Challenge {
    /// The address of the description of its sign-in.
    pub metadata: Option<String>,
    /// What to ask for.
    pub scope: Option<String>,
}

/// Why a server did not do what it was asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Problem {
    SignIn(Challenge),
    /// The server has forgotten the session. It did nothing.
    SessionOver,
    Failed(String),
}

impl Challenge {
    /// Reads `Bearer resource_metadata="…", scope="…"`.
    fn read(header: &str) -> Challenge {
        static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(\w+)=(?:"([^"]*)"|([^\s,]+))"#).expect("the pattern is right"));
        let field = |name: &str| FIELD.captures_iter(header).find(|found| found[1].eq_ignore_ascii_case(name)).and_then(|found| Some(found.get(2).or(found.get(3))?.as_str().to_string()));
        Challenge { metadata: field("resource_metadata"), scope: field("scope") }
    }
}

pub struct Session {
    address: String,
    token: Option<String>,
    id: Option<String>,
    /// The version of the protocol that the server chose.
    version: Option<String>,
    requests: u64,
    /// What the server calls itself.
    pub name: String,
}

impl Session {
    pub fn open(address: &str, token: Option<&str>) -> Result<Session, Problem> {
        let mut session = Session { address: address.to_string(), token: token.map(str::to_string), id: None, version: None, requests: 0, name: String::new() };
        let client = json!({ "name": "commonplace", "title": "Commonplace", "version": env!("CARGO_PKG_VERSION") });
        let hello = session.request("initialize", json!({ "protocolVersion": VERSION, "capabilities": {}, "clientInfo": client }))?;
        session.version = Some(hello["protocolVersion"].as_str().unwrap_or(VERSION).to_string());
        let own = &hello["serverInfo"];
        session.name = own["title"].as_str().or(own["name"].as_str()).unwrap_or_default().trim().to_string();
        session.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        Ok(session)
    }

    /// The definitions of the tools, with only what a model needs.
    pub fn tools(&mut self) -> Result<Vec<Value>, Problem> {
        let (mut tools, mut params) = (vec![], json!({}));
        for _ in 0..MOST_PAGES {
            let page = self.request("tools/list", params)?;
            let listed = page["tools"].as_array().into_iter().flatten().filter(|tool| tool["name"].is_string() && tool["inputSchema"].is_object());
            tools.extend(listed.map(|tool| json!({ "name": tool["name"], "description": tool["description"].as_str().unwrap_or_default(), "inputSchema": tool["inputSchema"] })));
            // An empty cursor leads to a page too.
            if !page["nextCursor"].is_string() {
                break;
            }
            params = json!({ "cursor": page["nextCursor"] });
        }
        Ok(tools)
    }

    /// What the tool said, or what went wrong in it, for the model.
    pub fn call(&mut self, name: &str, args: &Value) -> Result<Value, Problem> {
        self.request("tools/call", json!({ "name": name, "arguments": args })).map(|result| said(&result))
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value, Problem> {
        self.requests += 1;
        let id = self.requests;
        let response = self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        if let Some(session) = response.header("mcp-session-id") {
            self.id = Some(session.to_string());
        }
        let mut message = reply(response, id).map_err(|error| Problem::Failed(error.to_string()))?;
        if !message["error"].is_null() {
            return Err(Problem::Failed(reason(message["error"]["message"].as_str().unwrap_or("The server returned an error."))));
        }
        Ok(message["result"].take())
    }

    fn send(&self, message: &Value) -> Result<Response, Problem> {
        let mut headers = vec![("Content-Type", "application/json".to_string()), ("Accept", "application/json, text/event-stream".to_string())];
        headers.extend(self.token.as_ref().map(|token| ("Authorization", format!("Bearer {token}"))));
        headers.extend(self.id.as_ref().map(|id| ("Mcp-Session-Id", id.clone())));
        headers.extend(self.version.as_ref().map(|version| ("MCP-Protocol-Version", version.clone())));
        let patience = if message["method"] == "tools/call" { WORKING } else { web::SOON };
        let request = Request { address: &self.address, headers, body: Some(message.to_string().into_bytes()), follows_redirects: false, patience };
        let response = web::send(request, |_| {}).map_err(|error| Problem::Failed(error.to_string()))?;
        match response.status {
            200..300 => Ok(response),
            401 => Err(Problem::SignIn(response.header("www-authenticate").map(Challenge::read).unwrap_or_default())),
            404 if self.id.is_some() => Err(Problem::SessionOver),
            status => {
                let body: Value = response.all(LARGEST).ok().and_then(|body| serde_json::from_slice(&body).ok()).unwrap_or_default();
                let detail = body["error"]["message"].as_str().or(body["error_description"].as_str());
                let reason = reason(detail.unwrap_or("Check the server URL."));
                Err(Problem::Failed(format!("The server returned HTTP {status}. {reason}")))
            }
        }
    }
}

/// The person reads it in one line of the settings.
fn reason(words: &str) -> String {
    words.chars().take(LONGEST_REASON).collect()
}

/// Finds the answer to a request, alone or in a stream of events with other messages.
fn reply(mut response: Response, id: u64) -> anyhow::Result<Value> {
    if response.content_type != "text/event-stream" {
        return serde_json::from_slice(&response.all(LARGEST)?).map_err(|_| anyhow::anyhow!("The server sent an invalid response."));
    }
    let (mut waiting, mut event, mut size) = (vec![], String::new(), 0);
    while let Some(data) = response.next_chunk()? {
        size += data.len();
        anyhow::ensure!(size <= LARGEST, "The server's response is too large.");
        waiting.extend(data);
        while let Some(end) = waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = waiting.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let line = line.trim_end_matches(['\r', '\n']);
            if let Some(data) = line.strip_prefix("data:") {
                event = event + data + "\n";
            } else if line.is_empty()
                && let Ok(message) = serde_json::from_str::<Value>(&std::mem::take(&mut event))
                && message["id"] == id
            {
                return Ok(message);
            }
        }
    }
    anyhow::bail!("The server closed the connection.")
}

/// The words of a result. Models get no pictures from tools.
fn said(result: &Value) -> Value {
    let words = |part: &Value| part["text"].as_str().or(part["resource"]["text"].as_str()).or(part["uri"].as_str()).map(str::to_string);
    let mut text = result["content"].as_array().into_iter().flatten().filter_map(words).collect::<Vec<_>>().join("\n\n");
    if text.is_empty() && !result["structuredContent"].is_null() {
        text = result["structuredContent"].to_string();
    }
    let end = text.floor_char_boundary(LONGEST);
    if result["isError"] == true {
        return json!({ "error": "tool_failed", "message": text[..end] });
    }
    let mut said = json!({ "text": text[..end] });
    if end < text.len() {
        said["is_cut"] = true.into();
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::tests::service::service;

    #[test]
    fn a_session_lists_the_tools_of_every_page_and_calls_them() {
        let (address, state) = service(false);
        let mut session = Session::open(&address, None).unwrap();
        assert_eq!(session.name, "Paper Search");
        let tools = session.tools().unwrap();
        assert_eq!(tools[0], json!({ "name": "search", "description": "Finds papers.", "inputSchema": { "type": "object", "properties": { "query": { "type": "string" } } } }));
        assert_eq!((tools.len(), &tools[1]["name"]), (2, &json!("break")));
        assert_eq!(session.call("search", &json!({ "query": "deltas" })), Ok(json!({ "text": "Two papers." })));
        assert_eq!(state.lock().unwrap().calls, [("search".to_string(), json!({ "query": "deltas" }))]);
        assert_eq!(session.call("break", &json!({})), Ok(json!({ "error": "tool_failed", "message": "It broke." })));
    }

    #[test]
    fn a_server_that_wants_a_sign_in_says_where() {
        let (address, _) = service(true);
        let metadata = address.replace("/mcp", "/metadata");
        assert_eq!(Session::open(&address, Some("old")).err(), Some(Problem::SignIn(Challenge { metadata: Some(metadata), scope: Some("search".into()) })));
    }

    #[test]
    fn a_session_that_the_server_forgot_is_over() {
        let (address, state) = service(false);
        let mut session = Session::open(&address, None).unwrap();
        state.lock().unwrap().forgotten = 1;
        assert_eq!(session.call("search", &json!({})), Err(Problem::SessionOver));
    }

    #[test]
    fn the_token_never_follows_a_redirect() {
        let (other, state) = service(false);
        let address = crate::ai::tests::serve(move |_, _, stream| {
            std::io::Write::write_all(stream, format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {other}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        });
        assert!(matches!(Session::open(&address, Some("secret")), Err(Problem::Failed(words)) if words.starts_with("The server returned HTTP 307.")));
        assert_eq!(state.lock().unwrap().sessions, 0);
    }

    #[test]
    fn a_long_reason_of_the_server_is_cut() {
        let (address, state) = service(false);
        state.lock().unwrap().is_broken = true;
        let Err(Problem::Failed(words)) = Session::open(&address, None).unwrap().tools() else { panic!("it listed its tools") };
        assert!(words.starts_with("Broken.") && words.chars().count() == LONGEST_REASON, "{}", words.len());
    }

    #[test]
    fn a_page_that_is_no_mcp_server_says_so() {
        let (address, _) = service(false);
        let Some(Problem::Failed(words)) = Session::open(&address.replace("/mcp", "/other"), None).err() else { panic!("it opened") };
        assert_eq!(words, "The server returned HTTP 404. Check the server URL.");
    }

    #[test]
    fn a_long_result_is_cut_between_two_letters() {
        let result = json!({ "content": [{ "type": "text", "text": "ö".repeat(LONGEST) }] });
        let said = said(&result);
        assert_eq!((said["text"].as_str().unwrap().len(), &said["is_cut"]), (LONGEST, &json!(true)));
        let failure = super::said(&json!({ "content": result["content"], "isError": true }));
        assert_eq!((failure["message"].as_str().unwrap().len(), &failure["error"]), (LONGEST, &json!("tool_failed")));
        assert_eq!(super::said(&json!({ "content": [], "structuredContent": { "count": 2 } })), json!({ "text": "{\"count\":2}" }));
    }
}
