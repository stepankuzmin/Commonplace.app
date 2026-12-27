//! Imports always become private copies in the library.
pub mod link;
use crate::{ai::title::first_heading, hole::{Hole, portable}, store::Store};
use anyhow::{Result, ensure};
use std::{fs, path::Path};

pub fn open(store: &Store, path: &Path) -> Result<Hole> {
    let extension = path.extension().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    let metadata = path.metadata()?;
    ensure!(metadata.is_file(), "Choose a file.");
    match extension.as_str() {
        "pdf" => {
            ensure!(metadata.len() <= crate::pdf::MAX_BYTES as u64, "PDF file exceeds the 100 MB limit.");
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            crate::pdf::import_pdf(store, fs::read(path)?, &title, None)
        }
        "md" | "markdown" | "txt" => {
            ensure!(metadata.len() <= 16 * 1024 * 1024, "Import failed: file exceeds 16 MB.");
            let text = fs::read_to_string(path)?;
            let title = path.file_stem().unwrap_or_default().to_string_lossy();
            save(store, Hole::new(&title, &text, None))
        }
        _ => {
            ensure!(metadata.len() <= 160 * 1024 * 1024, "Import failed: file exceeds 160 MB.");
            store.import(&fs::read_to_string(path)?)
        }
    }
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
    fn file_and_paste_have_different_titles_but_the_same_markdown() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir(store.folder()).unwrap();
        let file = store.folder().join("My article.MD");
        let text = "# Title\n\nBody   \n";
        std::fs::write(&file, text).unwrap();
        let article = open(&store, &file).unwrap();
        let pasted = paste(text).unwrap();
        assert_eq!(article.title, "My article");
        assert_eq!(pasted.title, "Title");
        assert_eq!(store.load(&article.id).unwrap().unwrap().node(&article.root_id).unwrap().markdown, text);
        assert!(paste(" \n ").is_err());
        let file = std::fs::File::create(&file).unwrap();
        file.set_len(16 * 1024 * 1024 + 1).unwrap();
        assert!(open(&store, &store.folder().join("My article.MD")).is_err());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
