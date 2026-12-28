//! `ask` from the terminal: prints the answer and adds it to a canvas as a card.

use crate::{
    document::{Document, integer, new_id, write_atomically},
    provider::{self, Cancel, Request},
    settings::{self, Settings},
};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, sync::Arc};

const USAGE: &str = "Usage: mindmap ask FILE.canvas \"Question\" [claude|codex|openrouter]";

pub fn run(arguments: &[String]) -> Result<()> {
    if arguments == ["--help"] {
        println!("{USAGE}");
        return Ok(());
    }
    let (file, question, name) = match arguments {
        [ask, file, question] if ask == "ask" => (file, question, None),
        [ask, file, question, name] if ask == "ask" => (file, question, Some(name.as_str())),
        _ => bail!(USAGE),
    };
    if !file.to_lowercase().ends_with(".canvas") || question.trim().is_empty() {
        bail!(USAGE);
    }
    let settings = Settings::load(&settings::folder());
    let provider = match name {
        None => settings.text("provider"),
        Some("claude") => "Claude Code".into(),
        Some("codex") => "Codex".into(),
        Some("openrouter") => "OpenRouter".into(),
        _ => bail!(USAGE),
    };
    let file = Path::new(file);
    let original = if file.exists() { Some(fs::read(file)?) } else { None };
    let mut document = match &original {
        Some(bytes) => Document::parse(bytes)?,
        None => Document::default(),
    };
    let right = |node: &crate::document::Record| integer(node.get("x"))?.checked_add(integer(node.get("width"))?)?.checked_add(64);
    let mut x = 0;
    for node in &document.nodes {
        x = x.max(right(node).context("Invalid canvas geometry.")?);
    }
    let key = if provider == "OpenRouter" { settings.key() } else { None };
    let request = Request {
        provider,
        model: settings.text("model"),
        key,
        endpoint: provider::endpoint(),
        question: question.clone(),
        source: String::new(),
        selection: String::new(),
    };
    let mut answer = String::new();
    provider::answer(&request, &Cancel::default(), |part| answer.push_str(part))?;
    let node = json!({"id": new_id(), "type": "text", "x": x, "y": 0, "width": 420, "height": 460,
                      "mindMapQuestion": question, "text": format!("# {question}\n\n{answer}")});
    if let Value::Object(node) = node {
        document.nodes.push(Arc::new(node));
    }
    println!("{answer}");
    let bytes = document.to_bytes()?;
    match original {
        Some(original) => {
            if fs::read(file)? != original {
                bail!("The canvas changed. The answer was printed and the file was left alone.");
            }
            write_atomically(file, &bytes)
        }
        // Fails if someone made the file in the meantime.
        None => Ok(fs::File::create_new(file)?.write_all(&bytes)?),
    }
}
