//! Folds what the person means and shows it.

use super::Canvas;
pub use crate::book::fold::{Scope, is_folded, set_folded, translate};
use gpui::{Context, Pixels, Point};

impl Canvas {
    /// Folds what the person means, or opens it if all of it is folded.
    pub(super) fn fold(&mut self, card: usize, scope: Scope, cx: &mut Context<Self>) {
        let Some(book) = &mut self.book else { return };
        let id = &self.cards[card].id;
        let folds = !is_folded(book, id, scope);
        set_folded(book, id, scope, folds);
        self.glide = None;
        self.show_folds();
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Takes over from the document which cards are folded and where they are.
    pub(super) fn show_folds(&mut self) {
        let Some(book) = &self.book else { return };
        for card in &mut self.cards {
            if let Some(node) = book.node(&card.id) {
                (card.x, card.y) = (node.position.0 as f32, node.position.1 as f32);
                card.change(|card| card.is_collapsed = node.collapsed);
            }
        }
    }

    /// The other mouse button folds the whole branch.
    pub(super) fn fold_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((card, super::Part::Fold)) = self.hit(position) {
            self.fold(card, Scope::Branch, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Book, New, json_canvas};
    use serde_json::json;

    fn tree() -> Book {
        let mut book = Book::new("Root", "root", None);
        let root = book.root_id.clone();
        for (id, parent) in [("a", &*root), ("b", &*root), ("c", "a")] {
            book.create(
                New { id: id.into(), parent_id: Some(parent.into()), markdown: id.into(), position: (500., 200.), ..Default::default() },
                "now",
            )
            .unwrap();
        }
        book
    }

    #[test]
    fn children_fold_where_they_are_and_leave_their_card_open() {
        let mut book = tree();
        let root = book.root_id.clone();
        set_folded(&mut book, &root, Scope::Children, true);
        assert!(!book.nodes[&root].collapsed && ["a", "b", "c"].iter().all(|id| book.nodes[*id].collapsed && book.nodes[*id].position == (500., 200.)));
        assert!(is_folded(&book, &root, Scope::Children) && !is_folded(&book, &root, Scope::Branch));
        set_folded(&mut book, "c", Scope::Card, false);
        assert!(is_folded(&book, &root, Scope::Children), "only the cards right below count");
    }

    #[test]
    fn expanding_one_card_restores_the_dragged_stack_after_reopening() {
        let mut book = tree();
        let root = book.root_id.clone();
        book.set_extension(&root, "canvas", json!({"other": 1}));
        let (x, y) = book.node(&root).unwrap().position;
        set_folded(&mut book, &root, Scope::Branch, true);
        assert_eq!(book.node("c").unwrap().position, (x + 48., y + 96.));
        assert_eq!(book.node("b").unwrap().position, (x + 24., y + 144.));
        translate(&mut book, "a", (12., -5.));
        let mut book = json_canvas::read(json_canvas::write(&book, &book.updated_at)).unwrap();
        set_folded(&mut book, "a", Scope::Card, false);
        assert_eq!(book.node("a").unwrap().position, (512., 195.));
        assert!(!book.node("a").unwrap().collapsed);
        assert!(book.node("b").unwrap().collapsed);
        assert_eq!(book.node(&root).unwrap().extension("canvas"), &json!({"other": 1}));
    }
}
