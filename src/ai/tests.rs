//! Nothing here reaches a real provider. A small server on this Mac and the stand-ins in tests/stubs answer instead.

use super::*;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Once, mpsc},
    time::{Duration, Instant},
};

/// Answers one request after another. `reply` gets the first line and headers, and the body.
pub(crate) fn serve(reply: impl Fn(&str, &str, &mut TcpStream) + Send + 'static) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut head = String::new();
            while reader.read_line(&mut head).unwrap() > 2 {}
            let length = head.lines().find_map(|line| line.to_lowercase().strip_prefix("content-length:").and_then(|n| n.trim().parse().ok())).unwrap_or(0);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            reply(&head, &String::from_utf8(body).unwrap(), &mut stream);
        }
    });
    address
}

pub(crate) fn event(text: &str) -> String {
    format!("data: {}\n\n", json!({ "choices": [{ "delta": { "content": text } }] }))
}

pub(crate) const STREAM: &str = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";

pub(crate) fn server(address: &str) -> Provider {
    Provider::Server(openai::Server { address: format!("{address}/v1"), key: Some("test-key".into()), model: "m".into(), reasoning: "low".into() })
}

fn agent(agent: Agent, model: &str) -> Provider {
    static STUBS: Once = Once::new();
    // SAFETY: Only this function changes the environment, once, before a tool is started.
    STUBS.call_once(|| unsafe { std::env::set_var("COMMONPLACE_AGENT_DIR", concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stubs")) });
    let home = std::env::temp_dir().join(format!("commonplace-codex-{}", crate::book::ids::short()));
    Provider::Agent { agent, model: model.into(), reasoning: "low".into(), home }
}

fn question(text: &str) -> Value {
    json!([{ "role": "system", "content": "Be short." }, { "role": "user", "content": text }])
}

fn collect(provider: Provider, messages: Value, fallback: Option<&str>) -> (Option<String>, String, Result<String, Failure>) {
    let (sender, parts) = mpsc::channel();
    let home = if let Provider::Agent { home, .. } = &provider { Some(home.clone()) } else { None };
    ask(move || Ok(provider), move || messages, 0.4, fallback.map(str::to_string), move |part| drop(sender.send(part)));
    let (mut title, mut text) = (None, String::new());
    loop {
        match parts.recv_timeout(Duration::from_secs(20)).expect("the answer ends") {
            Part::Title(found) => assert!(title.replace(found).is_none(), "one title"),
            Part::Text(part) => text += &part,
            Part::End(result) => {
                home.map(std::fs::remove_dir_all);
                return (title, text, result);
            }
        }
    }
}

#[test]
fn a_server_streams_an_answer_with_a_title() {
    let (seen, requests) = mpsc::channel();
    let address = serve(move |head, body, stream| {
        seen.send((head.to_string(), serde_json::from_str::<Value>(body).unwrap())).unwrap();
        stream.write_all((STREAM.to_string() + "data: {\"model\":\"resolved\"}\n\n" + &event("TITLE: Na") + &event("me\n\nHello ") + &event("漢字") + "data: [DONE]\n\n").as_bytes()).unwrap();
    });
    let answer = collect(server(&address), question("?"), Some("Fallback"));
    assert_eq!(answer, (Some("Name".into()), "Hello 漢字".into(), Ok("resolved".into())));
    let (head, body) = requests.recv().unwrap();
    assert!(head.starts_with("POST /v1/chat/completions ") && head.contains("Bearer test-key"), "{head}");
    assert_eq!((&body["model"], &body["stream"], &body["reasoning_effort"], &body["temperature"]), (&json!("m"), &json!(true), &json!("low"), &json!(0.4)));
}

#[test]
fn a_refusal_and_a_dead_server_are_different_failures() {
    let refusing = serve(|_, _, stream| stream.write_all(b"HTTP/1.1 401 No\r\nContent-Length: 31\r\nConnection: close\r\n\r\n{\"error\":{\"message\":\"Wrong key\"}}").unwrap());
    let (_, _, result) = collect(server(&refusing), question("?"), None);
    assert_eq!(result.unwrap_err().kind, Kind::Refused);
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let (_, _, result) = collect(server(&format!("http://{closed}")), question("?"), None);
    assert_eq!(result.unwrap_err().kind, Kind::Network);
}

#[test]
fn a_key_never_follows_a_redirect() {
    let (seen, requests) = mpsc::channel();
    let other = serve(move |head, _, _| seen.send(head.to_string()).unwrap());
    let redirecting = serve(move |_, _, stream| stream.write_all(format!("HTTP/1.1 307 Go\r\nLocation: {other}/v1/chat/completions\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).unwrap());
    let (_, _, result) = collect(server(&redirecting), question("?"), None);
    assert!(result.is_err());
    assert!(requests.recv_timeout(Duration::from_millis(300)).is_err(), "the other server was asked");
}

#[test]
fn stopping_closes_the_connection() {
    let (closed, wait) = mpsc::channel();
    let address = serve(move |_, _, stream| {
        stream.write_all((STREAM.to_string() + &event("first")).as_bytes()).unwrap();
        // The connection is closed when nothing more can be written.
        let start = Instant::now();
        while stream.write_all(b": wait\n").is_ok() && start.elapsed() < Duration::from_secs(10) {
            std::thread::sleep(Duration::from_millis(20));
        }
        closed.send(start.elapsed()).unwrap();
    });
    let (sender, parts) = mpsc::channel();
    let provider = server(&address);
    let stop = ask(move || Ok(provider), move || question("?"), 0.4, None, move |part| drop(sender.send(part)));
    assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::Text("first".into()));
    stop.stop();
    assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::End(Err(Failure::new(Kind::Stopped, "Stopped."))));
    assert!(wait.recv_timeout(Duration::from_secs(12)).unwrap() < Duration::from_secs(5));
}

#[test]
fn both_tools_answer() {
    for (tool, model) in [(Agent::Claude, "claude-sonnet-fake"), (Agent::Codex, "m")] {
        // An answer without a title ends with a line break, as in the original.
        assert_eq!(collect(agent(tool, "m"), question("hello"), Some("Fallback")), (Some("Fallback".into()), "OK\n".into(), Ok(model.into())), "{tool:?}");
    }
}

#[test]
fn only_models_that_can_see_get_pictures() {
    let picture = json!([{ "role": "user", "content": [{ "type": "text", "text": "color?" }, { "type": "image_url", "image_url": { "url": "data:image/png;base64,AAAA" } }] }]);
    assert_eq!(collect(agent(Agent::Claude, "m"), picture.clone(), None).1, "RED");
    // The second model of the stand-in for Codex cannot see.
    assert_eq!(collect(agent(Agent::Codex, "gpt-second"), picture, None).2.unwrap_err().kind, Kind::NoImages);
}

#[test]
fn a_signed_out_tool_says_how_to_sign_in() {
    let (_, _, result) = collect(agent(Agent::Claude, "m"), question("SIGNED_OUT"), None);
    let failure = result.unwrap_err();
    assert_eq!((failure.kind, failure.message.as_str()), (Kind::SignedOut, "Claude Code is signed out. Run `claude /login` and try again."));
    let (_, _, result) = collect(agent(Agent::Claude, "m"), question("RAW_FAILURE"), None);
    assert!(!result.unwrap_err().message.contains("/Users/private"));
}

#[test]
fn stopping_ends_a_tool() {
    for tool in [Agent::Claude, Agent::Codex] {
        let (sender, parts) = mpsc::channel();
        let provider = agent(tool, "m");
        let Provider::Agent { home, .. } = provider.clone() else { unreachable!() };
        let stop = ask(move || Ok(provider), move || question("SLOW"), 0.4, None, move |part| drop(sender.send(part)));
        if tool == Agent::Claude {
            assert_eq!(parts.recv_timeout(Duration::from_secs(10)).unwrap(), Part::Text("working".into()));
        } else {
            std::thread::sleep(Duration::from_millis(600));
        }
        stop.stop();
        assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::End(Err(Failure::new(Kind::Stopped, "Stopped."))), "{tool:?}");
        let _ = std::fs::remove_dir_all(home);
    }
}

#[test]
fn both_tools_list_their_models() {
    let Provider::Agent { home, .. } = agent(Agent::Codex, "") else { unreachable!() };
    let claude = agents::models(Agent::Claude, &home).unwrap();
    assert_eq!(claude.iter().map(|model| model.name.as_str()).collect::<Vec<_>>(), ["Sonnet", "Opus", "Haiku", "Fable", "Sonnet · 1M context", "Opus · 1M context", "Fable · 1M context", "Opusplan"]);
    let codex = agents::models(Agent::Codex, &home).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    assert_eq!(codex.iter().map(|model| (model.id.as_str(), model.sees, model.reasoning.len())).collect::<Vec<_>>(), [("gpt-fake", Some(true), 3), ("gpt-second", Some(false), 1)]);
}

#[test]
fn a_tool_may_spread_json_over_lines_and_print_other_lines() {
    let (sender, values) = mpsc::channel();
    agents::read_values("{\n  \"a\": 1\n}\nUpdate available\n{\"b\":2}\n".as_bytes(), &sender);
    drop(sender);
    assert_eq!(values.iter().collect::<Vec<_>>(), [json!({ "a": 1 }), json!({ "b": 2 })]);
}

#[test]
fn a_server_lists_its_models() {
    let address = serve(|head, _, stream| {
        assert!(head.starts_with("GET /v1/models "));
        let body = r#"{"data":[{"id":"a/b","name":"Maker: Name","architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.000003","completion":"0.000015"}},{"id":"embed-1"},{"id":"plain"}]}"#;
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    let models = openai::models(&format!("{address}/v1/"), None).unwrap();
    assert_eq!(models.iter().map(|model| (model.name.as_str(), model.sees)).collect::<Vec<_>>(), [("Name", Some(true)), ("plain", None)]);
    assert_eq!(models[0].price.map(|(a, b)| (a.round(), b.round())), Some((3., 15.)));
    assert_eq!(openai::models("api.example.com", None).unwrap_err().kind, Kind::Settings);
}
