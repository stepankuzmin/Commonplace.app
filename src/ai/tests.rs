//! Nothing here reaches a real provider. A small server on this Mac and the stand-ins in tests/stubs answer instead.

use super::*;
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::net::UnixStream,
    sync::{Once, mpsc},
    time::{Duration, Instant},
};

pub(crate) mod service;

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
    collect_with(provider, messages, fallback, None)
}

fn collect_with(provider: Provider, messages: Value, fallback: Option<&str>, tools: Option<tools::Tools>) -> (Option<String>, String, Result<String, Failure>) {
    let (sender, parts) = mpsc::channel();
    let home = if let Provider::Agent { home, .. } = &provider { Some(home.clone()) } else { None };
    ask(move || Ok(provider), move || messages, 0.4, fallback.map(str::to_string), tools, move |part| drop(sender.send(part)));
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
fn a_request_says_nothing_about_the_mac_or_the_person() {
    let (seen, requests) = mpsc::channel();
    let address = serve(move |head, _, stream| {
        seen.send(head.to_string()).unwrap();
        stream.write_all((STREAM.to_string() + &event("OK")).as_bytes()).unwrap();
    });
    collect(server(&address), question("?"), None).2.unwrap();
    let head = requests.recv().unwrap();
    let header = |name: &str| head.lines().find_map(|line| line.split_once(": ").filter(|(known, _)| known.eq_ignore_ascii_case(name))).map(|(_, value)| value);
    assert_eq!((header("User-Agent"), header("Accept-Language")), (Some("Commonplace"), Some("*")), "{head}");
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
    let stop = ask(move || Ok(provider), move || question("?"), 0.4, None, None, move |part| drop(sender.send(part)));
    assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::Text("first".into()));
    stop.stop();
    assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::End(Err(Failure::new(Kind::Stopped, "Stopped."))));
    assert!(wait.recv_timeout(Duration::from_secs(12)).unwrap() < Duration::from_secs(5));
}

#[test]
fn an_answer_that_waits_for_the_person_can_be_stopped() {
    let address = serve(|_, _, stream| {
        let call = format!("data: {}\n\n", json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c", "function": { "name": "use_web", "arguments": "{}" } }] } }] }));
        stream.write_all((STREAM.to_string() + &call).as_bytes()).unwrap();
    });
    let (asked, questions) = mpsc::channel();
    let asked = std::sync::Mutex::new(asked);
    let web = tools::Web::new(Default::default(), move |_| {
        let (reply, decision) = mpsc::channel::<bool>();
        asked.lock().unwrap().send(reply).unwrap();
        decision.recv().unwrap_or(false)
    });
    let (sender, parts) = mpsc::channel();
    let provider = server(&address);
    let stop = ask(move || Ok(provider), move || question("?"), 0.4, None, Some(looking(Some(web)).0), move |part| drop(sender.send(part)));
    let waiting = questions.recv_timeout(Duration::from_secs(5)).unwrap();
    stop.stop();
    drop(waiting);
    assert_eq!(parts.recv_timeout(Duration::from_secs(5)).unwrap(), Part::End(Err(Failure::new(Kind::Stopped, "Stopped."))));
}

#[test]
fn both_tools_answer() {
    for (tool, model) in [(Agent::Claude, "claude-sonnet-fake"), (Agent::Codex, "m")] {
        // An answer without a title ends with a line break.
        assert_eq!(collect(agent(tool, "m"), question("hello"), Some("Fallback")), (Some("Fallback".into()), "OK\n".into(), Ok(model.into())), "{tool:?}");
    }
}

#[test]
fn both_tools_send_no_statistics_about_the_person() {
    assert_eq!(collect(agent(Agent::Claude, "m"), question("WHAT_IS_OFF"), None).1.trim(), "DISABLE_TELEMETRY DISABLE_ERROR_REPORTING");
    let Provider::Agent { home, .. } = agent(Agent::Codex, "") else { unreachable!() };
    agents::prepare_home(&home).unwrap();
    let settings = std::fs::read_to_string(home.join("config.toml")).unwrap();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(settings.contains("\n[analytics]\nenabled = false\n") && settings.contains("\n[history]\npersistence = \"none\"\n"), "{settings}");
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
        let stop = ask(move || Ok(provider), move || question("SLOW"), 0.4, None, None, move |part| drop(sender.send(part)));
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
        let body = r#"{"data":[{"id":"a/b","name":"Maker: Name","architecture":{"input_modalities":["text","image"]},"pricing":{"prompt":"0.000003","completion":"0.000015"}},{"id":"embed-1"},{"id":"plain","supported_parameters":["temperature"]},{"id":"actor","supported_parameters":["tools"]}]}"#;
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    });
    let models = openai::models(&format!("{address}/v1/"), None).unwrap();
    assert_eq!(models.iter().map(|model| (model.name.as_str(), model.sees)).collect::<Vec<_>>(), [("Name", Some(true)), ("plain", None), ("actor", None)]);
    assert_eq!(models.iter().map(|model| model.acts).collect::<Vec<_>>(), [None, Some(false), Some(true)]);
    assert_eq!(models[0].price.map(|(a, b)| (a.round(), b.round())), Some((3., 15.)));
    assert_eq!(openai::models("api.example.com", None).unwrap_err().kind, Kind::Settings);
}

/// Tools that remember what they were asked, and find 18 wherever they look.
fn looking(web: Option<tools::Web>) -> (tools::Tools, mpsc::Receiver<(String, Value)>) {
    let (sender, calls) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let run = move |name: &str, args: &Value| {
        sender.lock().unwrap().send((name.to_string(), args.clone())).unwrap();
        if name == "read" { json!({ "text": "18" }) } else { json!({ "error": "invalid_action", "message": "No." }) }
    };
    (tools::Tools { list: vec![json!({ "name": "read", "description": "Reads.", "inputSchema": { "type": "object" } })], run: std::sync::Arc::new(run), web }, calls)
}

#[test]
fn a_server_uses_tools_until_it_has_an_answer() {
    let (seen, requests) = mpsc::channel();
    let address = serve(move |_, body, stream| {
        let body: Value = serde_json::from_str(body).unwrap();
        let piece = |delta: Value| format!("data: {}\n\n", json!({ "choices": [{ "delta": delta }] }));
        let answer = match body["messages"].as_array().unwrap().len() {
            // The name and the arguments arrive in pieces, and two calls come at once.
            2 => event("Let me look.") + &piece(json!({ "tool_calls": [{ "index": 0, "id": "c1", "function": { "name": "read", "arguments": "{\"ids\":" } }], "reasoning_details": [{ "type": "x" }] }))
                + &piece(json!({ "tool_calls": [{ "index": 0, "function": { "arguments": "[\"east\"]}" } }, { "index": 1, "id": "c2", "function": { "name": "other", "arguments": "nonsense" } }] })),
            _ => event("It is 18."),
        };
        seen.send(body).unwrap();
        stream.write_all((STREAM.to_string() + &answer).as_bytes()).unwrap();
    });
    let (tools, calls) = looking(None);
    let (_, text, result) = collect_with(server(&address), question("How much?"), None, Some(tools));
    assert_eq!((text.as_str(), result), ("Let me look.\n\nIt is 18.", Ok("m".into())));
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [("read".into(), json!({ "ids": ["east"] }))], "arguments that are no JSON reach nobody");
    let (first, second) = (requests.recv().unwrap(), requests.recv().unwrap());
    assert_eq!((&first["tools"][0]["function"]["name"], first["tools"].as_array().unwrap().len()), (&json!("read"), 1));
    let said = &second["messages"];
    assert_eq!((&said[2]["tool_calls"][0]["function"]["arguments"], &said[2]["reasoning_details"][0]["type"]), (&json!("{\"ids\":[\"east\"]}"), &json!("x")));
    assert_eq!((&said[3]["tool_call_id"], &said[3]["content"], &said[4]["tool_call_id"]), (&json!("c1"), &json!("{\"text\":\"18\"}"), &json!("c2")));
}

#[test]
fn a_model_that_only_uses_tools_has_to_answer_in_the_end() {
    let address = serve(|_, body, stream| {
        let body: Value = serde_json::from_str(body).unwrap();
        let call = format!("data: {}\n\n", json!({ "choices": [{ "message": { "tool_calls": [{ "id": "c", "function": { "name": "read", "arguments": {} } }] } }] }));
        stream.write_all((STREAM.to_string() + &if body["tool_choice"] == "none" { event("Enough.") } else { call }).as_bytes()).unwrap();
    });
    let (tools, calls) = looking(None);
    assert_eq!(collect_with(server(&address), question("?"), None, Some(tools)).1, "Enough.");
    assert_eq!(calls.try_iter().count(), tools::MOST_ROUNDS);
}

#[test]
fn a_model_without_tools_says_so() {
    let body = r#"{"error":{"message":"No endpoints found that support tool use."}}"#;
    let address = serve(move |_, _, stream| stream.write_all(format!("HTTP/1.1 404 No\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap());
    let failure = collect_with(server(&address), question("?"), None, Some(looking(None).0)).2.unwrap_err();
    assert!(failure.kind == Kind::Model && failure.message.starts_with("This model cannot use tools"));
}

#[test]
fn claude_code_and_codex_use_the_tools_of_the_app() {
    for tool in [Agent::Claude, Agent::Codex] {
        let (tools, calls) = looking(None);
        let (_, text, result) = collect_with(agent(tool, "m"), question("USE_TOOL"), None, Some(tools));
        assert!(result.is_ok(), "{tool:?}: {result:?}");
        assert_eq!(text, "Let me look.\n\nIt is {\"text\":\"18\"}.", "{tool:?}");
        assert_eq!(calls.try_iter().collect::<Vec<_>>(), [("read".into(), json!({ "ids": ["east"] }))], "{tool:?}");
    }
}

#[test]
fn claude_code_and_codex_ask_the_person_before_they_search() {
    for tool in [Agent::Claude, Agent::Codex] {
        for (is_allowed, answer) in [(true, "Let me look.\n\nMoles dig."), (false, "Let me look.\n\nNo web.")] {
            let (sender, wishes) = mpsc::channel();
            let sender = std::sync::Mutex::new(sender);
            let web = tools::Web::new(Default::default(), move |wish| sender.lock().unwrap().send(wish).is_ok() && is_allowed);
            let (_, text, result) = collect_with(agent(tool, "m"), question("USE_WEB"), None, Some(looking(Some(web)).0));
            assert!(result.is_ok(), "{tool:?}: {result:?}");
            assert_eq!(text, answer, "{tool:?}");
            assert_eq!(wishes.try_iter().collect::<Vec<_>>(), [tools::Wish::Search("moles".into())], "{tool:?}");
        }
    }
}

#[test]
fn claude_code_asks_before_it_reads_a_page_that_it_trusts_by_itself() {
    let (sender, wishes) = mpsc::channel();
    let sender = std::sync::Mutex::new(sender);
    let web = tools::Web::new(Default::default(), move |wish| sender.lock().unwrap().send(wish).is_err());
    let (_, text, result) = collect_with(agent(Agent::Claude, "m"), question("READ_DOCS"), None, Some(looking(Some(web)).0));
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(text, "No web.");
    assert_eq!(wishes.try_iter().collect::<Vec<_>>(), [tools::Wish::Page("https://docs.python.org/3/".into())]);
}

#[test]
fn claude_code_waits_a_day_for_the_person() {
    let folder = std::env::temp_dir().join(format!("commonplace-patience-{}", crate::book::ids::short()));
    std::fs::create_dir(&folder).unwrap();
    let served = looking(None).0.serve(&folder).unwrap();
    // Without this, Claude Code gives up on a silent tool after half an hour.
    assert_eq!(served.config["mcpServers"][tools::SERVER]["timeout"], 24 * 60 * 60 * 1000);
    drop(served);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn codex_does_nothing_twice_when_it_goes_on_with_the_web() {
    let (tools, calls) = looking(Some(tools::Web::new(Default::default(), |_| true)));
    let (title, text, result) = collect_with(agent(Agent::Codex, "m"), question("CHANGE_THEN_USE_WEB"), Some("Fallback"), Some(tools));
    assert!(result.is_ok(), "{result:?}");
    assert_eq!(calls.try_iter().collect::<Vec<_>>(), [("read".into(), json!({ "ids": ["east"] }))], "the call ran again");
    assert_eq!((title.as_deref(), text.trim_end()), (Some("Moles"), "Let me look.\n\nMoles dig."), "the title is there once");
}

#[test]
fn the_socket_of_the_tools_closes_and_lets_them_go() {
    let folder = std::env::temp_dir().join(format!("commonplace-socket-{}", crate::book::ids::short()));
    std::fs::create_dir(&folder).unwrap();
    let ping = |stream: &mut UnixStream| {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(stream, "{}", json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })).unwrap();
        let mut reply = String::new();
        BufReader::new(stream).read_line(&mut reply).unwrap();
        assert!(reply.contains("result"), "{reply}");
    };
    let (tools, calls) = looking(None);
    let served = tools.serve(&folder).unwrap();
    drop(tools);
    // A program that starts its server again comes a second time.
    ping(&mut UnixStream::connect(folder.join("tools")).unwrap());
    let mut client = UnixStream::connect(folder.join("tools")).unwrap();
    ping(&mut client);
    drop(served);
    assert_eq!(client.read(&mut [0; 1]).unwrap(), 0, "the connection is still open");
    assert!(UnixStream::connect(folder.join("tools")).is_err(), "the socket still listens");
    assert_eq!(calls.recv_timeout(Duration::from_secs(5)), Err(mpsc::RecvTimeoutError::Disconnected), "the tools are still held");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn claude_code_gets_no_question_with_tools_that_nobody_gave_it() {
    let (tools, _calls) = looking(None);
    let failure = collect_with(agent(Agent::Claude, "with-bash"), question("USE_TOOL"), None, Some(tools)).2.unwrap_err();
    assert!(failure.message.contains("unexpected tools"));
    // Its own tools for the web are fine when the app can ask the person about them.
    for (web, is_fine) in [(None, false), (Some(tools::Web::new(Default::default(), |_| false)), true)] {
        let (tools, _calls) = looking(web);
        assert_eq!(collect_with(agent(Agent::Claude, "with-web"), question("USE_TOOL"), None, Some(tools)).2.is_ok(), is_fine);
    }
}

#[test]
fn a_model_is_asked_whether_it_can_use_tools() {
    let reply = |status: &str, body: &str| format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    let address = serve(move |_, body, stream| {
        let body: Value = serde_json::from_str(body).unwrap();
        let call = format!("data: {}\n\n", json!({ "choices": [{ "delta": { "tool_calls": [{ "index": 0, "id": "c", "function": { "name": "ready", "arguments": "" } }] } }] }));
        let answer = match (body["model"].as_str().unwrap(), body["messages"].as_array().unwrap().len()) {
            ("actor", 1) => STREAM.to_string() + &call,
            ("actor" | "talker", _) => STREAM.to_string() + &event("done"),
            ("without", _) => reply("400 No", r#"{"error":{"message":"without does not support tools"}}"#),
            _ => reply("401 No", r#"{"error":{"message":"No key"}}"#),
        };
        stream.write_all(answer.as_bytes()).unwrap();
    });
    let acts = |model: &str| openai::acts(&openai::Server { address: address.clone(), key: None, model: model.into(), reasoning: String::new() });
    assert_eq!((acts("actor"), acts("talker"), acts("without")), (Ok(true), Ok(false), Ok(false)));
    assert_eq!(acts("other").unwrap_err().kind, Kind::Refused);
}
