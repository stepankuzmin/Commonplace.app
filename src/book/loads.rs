//! Which pictures from the web a text may load. A manipulated answer could send parts of a conversation to a stranger in the
//! address of a picture, so what AI wrote loads none before the person clicks "Load". This is no part of the document: it stays
//! on this Mac in a file beside it, and never goes into a `.canvas` file or a snapshot.

use super::{Book, Node};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Loads {
    /// The digest of the text when the person opened or pasted it. A text that has changed since is not that text.
    opened: Option<String>,
    /// The pictures that were there when the person clicked "Load": the address of an image, or the digest of a block.
    allowed: BTreeSet<String>,
}

pub fn digest(text: &str) -> String {
    Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whether the pictures from the web in this text wait for a click. Only two kinds of text say clearly that no AI wrote them:
/// the person's own notes, and what the person opened or pasted on this Mac.
pub fn waits_for_click(node: &Node) -> bool {
    let is_own_note = node.is_note() && node.origin["author"].is_null();
    let is_as_opened = node.loads.opened.as_ref().is_some_and(|opened| *opened == digest(&node.markdown));
    !is_own_note && !is_as_opened
}

impl Loads {
    pub fn allows(&self, picture: &str) -> bool {
        self.allowed.contains(picture)
    }
}

impl Book {
    /// Remembers that the person opened or pasted the first text.
    pub fn opened_by_person(&mut self) {
        let root = self.root_id.clone();
        if let Some(node) = self.node_mut(&root) {
            node.loads.opened = Some(digest(&node.markdown));
        }
    }

    /// Remembers which pictures of a text the person wants to see.
    pub fn allow_pictures(&mut self, id: &str, pictures: impl IntoIterator<Item = String>) {
        if let Some(node) = self.node_mut(id) {
            node.loads.allowed.extend(pictures);
        }
    }

    /// The file beside the document.
    pub fn write_loads(&self) -> Value {
        let nodes = self.nodes.values().filter(|node| node.loads != Loads::default());
        let nodes: Map<String, Value> = nodes.map(|node| (node.id.clone(), json!({ "opened": node.loads.opened, "allowed": node.loads.allowed }))).collect();
        json!({ "book_id": self.id, "nodes": nodes })
    }

    pub fn read_loads(&mut self, saved: &Value) {
        for (id, saved) in saved["nodes"].as_object().into_iter().flatten() {
            if let Some(node) = self.node_mut(id) {
                let allowed = saved["allowed"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
                node.loads = Loads { opened: saved["opened"].as_str().map(str::to_string), allowed };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Ask, New, json_canvas};

    fn waits(book: &Book, id: &str) -> bool {
        waits_for_click(book.node(id).unwrap())
    }

    #[test]
    fn only_own_notes_and_opened_texts_load_pictures_by_themselves() {
        let mut book = Book::new("Root", "text", None);
        let root = book.root_id.clone();
        assert!(waits(&book, &root), "an agent or a file may have brought it");
        book.opened_by_person();
        assert!(!waits(&book, &root));

        book.ask(Ask { node_id: "answer".into(), parent_id: Some(root.clone()), question: "Why?".into(), ..Default::default() }, "now").unwrap();
        book.answer("answer", None, Some("because"), None);
        let note = |id: &str, is_note, is_by_agent| New { id: id.into(), parent_id: Some(root.clone()), markdown: "words".into(), is_note, is_by_agent, ..Default::default() };
        for new in [note("own", true, false), note("agent", true, true), note("page", false, false)] {
            book.create(new, "now").unwrap();
        }
        assert_eq!(["answer", "own", "agent", "page"].map(|id| waits(&book, id)), [true, false, true, true]);

        // A model wrote the text of a PDF anew.
        book.answer(&root, None, Some("another text"), None);
        assert!(waits(&book, &root));
    }

    #[test]
    fn a_file_does_not_say_that_the_person_opened_a_text_or_clicked() {
        let mut book = Book::new("Root", "text", None);
        let root = book.root_id.clone();
        let before = json_canvas::write(&book, &book.updated_at);
        book.opened_by_person();
        book.allow_pictures(&root, ["https://e.org/a.png".to_string()]);
        let saved = json_canvas::write(&book, &book.updated_at);
        assert_eq!(saved, before);
        let mut again = json_canvas::read(saved).unwrap();
        assert!(waits(&again, &root) && !again.nodes[0].loads.allows("https://e.org/a.png"));
        again.read_loads(&book.write_loads());
        assert_eq!(again.nodes, book.nodes);
    }
}
