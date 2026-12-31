//! Opens files, web pages and questions. Only a `.canvas` file is changed in its place. Everything else becomes a new canvas.
pub mod link;
use crate::{
    ai::title::first_heading,
    book::{Canvas, portable, shorten},
    store::Store,
};
use anyhow::{Context, Result, bail, ensure};
use std::{fs, path::Path};

const TEXT: u64 = 16 * 1024 * 1024;
const WHOLE: u64 = 160 * 1024 * 1024;

/// `say` hears what the app does while it takes long.
pub fn open(store: &Store, path: &Path, say: &dyn Fn(String)) -> Result<Canvas> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let title = path.file_stem().unwrap_or_default().to_string_lossy();
    let file = path.metadata().with_context(|| format!("{} cannot be read.", path.display()))?;
    let check = |limit: u64| {
        ensure!(file.len() <= limit, "The file is larger than {} MB.", limit / 1024 / 1024);
        Ok(())
    };
    let read = |limit: u64| check(limit).and_then(|()| Ok(fs::read(path)?));
    match extension.as_str() {
        _ if !file.is_file() => bail!("Choose a file, not a folder."),
        "pdf" => {
            let label = path.file_name().unwrap_or_default().to_string_lossy();
            let words = title.replace(['-', '_'], " ").split_whitespace().collect::<Vec<_>>().join(" ");
            let name = crate::pdf::Name { title: "", fallback: &words, label: &label, id: None };
            crate::pdf::import_pdf(store, read(crate::pdf::MAX_BYTES as u64)?, name, None, |page, pages| say(format!("Preparing page {page} of {pages}…"))).map_err(|error| anyhow::anyhow!("PDF import failed. {error} Try a different PDF."))
                .and_then(|canvas| by_person(store, canvas))
        }
        "md" | "markdown" | "txt" | "json" => {
            let text = String::from_utf8_lossy(&read(TEXT)?).trim_start_matches('\u{feff}').to_string();
            by_person(store, save(store, Canvas::new(&title, &text, None))?)
        }
        "canvas" => {
            check(WHOLE)?;
            let _turn = store.turn_soon();
            let mut canvas = store.open_file(path)?;
            // The app may have ended in the middle of an answer.
            canvas.give_up_unfinished();
            Ok(canvas)
        }
        "html" | "htm" => store.import(&String::from_utf8_lossy(&read(WHOLE)?)),
        _ => bail!("Choose a Markdown, PDF, .canvas, or snapshot HTML file."),
    }
}

/// A first document that waits for the answer to a question.
pub fn ask(question: &str) -> Result<Canvas> {
    let question = question.trim();
    ensure!(!question.is_empty(), "Ask a question first.");
    let mut canvas = Canvas::new(&shorten(question, 80), "", None);
    let document = std::sync::Arc::make_mut(&mut canvas.documents[&canvas.root_id]);
    document.is_pending = true;
    document.origin = serde_json::json!({ "web_root_question": question });
    Ok(canvas)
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

pub fn save(store: &Store, mut canvas: Canvas) -> Result<Canvas> {
    portable::avoid_id(&mut canvas, |id| store.exists(id));
    store.save_new(&mut canvas)?;
    Ok(canvas)
}

/// Remembers that the person opened or pasted this text, so that its pictures load by themselves.
pub fn by_person(store: &Store, mut canvas: Canvas) -> Result<Canvas> {
    canvas.opened_by_person();
    store.save_loads(&canvas)?;
    Ok(canvas)
}

pub fn paste(markdown: &str) -> Result<Canvas> {
    ensure!(!markdown.trim().is_empty(), "Paste a document first.");
    let title = first_heading(markdown).unwrap_or_else(|| "Untitled".into());
    Ok(Canvas::new(&title, markdown, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::ids;

    #[test]
    fn a_first_question_waits_for_its_answer() {
        let canvas = ask("  How does this work?\n").unwrap();
        let document = canvas.document(&canvas.root_id).unwrap();
        assert!(document.is_pending);
        assert_eq!((document.origin["web_root_question"].as_str(), canvas.title.as_str()), (Some("How does this work?"), "How does this work?"));
        assert!(ask("  ").is_err());
    }

    #[test]
    fn only_texts_that_the_person_opened_load_pictures_by_themselves() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir(store.folder()).unwrap();
        let waits = |canvas: &Canvas| {
            let saved = store.load(&canvas.id).unwrap().unwrap();
            crate::book::loads::waits_for_click(saved.document(&saved.root_id).unwrap())
        };
        let write = |name: &str, text: &str| {
            let file = store.folder().join(name);
            std::fs::write(&file, text).unwrap();
            open(&store, &file, &|_| {}).unwrap()
        };
        let page = write("page.md", "![x](https://e.org/a.png)");
        assert!(!waits(&page));
        assert!(!waits(&by_person(&store, save(&store, paste("text").unwrap()).unwrap()).unwrap()));
        // A file may hold what an AI wrote, whoever sent it.
        assert!(waits(&write("copy.canvas", &store.export(&page.id).unwrap())));
        assert!(waits(&write("copy.html", &portable::snapshot(&page, &Default::default()))));
        // The answer to a first question is an answer.
        let mut asked = save(&store, ask("Why?").unwrap()).unwrap();
        let root = asked.root_id.clone();
        asked.answer(&root, None, Some("![x](https://e.org/a.png)"), None);
        store.save(&asked, &asked.updated_at).unwrap();
        assert!(waits(&asked));
        std::fs::remove_dir_all(store.folder()).unwrap();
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
        assert_eq!(store.load(&article.id).unwrap().unwrap().document(&article.root_id).unwrap().markdown, text);
        assert!(paste(" \n ").is_err());
        let file = std::fs::File::create(&file).unwrap();
        file.set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(open(&store, &store.folder().join("My article.MD"), &|_| {}).is_err());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
