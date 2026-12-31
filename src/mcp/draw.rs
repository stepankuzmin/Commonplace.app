//! Pictures that Codex draws for an agent's answer, when the person has turned AI images on in the settings.

use super::{
    Call, failed,
    session::problem,
    socket::{App, Lost},
    stored::id,
    text,
};
use crate::{
    ai::agents::{self, Agent},
    book::ids,
    store::Store,
};
use anyhow::Result;
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime},
};

const LOGIN: Duration = Duration::from_secs(5);
const DEADLINE: Duration = Duration::from_secs(180);
/// How much of what Codex prints is read.
const OUTPUT: u64 = 1024 * 1024;
const MISSING: &str = "Codex is not installed.";
const SIGNED_OUT: &str = "Codex is signed out. Run `codex login` and try again.";

/// A code and a message for the agent, and when to try again.
struct Failure(&'static str, String, Option<String>);

impl Failure {
    fn new(code: &'static str, message: impl ToString) -> Failure {
        Failure(code, message.to_string(), None)
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Failure {
        Failure::new("generation_failed", error)
    }
}

fn codex() -> Option<PathBuf> {
    let is_command = |path: &PathBuf| path.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
    match std::env::var_os("COMMONPLACE_CODEX_BIN") {
        Some(path) => Some(PathBuf::from(path)).filter(is_command),
        None => agents::find(Agent::Codex).ok(),
    }
}

/// Finds Codex and its folder, if it is installed and signed in.
fn ready(store: &Store) -> Result<(PathBuf, PathBuf), Failure> {
    let codex = codex().ok_or_else(|| Failure::new("codex_missing", MISSING))?;
    let home = store.folder().join("codex-image-home");
    let signed_out = || Failure::new("codex_signed_out", SIGNED_OUT);
    agents::prepare_home(&home).map_err(|_| signed_out())?;
    let mut command = Command::new(&codex);
    command.args(["login", "status"]).env("CODEX_HOME", &home).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    agents::forget_keys(&mut command);
    let mut child = command.spawn().map_err(|_| signed_out())?;
    let status = wait(&mut child, LOGIN, || None).map_err(|_| signed_out())?;
    if status.success() { Ok((codex, home)) } else { Err(signed_out()) }
}

/// Whether a picture can be drawn now.
pub fn is_ready(store: &Store) -> bool {
    match ready(store) {
        Ok(_) => true,
        Err(Failure(_, message, _)) => {
            eprintln!("[commonplace] AI images are on but unavailable: {message}");
            false
        }
    }
}

/// Waits for a program, and ends it when it takes too long or `stopped` has a reason.
fn wait(child: &mut Child, limit: Duration, stopped: impl Fn() -> Option<Failure>) -> Result<ExitStatus, Failure> {
    let start = Instant::now();
    let failure = loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if let Some(failure) = stopped() {
            break failure;
        }
        if start.elapsed() > limit {
            break Failure::new("timeout", "Image generation timed out.");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // SAFETY: The program has not been waited for, so its number cannot belong to another one.
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let asked = Instant::now();
    while matches!(child.try_wait(), Ok(None)) {
        if asked.elapsed() > Duration::from_secs(1) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(failure)
}

fn request(args: &Value, is_edit: bool) -> String {
    let shape = match args["aspect"].as_str() {
        Some("landscape") => "Make it a landscape (wide) image. ",
        Some("square") => "Make it a square image. ",
        Some("portrait") => "Make it a portrait (tall) image. ",
        _ => "",
    };
    let prompt = args["prompt"].as_str().unwrap_or_default();
    let prompt = if prompt.is_empty() { String::new() } else { format!("{prompt} ") };
    let start = if is_edit { "Start from the attached image, because the file that you saved before is gone. " } else { "" };
    format!("Use your built-in image generation tool to generate exactly one image. {start}{prompt}{shape}Do not run shell commands or copy files. When the image exists, reply with the single word DONE.")
}

/// The files of a conversation, with their size and time.
fn files(folder: &Path) -> HashMap<PathBuf, (u64, SystemTime)> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    files.filter_map(|path| path.metadata().ok().filter(|file| file.is_file()).and_then(|file| Some((path, (file.len(), file.modified().ok()?))))).collect()
}

/// The files that Codex saved in one run, from the oldest to the newest. They go away with this value, because the canvas has its own copy
/// of a finished picture. The conversation stays, so that an edit can go on with it.
struct Made {
    folder: PathBuf,
    files: Vec<PathBuf>,
}

impl Drop for Made {
    fn drop(&mut self) {
        self.files.iter().for_each(|file| drop(std::fs::remove_file(file)));
        // It stays while something else is in it.
        let _ = std::fs::remove_dir(&self.folder);
    }
}

/// When Codex can draw again, from words such as "resets at 5 pm".
fn reset_time(event: &Value, message: &str) -> Option<String> {
    let direct = [&event["resets_at"], &event["resetsAt"], &event["error"]["resets_at"], &event["error"]["resetsAt"]].into_iter().find(|value| !value.is_null());
    if let Some(direct) = direct {
        return Some(direct.as_str().map_or(direct.to_string(), str::to_string));
    }
    let lower = message.to_ascii_lowercase();
    let (start, word) = ["reset", "try again after"].into_iter().filter_map(|word| Some((lower.find(word)? + word.len(), word))).min()?;
    let mut rest = &message[start..];
    if word == "reset" {
        rest = rest.strip_prefix(['s', 'S']).unwrap_or(rest);
        let at = rest.trim_start_matches([' ', '_']);
        rest = at.strip_prefix("at").or_else(|| at.strip_prefix("AT")).filter(|_| at.len() < rest.len()).unwrap_or(rest);
    }
    let time = rest.trim_start_matches([':', ' ', '\t']);
    let end = time.find(['.', ';', '\n']).unwrap_or(time.len());
    Some(time[..end].trim().to_string()).filter(|text| time.len() < rest.len() && !text.is_empty())
}

/// Why Codex could not draw, from one of its own events. What the model writes says nothing about that.
fn failure_in(event: &Value) -> Option<Failure> {
    if event["type"] != "turn.failed" && event["type"] != "error" {
        return None;
    }
    let messages: Vec<&str> = [&event["message"], &event["error"]["message"], &event["error"]].into_iter().filter_map(Value::as_str).collect();
    let message = if messages.is_empty() { "Codex image generation failed".to_string() } else { messages.join(" ") };
    let lower = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["usage limit", "rate limit", "quota"]) {
        let again = reset_time(event, &message);
        return Some(Failure("image_quota", message, again));
    }
    let has_401 = lower.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').any(|word| word == "401");
    (has_401 || has(&["login", "sign in", "signed out", "unauthorized", "unauthorised"])).then(|| Failure::new("codex_signed_out", SIGNED_OUT))
}

struct Picture {
    path: PathBuf,
    _made: Made,
    thread: Option<String>,
    revised: Option<String>,
    time: Duration,
}

fn read_all(input: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let (mut input, mut bytes) = (input, vec![]);
        let _ = input.by_ref().take(OUTPUT).read_to_end(&mut bytes);
        // Codex must be able to print the rest.
        let _ = std::io::copy(&mut input, &mut std::io::sink());
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Sends each line that a program prints, also before it has ended.
fn read_lines(input: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, lines) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = input;
        let mut known = BufReader::new(input.by_ref().take(OUTPUT)).split(b'\n').map_while(Result::ok);
        let _ = known.try_for_each(|line| sender.send(String::from_utf8_lossy(&line).into_owned()));
        // Codex must be able to print the rest.
        let _ = std::io::copy(&mut input, &mut std::io::sink());
    });
    lines
}

/// Lets Codex draw one picture. `thread` continues the conversation of an earlier picture.
fn run(codex: &Path, home: &Path, args: &Value, thread: Option<&str>, reference: Option<&str>, stopped: impl Fn() -> Option<Failure>) -> Result<Picture, Failure> {
    let folder = |thread: &str| home.join("generated_images").join(thread);
    let before = thread.map(|thread| files(&folder(thread))).unwrap_or_default();
    let scratch = home.join(format!("image-run-{}", ids::short()));
    std::fs::create_dir(&scratch)?;
    let mut command = Command::new(codex);
    command.arg("exec");
    if let Some(thread) = thread {
        command.args(["resume", thread]);
    }
    command.args(["--skip-git-repo-check", "--json", "-c", "mcp_servers={}"]);
    if thread.is_none() {
        command.arg("-C").arg(&scratch);
    }
    if let Some(reference) = reference {
        command.args(["-i", reference]);
    }
    command.arg("-").current_dir(&scratch).env("CODEX_HOME", home).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    agents::forget_keys(&mut command);
    let start = Instant::now();
    let limit = std::env::var("COMMONPLACE_IMAGE_DEADLINE_MS").ok().and_then(|text| text.parse().ok()).filter(|time| *time > 0).map_or(DEADLINE, Duration::from_millis);
    let drawing = || -> Result<Picture, Failure> {
        let mut child = command.spawn().map_err(|_| Failure::new("codex_missing", MISSING))?;
        let _ = child.stdin.take().expect("the input is piped").write_all(request(args, thread.is_some() && reference.is_some()).as_bytes());
        let (output, errors) = (read_lines(child.stdout.take().expect("the output is piped")), read_all(child.stderr.take().expect("the errors are piped")));
        let status = wait(&mut child, limit, stopped);
        // After a stop, something that Codex started may keep the output open.
        let lines: Vec<String> = if status.is_ok() { output.iter().collect() } else { output.try_iter().collect() };
        let events: Vec<Value> = lines.iter().filter_map(|line| serde_json::from_str(line).ok()).collect();
        let started = events.iter().rev().find(|event| event["type"] == "thread.started").and_then(|event| event["thread_id"].as_str());
        let thread = started.or(thread).map(str::to_string);
        // The id of a conversation becomes part of a path.
        let safe = thread.as_deref().filter(|thread| !thread.is_empty() && thread.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
        let made = safe.map(|thread| {
            let mut new: Vec<_> = files(&folder(thread)).into_iter().filter(|(path, state)| before.get(path) != Some(state)).collect();
            new.sort_by_key(|(_, (_, time))| *time);
            Made { folder: folder(thread), files: new.into_iter().map(|(path, _)| path).collect() }
        });
        let status = status?;
        let errors = errors.join().unwrap_or_default();
        let (mut last, mut revised) = (None, None);
        for event in &events {
            if let Some(failure) = failure_in(event) {
                return Err(failure);
            }
            if event["type"] == "item.completed" && event["item"]["type"] == "agent_message"
                && let Some(text) = event["item"]["text"].as_str()
            {
                last = Some(text.to_string());
                if !text.trim().is_empty() && !text.trim().eq_ignore_ascii_case("done") {
                    revised = last.clone();
                }
            }
        }
        let is_png = |path: &&PathBuf| path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("png"));
        let Some((path, made)) = made.and_then(|made| Some((made.files.iter().rfind(is_png)?.clone(), made))) else {
            let errors = errors.trim();
            let detail = last.filter(|text| !text.is_empty()).or((!errors.is_empty()).then(|| errors.to_string()));
            let detail = detail.unwrap_or_else(|| format!("Codex exited with status {}", status.code().map_or("unknown".to_string(), |code| code.to_string())));
            return Err(Failure::new("generation_failed", format!("Codex did not produce an image: {detail}")));
        };
        Ok(Picture { path, _made: made, thread, revised, time: start.elapsed() })
    };
    let result = drawing();
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

/// The width and height in the first bytes of a PNG.
fn size(bytes: &[u8]) -> Result<(u32, u32), Failure> {
    let number = |at: usize| bytes.get(at..at + 4).map(|part| u32::from_be_bytes(part.try_into().expect("it has four bytes")));
    let is_png = bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.get(12..16) == Some(b"IHDR");
    number(16).zip(number(20)).filter(|_| is_png).ok_or_else(|| Failure::new("generation_failed", "Codex produced an invalid PNG."))
}

/// The first sentence of the prompt.
fn default_caption(prompt: &str) -> String {
    let prompt = prompt.trim();
    let ends = |(at, mark): &(usize, char)| matches!(mark, '.' | '!' | '?') && prompt[at + 1..].chars().next().is_none_or(char::is_whitespace);
    let end = prompt.char_indices().find(ends).map_or(prompt.len(), |(at, _)| at + 1);
    String::from_utf16_lossy(&prompt[..end].encode_utf16().take(140).collect::<Vec<_>>())
}

/// Draws a picture for a question that waits for its answer.
pub fn draw(call: Call, args: Value) {
    if args.get("edit_of").is_some() && args.get("reference").is_some() {
        return call.end(Ok(problem("invalid_action", "Give either edit_of or reference.")));
    }
    std::thread::spawn(move || {
        let canvas = id(&args, "canvas").unwrap_or_default();
        let Some(app) = call.server.app() else { return call.end(Ok(problem("session_closed", "You did not open this canvas, or somebody closed it."))) };
        // A canvas gets one picture after the other.
        let turn = call.server.drawing.lock().unwrap().entry(canvas.clone()).or_default().clone();
        let _turn = turn.lock();
        match plan_and_draw(&call, &app, &canvas, &args) {
            Ok(result) => call.send(result),
            Err(error) => call.end(Err(error)),
        }
    });
}

fn ask(app: &App, name: &str, args: &Value) -> Result<Value> {
    match app.ask(name, args) {
        Err(error) if error.is::<Lost>() => Ok(problem("session_closed", "The agent session closed during image generation.")),
        result => result,
    }
}

fn plan_and_draw(call: &Call, app: &Arc<App>, canvas: &str, args: &Value) -> Result<Value> {
    // A part of a page is a file of this process, which the app does not know.
    let page = args["reference"].as_str().and_then(|path| call.server.pictures.find(path));
    let mut asked = args.clone();
    if page.is_some() {
        asked["reference"] = Value::Null;
    }
    let mut plan = ask(app, "draw", &asked)?;
    if let Some(page) = page {
        plan["reference"] = page.to_string_lossy().into();
    }
    if plan["error"].is_string() {
        return Ok(failed(plan.to_string()));
    }
    let is_open = || app.sessions().iter().any(|(_, open)| open == canvas);
    let stopped = || (call.stop.is_stopped() || !is_open()).then(|| Failure::new("session_closed", "The agent session closed during image generation."));
    let store = &call.server.store;
    let mut end = json!({ "canvas": args["canvas"], "request": args["request"] });
    let result = (|| {
        // Codex may have been removed or signed out since the tool was offered.
        let (codex, home) = ready(store)?;
        let picture = run(&codex, &home, args, plan["thread_id"].as_str(), plan["reference"].as_str(), stopped)?;
        let bytes = std::fs::read(&picture.path)?;
        let size = size(&bytes)?;
        if let Some(failure) = stopped() {
            return Err(failure);
        }
        let name = format!("gen-{}.png", ids::letters(8));
        store.put_asset(canvas, &name, &bytes).map_err(|error| Failure::new("generation_failed", error))?;
        Ok((name, bytes, size, picture))
    })();
    let (name, bytes, (width, height), picture) = match result {
        Ok(result) => result,
        Err(Failure(code, message, again)) => {
            ask(app, "drawn", &end)?;
            let mut problem = problem(code, &message);
            if let Some(again) = again {
                problem["resets_at"] = again.into();
            }
            return Ok(failed(problem.to_string()));
        }
    };
    let prompt = args["prompt"].as_str().unwrap_or_default();
    let now = ids::now();
    end["asset"] = name.clone().into();
    end["record"] = json!({ "thread_id": picture.thread, "prompt": prompt, "revised_prompt": picture.revised, "aspect": args["aspect"], "edit_of": args["edit_of"], "created_at": now });
    let kept = ask(app, "drawn", &end)?;
    if kept["error"].is_string() {
        store.delete_asset(canvas, &name)?;
        return Ok(failed(kept.to_string()));
    }
    let caption = args["caption"].as_str().map_or_else(|| default_caption(prompt), str::to_string);
    let mut result = text(
        json!({
            "status": "ok",
            "asset": name,
            "markdown": format!("![{caption}](asset:{name})"),
            "revised_prompt": picture.revised,
            "width": width,
            "height": height,
            "elapsed_ms": picture.time.as_millis() as u64,
        })
        .to_string(),
    );
    result["content"].as_array_mut().expect("it is a list").push(json!({ "type": "image", "data": BASE64_STANDARD.encode(&bytes), "mimeType": "image/png" }));
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_to_try_again_is_read_from_the_message() {
        let time = |message: &str| reset_time(&Value::Null, message);
        assert_eq!(time("Usage limit. Resets at 5 pm. Bye").as_deref(), Some("5 pm"));
        assert_eq!(time("Try again after: tomorrow; ok").as_deref(), Some("tomorrow"));
        assert_eq!((time("usage limit reached"), time("reset")), (None, None));
        assert_eq!(reset_time(&json!({ "error": { "resets_at": 5 } }), "").as_deref(), Some("5"));
    }

    #[test]
    fn the_first_sentence_is_the_caption() {
        assert_eq!(default_caption(" A cat v1.2 sits. On a mat."), "A cat v1.2 sits.");
        assert_eq!(default_caption("No end").len(), 6);
    }
}
