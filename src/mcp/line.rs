//! The tools from a command line: `commonplace tool NAME --canvas CANVAS ARGUMENTS`. It reaches only the canvas that it names, and it follows
//! the same rules as every agent: a change that needs the person waits in the canvas until the app shows it.

use super::{
    socket::{App, Lost},
    stored,
};
use crate::{
    book::tools::{self, Refusal},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    io::{ErrorKind, Read},
    path::Path,
};

const TOOLS: [&str; 5] = ["read", "search", "asset", "change", "compact"];
const USAGE: &str = r#"Usage: commonplace tool NAME --canvas CANVAS [ARGUMENTS]

NAME       read, search, asset, change or compact
CANVAS     the id of a canvas, or the path of a .canvas file
ARGUMENTS  the arguments of the tool as JSON, without canvas. With - they come from the standard input.

Example: commonplace tool read --canvas plan.canvas '{"view": "map"}'"#;
/// Who made a change, for the person.
const NAME: &str = "The command line";

/// The tool, the canvas and the arguments in the words of a command.
fn parse(words: &[String], input: &mut impl Read) -> Result<(String, String, Value)> {
    let (mut canvas, mut rest) = (None, vec![]);
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--canvas" if canvas.is_none() => canvas = Some(words.next().context(USAGE)?.clone()),
            "-" => rest.push(std::io::read_to_string(&mut *input)?),
            word if word.starts_with("--") => bail!(USAGE),
            word => rest.push(word.to_string()),
        }
    }
    let (Some(name), true) = (rest.first().filter(|name| TOOLS.contains(&name.as_str())), rest.len() <= 2) else { bail!(USAGE) };
    let args: Value = rest.get(1).map_or(Ok(json!({})), |text| serde_json::from_str(text)).context("The arguments are not JSON")?;
    ensure!(args.is_object() && args.get("canvas").is_none(), "The arguments must be a JSON object without canvas");
    Ok((name.clone(), canvas.context(USAGE)?, args))
}

/// Runs one tool and returns what it says. With `error` in it, nothing happened.
pub fn run(store: &Store, words: &[String], input: &mut impl Read) -> Result<Value> {
    let (name, canvas, mut args) = parse(words, input)?;
    // Two processes that write one canvas would overwrite each other.
    let Some(turn) = store.turn_soon() else { return Ok(Refusal::new("busy", "Another program writes to the canvases now. Try again in a moment.").write()) };
    let app = match App::connect(store) {
        Ok(app) => Some(app),
        // Nobody listens, so no window has the canvas.
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => None,
        // The app may run and have the canvas open. Writing to the file now could lose a change.
        Err(error) => return Err(error).context("Commonplace could not be reached"),
    };
    let open: Vec<String> = app.as_ref().and_then(|app| app.ask("open_ids", &Value::Null).ok()).and_then(|ids| serde_json::from_value(ids).ok()).unwrap_or_default();
    args["canvas"] = if canvas.to_ascii_lowercase().ends_with(".canvas") {
        let path = Path::new(&canvas);
        ensure!(path.is_file(), "There is no file {canvas}");
        match store.canvas_at(path).filter(|id| open.contains(id)) {
            Some(id) => id.into(),
            None => store.keeping(open).open_file(path)?.id.into(),
        }
    } else {
        canvas.into()
    };
    if let Some(Err(refusal)) = tools::check(&name, &args) {
        return Ok(refusal.write());
    }
    let writes = matches!(name.as_str(), "change" | "compact");
    let (call, args) = if writes { ("change", json!({ "sent": tools::as_change(&name, &args), "by": NAME })) } else { (name.as_str(), args) };
    let answer = app.map(|app| app.ask(call, &args)).filter(|answer| !matches!(answer, Ok(value) if value["is_open"] == false) && !matches!(answer, Err(error) if error.is::<Lost>()));
    let mut result = match answer {
        Some(answer) => answer?,
        None if writes => stored::change(store, &args)?,
        None => stored::look(store, call, &args),
    };
    drop(turn);
    if name == "asset"
        && let (Some(canvas), Some(file)) = (result["canvas"].as_str(), result["name"].as_str())
    {
        result["path"] = store.asset(canvas, file)?.to_string_lossy().into();
        result.as_object_mut().expect("it has a name").shift_remove("draw");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::ids;

    fn words(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn a_command_says_what_it_needs() {
        let parsed = parse(&words(&["read", "--canvas", "a", "-"]), &mut r#"{"view":"map"}"#.as_bytes()).unwrap();
        assert_eq!(parsed, ("read".into(), "a".into(), json!({ "view": "map" })));
        assert_eq!(parse(&words(&["search", "--canvas", "a"]), &mut "".as_bytes()).unwrap().2, json!({}));
        for (wrong, says) in [(vec!["read"], "Usage"), (vec!["open_canvas", "--canvas", "a"], "Usage"), (vec!["read", "--canvas"], "Usage"), (vec!["read", "--all", "--canvas", "a"], "Usage"), (vec!["read", "--canvas", "a", "{}", "{}"], "Usage"),
            (vec!["read", "--canvas", "a", "view"], "not JSON"), (vec!["read", "--canvas", "a", "[]"], "without canvas"), (vec!["read", "--canvas", "a", r#"{"canvas":"b"}"#], "without canvas")] {
            assert!(parse(&words(&wrong), &mut "".as_bytes()).unwrap_err().to_string().contains(says), "{wrong:?}");
        }
    }

    #[test]
    fn a_command_waits_a_moment_for_another_writer() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let turn = store.wait_for_turn().unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(200));
            drop(turn);
        });
        let result = run(&store, &words(&["read", "--canvas", "a"]), &mut "".as_bytes()).unwrap();
        assert_eq!(result["error"], "missing_source", "it had its turn: {result}");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_command_writes_nothing_when_it_cannot_tell_whether_the_app_runs() {
        // The address of a socket has a limit, and this folder is longer.
        let store = Store::at(std::env::temp_dir().join(ids::uuid()).join("x".repeat(120)));
        let error = run(&store, &words(&["read", "--canvas", "a"]), &mut "".as_bytes()).unwrap_err();
        assert!(error.to_string().contains("could not be reached"));
        std::fs::remove_dir_all(store.folder().parent().unwrap()).unwrap();
    }

    #[test]
    fn a_command_reads_and_changes_a_file_and_cannot_approve() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let path = store.folder().join("plan.canvas");
        crate::store::write(&path, include_bytes!("../../tests/fixtures/corpus/04-assets-png-svg.canvas")).unwrap();
        let file = path.to_string_lossy().into_owned();
        let tool = |name: &str, args: Value| run(&store, &words(&[name, "--canvas", &file, &args.to_string()]), &mut "".as_bytes()).unwrap();
        let map = tool("read", json!({}));
        let root = map["rows"][0][0].clone();
        let add = tool("change", json!({ "revision": map["revision"], "operation_id": "o1", "actions": [{ "op": "add", "text": "From a script" }] }));
        assert_eq!(add["status"], "saved", "{add}");
        assert!(std::fs::read_to_string(&path).unwrap().contains("From a script"));
        let remove = tool("change", json!({ "revision": add["revision"], "operation_id": "o2", "actions": [{ "op": "edit", "id": root, "text": "x" }] }));
        assert_eq!(remove["status"], "needs_confirmation", "{remove}");
        assert!(!std::fs::read_to_string(&path).unwrap().contains("o2"));
        assert_eq!(store.open_file(&path).unwrap().proposals().len(), 1);
        assert_eq!(tool("read", json!({ "view": "all" }))["error"], "invalid_action");
        let name = tool("read", json!({ "ids": [root] }))["rows"][0]["files"][0].clone();
        assert!(Path::new(tool("asset", json!({ "id": root, "name": name }))["path"].as_str().unwrap()).is_file());
        let _turn = store.wait_for_turn().unwrap();
        assert_eq!(tool("read", json!({}))["error"], "busy");
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
