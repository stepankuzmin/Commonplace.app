//! How full the memory of the agent is. Claude Code and Codex write this into the transcript of each conversation.
//!
//! The agent is a process above this one. Its transcript is the one it has open, or the one that mentions a canvas of this
//! server. Only the counts leave this file, never a word of the conversation.

use super::socket::App;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// How often the transcript is read, and how often a missing one is looked for.
const READ: Duration = Duration::from_millis(1500);
const SEARCH: Duration = Duration::from_secs(5);
/// Codex writes the start of a conversation this close to the start of its process.
const TOLERANCE: Duration = Duration::from_secs(120);
/// The last part of a transcript is enough to find the latest counts.
const TAIL: u64 = 8 * 1024 * 1024;
/// The part in which a transcript must mention a canvas.
const MENTION: u64 = 256 * 1024;
const MOST_ANCESTORS: usize = 12;

/// The models whose memory is known. Claude Code does not write it down, and a guess would be worse than nothing.
const CLAUDE_MODELS: [(&str, u64); 1] = [("claude-fable-5", 1_000_000)];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Claude,
    Codex,
}

#[derive(Clone, PartialEq)]
struct Process {
    id: i32,
    parent: i32,
    /// In seconds and microseconds since 1970. Together with the id it names one process for ever.
    start: (u64, u64),
}

fn process(id: i32) -> Option<Process> {
    // SAFETY: The structure is plain numbers, and the call writes at most its size.
    let info = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        (libc::proc_pidinfo(id, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) == size).then_some(info)?
    };
    Some(Process { id, parent: info.pbi_ppid as i32, start: (info.pbi_start_tvsec, info.pbi_start_tvusec) })
}

fn output(program: &str, arguments: &[&str]) -> String {
    Command::new(program).args(arguments).output().map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string()).unwrap_or_default()
}

fn last_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or_default().to_lowercase()
}

/// Which agent a process is, from the path of its program and its whole command.
fn kind(program: &str, command: &str) -> Option<Kind> {
    let command = command.to_lowercase();
    let names = [last_name(program), last_name(command.split_whitespace().next().unwrap_or_default())];
    if names.iter().any(|name| name == "claude" || name == "claude-code") {
        return Some(Kind::Claude);
    }
    let is_server = ["app-server", "app_server", "app server", "appserver"].iter().any(|word| command.contains(word));
    (!is_server && names.iter().any(|name| name == "codex")).then_some(Kind::Codex)
}

/// The agent that started this server, perhaps through other programs.
fn find_agent() -> Option<(Kind, Process)> {
    let mut next = std::os::unix::process::parent_id() as i32;
    for _ in 0..MOST_ANCESTORS {
        let found = process(next).filter(|_| next > 1)?;
        let id = next.to_string();
        if let Some(kind) = kind(&output("/bin/ps", &["-p", &id, "-o", "comm="]), &output("/bin/ps", &["-p", &id, "-o", "command="])) {
            return Some((kind, found));
        }
        next = found.parent;
    }
    None
}

fn files(folder: &Path, is_wanted: &impl Fn(&str) -> bool, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => files(&entry.path(), is_wanted, found),
            Ok(kind) if kind.is_file() && entry.file_name().to_str().is_some_and(is_wanted) => found.push(entry.path()),
            _ => {}
        }
    }
}

/// The files that changed last.
fn recent(folder: &Path, is_wanted: impl Fn(&str) -> bool) -> Vec<(PathBuf, SystemTime)> {
    let mut found = vec![];
    files(folder, &is_wanted, &mut found);
    let mut dated: Vec<_> = found.into_iter().filter_map(|path| Some((path.metadata().ok()?.modified().ok()?, path))).map(|(time, path)| (path, time)).collect();
    dated.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
    dated.truncate(100);
    dated
}

fn is_rollout(name: &str) -> bool {
    name.starts_with("rollout-") && name.ends_with(".jsonl")
}

/// The end of a file, at most this much, from the start of a line.
fn tail(path: &Path, limit: u64) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(path)?;
        let start = file.metadata()?.len().saturating_sub(limit);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![];
        file.take(limit).read_to_end(&mut bytes)?;
        if start > 0 {
            bytes.drain(..bytes.iter().position(|byte| *byte == b'\n').map_or(bytes.len(), |end| end + 1));
        }
        Ok(bytes)
    };
    String::from_utf8_lossy(&read().unwrap_or_default()).into_owned()
}

/// Whether a line of a transcript is about a canvas of this server.
fn mentions(kind: Kind, line: &str, sessions: &[String]) -> bool {
    if !sessions.iter().any(|session| line.contains(session)) {
        return false;
    }
    let Ok(record) = serde_json::from_str::<Value>(line) else { return false };
    let is_tool = |name: &str| matches!(name, "open_rabbithole" | "answer_branch");
    match kind {
        Kind::Claude => record["message"]["content"].as_array().into_iter().flatten().any(|block| {
            let name = block["name"].as_str().unwrap_or_default().to_lowercase();
            // The server may have another name in the settings of the agent, but not a very different one.
            let tool = name.strip_prefix("mcp__").and_then(|name| name.split_once("__"));
            block["type"] == "tool_result" || block["type"] == "tool_use" && tool.is_some_and(|(server, tool)| server.starts_with("rab") && server.ends_with("hole") && is_tool(tool))
        }),
        Kind::Codex => {
            let payload = &record["payload"];
            payload["type"] == "function_call_output" || payload["type"] == "function_call" && payload["namespace"] == "mcp__rabbithole" && payload["name"].as_str().is_some_and(is_tool)
        }
    }
}

fn mentions_in(kind: Kind, path: &Path, sessions: &[String]) -> bool {
    tail(path, MENTION).lines().any(|line| mentions(kind, line, sessions))
}

fn only<T>(mut found: Vec<T>) -> Option<T> {
    if found.len() == 1 { found.pop() } else { None }
}

/// The conversation that a running Claude Code says it has.
fn claude_conversation(home: &Path, id: i32) -> Option<String> {
    let text = std::fs::read(home.join(".claude/sessions").join(format!("{id}.json"))).ok()?;
    serde_json::from_slice::<Value>(&text).ok()?["sessionId"].as_str().filter(|id| !id.is_empty()).map(str::to_string)
}

fn claude_transcript(home: &Path, agent: &Process, sessions: &[String]) -> Option<PathBuf> {
    let projects = home.join(".claude/projects");
    if let Some(conversation) = claude_conversation(home, agent.id) {
        let (name, mut found) = (format!("{conversation}.jsonl"), vec![]);
        files(&projects, &|file| file == name, &mut found);
        if let Some(path) = only(found) {
            return Some(path);
        }
    }
    let start = UNIX_EPOCH + Duration::from_secs(agent.start.0) - TOLERANCE;
    let found = recent(&projects, |name| name.ends_with(".jsonl")).into_iter().filter(|(path, time)| *time >= start && mentions_in(Kind::Claude, path, sessions));
    only(found.map(|(path, _)| path).collect())
}

/// The transcripts that a running Codex writes to.
fn open_rollouts(home: &Path, id: i32) -> HashSet<PathBuf> {
    // `lsof` names files without the links on the way to them.
    let Ok(folder) = home.join(".codex/sessions").canonicalize() else { return HashSet::new() };
    let mut is_written = false;
    let mut found = HashSet::new();
    for line in output("/usr/sbin/lsof", &["-a", "-p", &id.to_string(), "-F", "fan"]).lines() {
        match line.split_at_checked(1) {
            Some(("f", _)) => is_written = false,
            // The original looks for this letter in the line before, where macOS never puts it.
            Some(("a", access)) => is_written = matches!(access, "w" | "u"),
            Some(("n", path)) if is_written && Path::new(path).starts_with(&folder) && is_rollout(path.rsplit('/').next().unwrap_or_default()) => drop(found.insert(path.into())),
            _ => {}
        }
    }
    found
}

/// Whether the start of a transcript fits a process: its time, its folder and the kind of program.
fn is_from(path: &Path, agent: &Process, folder: &str) -> bool {
    let mut start = vec![];
    let _ = File::open(path).and_then(|file| file.take(64 * 1024).read_to_end(&mut start));
    let start = String::from_utf8_lossy(&start);
    let Some(meta) = start.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find(|record| record["type"] == "session_meta") else { return false };
    let payload = &meta["payload"];
    let time = payload["timestamp"].as_str().or(meta["timestamp"].as_str()).and_then(|time| time.parse::<jiff::Timestamp>().ok());
    let is_near = time.is_some_and(|time| time.as_second().abs_diff(agent.start.0 as i64) <= TOLERANCE.as_secs());
    let source = format!("{} {}", payload["originator"].as_str().unwrap_or_default(), payload["source"].as_str().unwrap_or_default()).to_lowercase();
    let is_terminal = (source.contains("codex") || source.contains("cli")) && !["desktop", "app-server", "app_server", "app server", "appserver"].iter().any(|word| source.contains(word));
    is_near && is_terminal && !folder.is_empty() && payload["cwd"].as_str().is_some_and(|own| Path::new(own) == Path::new(folder))
}

fn codex_transcript(home: &Path, agent: &Process, sessions: &[String], times: &mut HashMap<PathBuf, SystemTime>) -> Option<PathBuf> {
    if let Some(path) = only(open_rollouts(home, agent.id).into_iter().collect()) {
        return Some(path);
    }
    let folder = output("/usr/sbin/lsof", &["-a", "-p", &agent.id.to_string(), "-d", "cwd", "-Fn"]);
    let folder = folder.lines().find_map(|line| line.strip_prefix('n')).unwrap_or_default().to_string();
    let mut found = vec![];
    for (path, time) in recent(&home.join(".codex/sessions"), is_rollout).into_iter().filter(|(path, _)| is_from(path, agent, &folder)) {
        let is_new = time.elapsed().is_ok_and(|age| age <= Duration::from_secs(10));
        if times.insert(path.clone(), time).is_some_and(|before| time > before) || is_new {
            found.push((mentions_in(Kind::Codex, &path, sessions), path));
        }
    }
    let sure: Vec<PathBuf> = found.iter().filter(|(is_sure, _)| *is_sure).map(|(_, path)| path.clone()).collect();
    only(sure).or_else(|| only(found).map(|(_, path)| path))
}

fn unknown() -> Value {
    json!({ "quality": "unavailable" })
}

fn reported(agent: &str, model: Option<&str>, used: Option<u64>, whole: Option<u64>) -> Value {
    match (used, whole) {
        (Some(used), Some(whole)) if whole > 0 && used <= whole => {
            json!({ "quality": "reported", "agent": agent, "model": model, "used_tokens": used, "window_tokens": whole, "percent": 100. * used as f64 / whole as f64 })
        }
        _ => unknown(),
    }
}

/// Reads the counts from the lines of a transcript.
struct Reader {
    kind: Kind,
    model: Option<String>,
    latest: Value,
}

impl Reader {
    fn line(&mut self, line: &str) {
        let Ok(record) = serde_json::from_str::<Value>(line) else { return };
        match self.kind {
            Kind::Claude => {
                let message = &record["message"];
                if (record["type"] != "assistant" && message["role"] != "assistant") || message.get("usage").is_none() {
                    return;
                }
                let model = message["model"].as_str();
                let whole = CLAUDE_MODELS.iter().find(|(name, _)| Some(*name) == model).map(|(_, whole)| *whole);
                let counts = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens", "output_tokens"].map(|name| message["usage"][name].as_u64());
                let used = counts.into_iter().sum::<Option<u64>>();
                self.latest = reported("claude", model, used, whole);
            }
            Kind::Codex => {
                let payload = &record["payload"];
                if record["type"] == "turn_context" && payload["model"].is_string() {
                    self.model = payload["model"].as_str().map(str::to_string);
                } else if record["type"] == "event_msg" && payload["type"] == "token_count" {
                    let info = &payload["info"];
                    self.latest = reported("codex", self.model.as_deref(), info["last_token_usage"]["total_tokens"].as_u64(), info["model_context_window"].as_u64());
                }
            }
        }
    }
}

/// A transcript that is read as it grows.
struct Transcript {
    path: PathBuf,
    /// Up to where it is read.
    read: u64,
    /// The start of a line that is not complete yet.
    rest: Vec<u8>,
    reader: Reader,
}

impl Transcript {
    fn open(kind: Kind, path: PathBuf) -> Option<Transcript> {
        let read = path.metadata().ok()?.len();
        let mut transcript = Transcript { read, rest: vec![], reader: Reader { kind, model: None, latest: unknown() }, path };
        tail(&transcript.path, TAIL).lines().for_each(|line| transcript.reader.line(line));
        Some(transcript)
    }

    /// Reads what is new. None when this is no longer the same file.
    fn follow(&mut self) -> Option<()> {
        let mut file = File::open(&self.path).ok()?;
        let length = file.metadata().ok().map(|file| file.len()).filter(|length| *length >= self.read)?;
        if length > self.read {
            file.seek(SeekFrom::Start(self.read)).ok()?;
            self.read += file.take((length - self.read).min(TAIL)).read_to_end(&mut self.rest).ok()? as u64;
            let end = self.rest.iter().rposition(|byte| *byte == b'\n').map_or(0, |end| end + 1);
            let lines: Vec<u8> = self.rest.drain(..end).collect();
            String::from_utf8_lossy(&lines).lines().for_each(|line| self.reader.line(line));
        }
        Some(())
    }
}

/// Tells the app how full the memory of the agent is, for as long as the agent has a canvas there.
pub fn watch(app: Arc<App>) {
    std::thread::spawn(move || {
        let Some((kind, agent)) = find_agent() else { return };
        let home = std::env::home_dir().unwrap_or_default();
        let (mut transcript, mut conversation, mut told, mut times): (Option<Transcript>, _, _, _) = (None, None, unknown(), HashMap::new());
        while !app.is_lost() && process(agent.id).as_ref() == Some(&agent) {
            let sessions: Vec<String> = app.sessions().into_iter().map(|(session, _)| session).collect();
            let has_changed = kind == Kind::Claude && conversation != claude_conversation(&home, agent.id);
            if sessions.is_empty() || has_changed || transcript.as_mut().is_some_and(|transcript| transcript.follow().is_none()) {
                transcript = None;
            }
            if transcript.is_none() && !sessions.is_empty() {
                conversation = claude_conversation(&home, agent.id);
                let path = if kind == Kind::Claude { claude_transcript(&home, &agent, &sessions) } else { codex_transcript(&home, &agent, &sessions, &mut times) };
                transcript = path.and_then(|path| Transcript::open(kind, path));
            }
            let latest = transcript.as_ref().map_or_else(unknown, |transcript| transcript.reader.latest.clone());
            if latest != told {
                app.tell_usage(&latest);
                told = latest;
            }
            std::thread::sleep(if transcript.is_none() && !sessions.is_empty() { SEARCH } else { READ });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(kind: Kind, lines: &[Value]) -> Value {
        let mut reader = Reader { kind, model: None, latest: unknown() };
        lines.iter().for_each(|line| reader.line(&line.to_string()));
        reader.latest
    }

    #[test]
    fn the_latest_counts_win_and_unknown_models_say_nothing() {
        let claude = |model: &str, used: u64| {
            json!({ "type": "assistant", "message": { "model": model, "usage": { "input_tokens": used, "cache_read_input_tokens": 1000, "cache_creation_input_tokens": 0, "output_tokens": 0 } } })
        };
        let usage = read(Kind::Claude, &[claude("claude-fable-5", 5), claude("claude-fable-5", 249_000), json!({ "type": "user" })]);
        assert_eq!((&usage["percent"], &usage["used_tokens"]), (&json!(25.), &json!(250_000)));
        assert_eq!(read(Kind::Claude, &[claude("claude-fable-5", 5), claude("another", 5)]), unknown());
        let codex = [
            json!({ "type": "turn_context", "payload": { "model": "gpt" } }),
            json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "last_token_usage": { "total_tokens": 42 }, "model_context_window": 100 } } }),
        ];
        assert_eq!(read(Kind::Codex, &codex), json!({ "quality": "reported", "agent": "codex", "model": "gpt", "used_tokens": 42, "window_tokens": 100, "percent": 42. }));
    }

    #[test]
    fn agents_are_known_by_their_program() {
        assert!(kind("/usr/local/bin/claude", "claude --resume") == Some(Kind::Claude));
        assert!(kind("node", "/opt/homebrew/bin/codex mcp") == Some(Kind::Codex));
        assert!(kind("codex", "codex app-server").is_none() && kind("/bin/zsh", "-zsh").is_none());
    }

    #[test]
    fn a_transcript_must_use_a_canvas_and_not_only_name_it() {
        let sessions = ["ab12cd34".to_string()];
        let line = |block: Value| json!({ "message": { "content": [block] } }).to_string();
        assert!(mentions(Kind::Claude, &line(json!({ "type": "tool_use", "name": "mcp__rabbithole__answer_branch", "input": "ab12cd34" })), &sessions));
        assert!(!mentions(Kind::Claude, &line(json!({ "type": "text", "text": "ab12cd34" })), &sessions));
        assert!(!mentions(Kind::Claude, &line(json!({ "type": "tool_result", "content": "other" })), &sessions));
    }
}
