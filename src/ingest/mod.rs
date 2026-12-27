//! Imports always become private copies in the library.
pub mod link;
use crate::{
    ai::{self, Failure, Part, Provider, prompts, title::first_heading},
    hole::{Hole, portable, shorten},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use std::{fs, path::Path, sync::mpsc};

const TEXT: u64 = 16 * 1024 * 1024;
const WHOLE: u64 = 160 * 1024 * 1024;

/// `say` hears what the app does while it takes long.
pub fn open(store: &Store, path: &Path, say: &dyn Fn(String)) -> Result<Hole> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let file = path.metadata().with_context(|| format!("{} cannot be read.", path.display()))?;
    let read = |limit: u64| {
        ensure!(file.len() <= limit, "Import failed: file exceeds {} MB.", limit / 1024 / 1024);
        Ok(fs::read(path)?)
    };
    match extension.as_str() {
        _ if !file.is_file() => bail!("Choose a file, not a folder."),
        "pdf" => {
            let label = path.file_name().unwrap_or_default().to_string_lossy();
            let words = title.replace(['-', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
            let name = crate::pdf::Name { title: "", fallback: &words, label: &label, id: None };
            crate::pdf::import_pdf(store, read(crate::pdf::MAX_BYTES as u64)?, name, None, |page, pages| say(format!("Preparing page {page} of {pages}…"))).map_err(|error| anyhow::anyhow!("PDF import failed. {error} Try a different PDF."))
        }
        "md" | "markdown" | "txt" | "json" => {
            let text = String::from_utf8_lossy(&read(TEXT)?).trim_start_matches('\u{feff}').to_string();
            save(store, Hole::new(&title, &text, None))
        }
        "rabbithole" | "html" | "htm" => store.import(&String::from_utf8_lossy(&read(WHOLE)?)),
        _ => bail!("Choose a Markdown, PDF, .rabbithole, or snapshot HTML file."),
    }
}

/// A first document that waits for the answer to a question.
pub fn ask(question: &str) -> Result<Hole> {
    let question = question.trim();
    ensure!(!question.is_empty(), "Ask a question first.");
    let mut hole = Hole::new(&shorten(question, 80), "", None);
    let node = std::sync::Arc::make_mut(&mut hole.nodes[&hole.root_id]);
    node.is_pending = true;
    node.origin = serde_json::json!({ "web_root_question": question });
    Ok(hole)
}

/// Lets a model write pasted text as a well-formed document. Nothing is kept when it fails.
pub fn improve(provider: impl FnOnce() -> Result<Provider, Failure> + Send + 'static, text: &str, say: &dyn Fn(String)) -> Result<Hole> {
    let mut hole = paste(text)?;
    say("Improving structure with the model…".into());
    let (sender, parts) = mpsc::channel();
    let messages = prompts::author("paste", "", None, text);
    ai::ask(provider, move || messages, 0.2, None, move |part| drop(sender.send(part)));
    let mut written = String::new();
    for part in parts {
        match part {
            Part::Text(text) => {
                written += &text;
                say(format!("Improving structure… {} characters", written.chars().count()));
            }
            Part::End(Err(failure)) => bail!("{}", failure.message),
            Part::End(Ok(())) => break,
            Part::Title(_) => {}
        }
    }
    if !written.trim().is_empty() {
        hole = paste(&written)?;
    }
    Ok(hole)
}

/// Text in a file:// address, in which `%20` stands for a space.
pub fn decode(text: &str) -> Option<String> {
    let mut decoded = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        decoded.push(match byte {
            b'%' => u8::from_str_radix(std::str::from_utf8(&[bytes.next()?, bytes.next()?]).ok()?, 16).ok()?,
            _ => byte,
        });
    }
    String::from_utf8(decoded).ok()
}

pub fn save(store: &Store, mut hole: Hole) -> Result<Hole> {
    portable::avoid_id(&mut hole, |id| store.exists(id));
    store.save(&hole, &hole.updated_at)?;
    Ok(hole)
}

pub fn paste(markdown: &str) -> Result<Hole> {
    ensure!(!markdown.trim().is_empty(), "Paste a document first.");
    let title = first_heading(markdown).unwrap_or_else(|| "Untitled".into());
    Ok(Hole::new(&title, markdown, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hole::ids;

    #[test]
    fn a_first_question_waits_for_its_answer() {
        let hole = ask("  How does this work?\n").unwrap();
        let node = hole.node(&hole.root_id).unwrap();
        assert!(node.is_pending);
        assert_eq!((node.origin["web_root_question"].as_str(), hole.title.as_str()), (Some("How does this work?"), "How does this work?"));
        assert!(ask("  ").is_err());
    }

    #[test]
    fn a_model_writes_pasted_text_again_or_nothing_is_kept() {
        use crate::ai::openai::Server;
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/v1", listener.local_addr().unwrap());
        let serving = std::thread::spawn(move || {
            for answer in ["200 OK\r\n\r\ndata: {\"choices\":[{\"delta\":{\"content\":\"# Mills\\n\\nWater\"}}]}\n\ndata: [DONE]\n\n", "500 Oops\r\n\r\nout of order"] {
                let (mut client, _) = listener.accept().unwrap();
                let _ = client.read(&mut [0; 65536]);
                let _ = client.write_all(format!("HTTP/1.1 {}", answer.replacen("\r\n", "\r\nConnection: close\r\n", 1)).as_bytes());
            }
        });
        let provider = |address: &str| {
            let server = Server { address: address.into(), key: None, model: "m".into(), reasoning: String::new() };
            move || Ok(Provider::Server(server))
        };
        let said = std::cell::RefCell::new(vec![]);
        let hole = improve(provider(&address), "mills water", &|words| said.borrow_mut().push(words)).unwrap();
        assert_eq!((hole.title.as_str(), hole.node(&hole.root_id).unwrap().markdown.as_str()), ("Mills", "# Mills\n\nWater"));
        assert_eq!(said.borrow().last().map(String::as_str), Some("Improving structure… 14 characters"));
        assert!(improve(provider(&address), "mills water", &|_| {}).unwrap_err().to_string().contains("HTTP 500"));
        serving.join().unwrap();
    }

    #[test]
    fn addresses_of_files_have_other_letters_in_them() {
        assert_eq!(decode("/a%20b/%C3%A9.md").as_deref(), Some("/a b/é.md"));
        assert_eq!(decode("%zz"), None);
    }

    #[test]
    fn file_and_paste_have_different_titles_but_the_same_markdown() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir(store.folder()).unwrap();
        let file = store.folder().join("My article.MD");
        let text = "# Title\n\nBody   \n";
        std::fs::write(&file, text).unwrap();
        let article = open(&store, &file, &|_| {}).unwrap();
        let pasted = paste(text).unwrap();
        assert_eq!(article.title, "My article");
        assert_eq!(pasted.title, "Title");
        assert_eq!(store.load(&article.id).unwrap().unwrap().node(&article.root_id).unwrap().markdown, text);
        assert!(paste(" \n ").is_err());
        let file = std::fs::File::create(&file).unwrap();
        file.set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(open(&store, &store.folder().join("My article.MD"), &|_| {}).is_err());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
