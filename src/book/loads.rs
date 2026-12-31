//! Which pictures from the web the documents may show. A manipulated text could send parts of a conversation to a stranger in the
//! address of a picture, so each one waits until the person loads it, whoever wrote the text. What the person allows ends when the
//! app quits, and is saved nowhere.

use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, sync::Arc};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loads {
    /// Whether every picture may load, also those of texts that come later.
    has_all: bool,
    /// The pictures that the person has loaded: the address of an image, or the digest of a block.
    pictures: Arc<BTreeSet<String>>,
}

pub fn digest(text: &str) -> String {
    Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Loads {
    pub fn allows(&self, picture: &str) -> bool {
        self.has_all || self.pictures.contains(picture)
    }

    pub fn has_all(&self) -> bool {
        self.has_all
    }

    /// Loads these pictures wherever they are.
    pub fn load(&mut self, pictures: impl IntoIterator<Item = String>) {
        Arc::make_mut(&mut self.pictures).extend(pictures);
    }

    /// Loads every picture from now on, or asks again. The ones that the person loaded one by one stay.
    pub fn set_all(&mut self, has_all: bool) {
        self.has_all = has_all;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Ask, Canvas, New, json_canvas};

    #[test]
    fn a_picture_loads_only_after_the_person_loads_it_or_all_of_them() {
        let mut loads = Loads::default();
        assert!(!loads.allows("https://e.org/a.png") && !loads.has_all());
        loads.load(["https://e.org/a.png".to_string()]);
        assert!(loads.allows("https://e.org/a.png"));
        assert!(!loads.allows("https://e.org/a.png?said=secret"), "another address can carry something else");
        loads.set_all(true);
        assert!(loads.has_all() && loads.allows("https://e.org/b.png"));
        loads.set_all(false);
        assert!(!loads.allows("https://e.org/b.png"));
        assert!(loads.allows("https://e.org/a.png"));
    }

    #[test]
    fn a_file_says_nothing_about_what_loads() {
        let mut canvas = Canvas::new("Root", "![x](https://e.org/a.png)", None);
        let root = canvas.root_id.clone();
        canvas.ask(Ask { document_id: "answer".into(), parent_id: Some(root.clone()), question: "Why?".into(), ..Default::default() }, "now").unwrap();
        canvas.create(New { id: "own".into(), parent_id: Some(root), markdown: "words".into(), is_note: true, ..Default::default() }, "now").unwrap();
        let saved = json_canvas::write(&canvas, &canvas.updated_at);
        assert!(!saved.to_string().contains("loads"));
        assert_eq!(json_canvas::read(saved).unwrap().documents, canvas.documents);
    }
}
