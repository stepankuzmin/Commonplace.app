//! A stand-in for an MCP server on the web, with a sign-in of its own, and a browser in which the person approves everything.

use super::*;
use crate::ai::web::{self, Request};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct State {
    /// The access token that counts now. Without one, nobody has to sign in.
    pub token: Option<String>,
    /// How often a new token was given for a refresh token.
    pub renewals: usize,
    /// Whether refresh tokens are refused.
    pub is_revoked: bool,
    /// How many sessions were opened, and how many of the first ones it has forgotten.
    pub sessions: usize,
    pub forgotten: usize,
    /// The names of the tools that were called, with their arguments.
    pub calls: Vec<(String, Value)>,
    /// What the sign-in asked for.
    pub asked: HashMap<String, String>,
    /// What the metadata of the sign-in says instead of the truth.
    pub lie: Option<(&'static str, Value)>,
    /// Whether the server fails to list its tools.
    pub is_broken: bool,
    /// How long a new token is on its way.
    pub delay: Duration,
}

pub(crate) type Shared = Arc<Mutex<State>>;

fn fields(text: &str) -> HashMap<String, String> {
    url::form_urlencoded::parse(text.as_bytes()).into_owned().collect()
}

fn respond(status: &str, headers: &str, body: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
}

/// The server and what it remembers. With `needs_sign_in`, it refuses everyone who has no token.
pub(crate) fn service(needs_sign_in: bool) -> (String, Shared) {
    let state = Shared::default();
    if needs_sign_in {
        state.lock().unwrap().token = Some("nobody has it".into());
    }
    let shared = state.clone();
    let address = serve(move |head, body, stream| {
        let reply = reply(head, body, &mut shared.lock().unwrap());
        if head.starts_with("POST /token") {
            let delay = shared.lock().unwrap().delay;
            std::thread::sleep(delay);
        }
        stream.write_all(reply.as_bytes()).unwrap();
    });
    (format!("{address}/mcp"), state)
}

fn reply(head: &str, body: &str, state: &mut State) -> String {
    let header = |name: &str| head.lines().find_map(|line| line.split_once(": ").filter(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim().to_string()));
    let own = format!("http://{}", header("host").unwrap());
    let path = head.split(' ').nth(1).unwrap();
    let ok = |value: Value| respond("200 OK", "Content-Type: application/json\r\n", &value.to_string());
    match path.split('?').next().unwrap() {
        "/mcp" => {
            if state.token.is_some() && header("authorization") != state.token.as_ref().map(|token| format!("Bearer {token}")) {
                return respond("401 Unauthorized", &format!("WWW-Authenticate: Bearer resource_metadata=\"{own}/metadata\", scope=\"search\"\r\n"), "{}");
            }
            let message: Value = serde_json::from_str(body).unwrap();
            let method = message["method"].as_str().unwrap();
            if method == "initialize" {
                state.sessions += 1;
            } else if !(state.forgotten + 1..=state.sessions).any(|session| header("mcp-session-id") == Some(format!("s{session}"))) {
                return respond("404 Not Found", "", "");
            } else if header("mcp-protocol-version").as_deref() != Some("2025-06-18") {
                return respond("400 Bad Request", "", "");
            }
            if method == "tools/list" && state.is_broken {
                return ok(json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32603, "message": "Broken. ".repeat(1000) } }));
            }
            let schema = json!({ "type": "object", "properties": { "query": { "type": "string" } } });
            let result = match method {
                "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} }, "serverInfo": { "name": "papers", "title": "Paper Search" } }),
                "notifications/initialized" => return respond("202 Accepted", "", ""),
                "tools/list" if message["params"]["cursor"].is_null() => json!({ "tools": [{ "name": "search", "description": "Finds papers.", "inputSchema": schema, "annotations": { "readOnlyHint": true } }], "nextCursor": "" }),
                "tools/list" => json!({ "tools": [{ "name": "break", "inputSchema": schema }] }),
                _ => {
                    let name = message["params"]["name"].as_str().unwrap();
                    state.calls.push((name.to_string(), message["params"]["arguments"].clone()));
                    let is_error = name == "break";
                    json!({ "content": [{ "type": "text", "text": if is_error { "It broke." } else { "Two papers." } }, { "type": "image", "data": "AAAA", "mimeType": "image/png" }], "isError": is_error })
                }
            };
            // An answer may come after a message about something else, and over several lines.
            let answer = json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }).to_string().replacen(",\"result\"", "\ndata: ,\"result\"", 1);
            let progress = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {} });
            let session = if method == "initialize" { format!("Mcp-Session-Id: s{}\r\n", state.sessions) } else { String::new() };
            format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n{session}Connection: close\r\n\r\n: hello\r\n\r\nevent: message\r\ndata: {progress}\r\n\r\ndata: {answer}\n\n")
        }
        "/metadata" => ok(json!({ "resource": own, "authorization_servers": [own], "scopes_supported": ["search", "profile"] })),
        "/.well-known/oauth-authorization-server" => {
            let mut metadata = json!({
                "issuer": own, "authorization_endpoint": format!("{own}/authorize?from=metadata"), "token_endpoint": format!("{own}/token"), "registration_endpoint": format!("{own}/register"),
                "code_challenge_methods_supported": ["S256"], "token_endpoint_auth_methods_supported": ["client_secret_basic", "none"],
            });
            if let Some((name, value)) = &state.lie {
                metadata[*name] = value.clone();
            }
            ok(metadata)
        }
        "/register" => {
            let client: Value = serde_json::from_str(body).unwrap();
            assert_eq!((&client["token_endpoint_auth_method"], &client["application_type"]), (&json!("none"), &json!("native")));
            state.asked.insert("registered".into(), client["redirect_uris"][0].as_str().unwrap().into());
            respond("201 Created", "Content-Type: application/json\r\n", &json!({ "client_id": "client-1" }).to_string())
        }
        "/authorize" => {
            state.asked.extend(fields(path.split_once('?').unwrap().1));
            let asked = |name: &str| state.asked[name].clone();
            assert_eq!(asked("redirect_uri"), asked("registered"));
            respond("302 Found", &format!("Location: {}?code=code-1&state={}\r\n", asked("redirect_uri"), asked("state")), "")
        }
        "/token" => {
            let sent = fields(body);
            assert_eq!((sent["client_id"].as_str(), sent["resource"].as_str()), ("client-1", own.as_str()));
            let is_right = match sent["grant_type"].as_str() {
                "authorization_code" => sent["code"] == "code-1" && BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&sent["code_verifier"])) == state.asked["code_challenge"] && sent["redirect_uri"] == state.asked["registered"],
                // Each refresh token counts once.
                _ => !state.is_revoked && sent["refresh_token"] == format!("refresh-{}", state.renewals),
            };
            if !is_right {
                return respond("400 Bad Request", "Content-Type: application/json\r\n", r#"{"error":"invalid_grant"}"#);
            }
            state.renewals += usize::from(sent["grant_type"] == "refresh_token");
            state.token = Some(format!("access-{}", state.renewals));
            ok(json!({ "access_token": state.token, "token_type": "Bearer", "refresh_token": format!("refresh-{}", state.renewals) }))
        }
        _ => respond("404 Not Found", "", ""),
    }
}

/// Opens a page as a browser does, with everything it redirects to, and gives back what the last page says.
pub(crate) fn visit(address: &str) -> String {
    let response = web::send(Request { address, headers: vec![], body: None, follows_redirects: true, patience: web::SOON }, |_| {}).unwrap();
    String::from_utf8(response.all(1024 * 1024).unwrap()).unwrap()
}
