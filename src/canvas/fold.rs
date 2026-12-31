//! Collapses what the person means and shows it.

use super::CanvasView;
pub use crate::book::fold::{Scope, is_collapsed, set_collapsed, translate};
use gpui::{Context, Pixels, Point};

impl CanvasView {
    /// Collapses what the person means, or opens it if all of it is collapsed.
    pub(super) fn collapse(&mut self, card: usize, scope: Scope, cx: &mut Context<Self>) {
        let Some(canvas) = &mut self.canvas else { return };
        let id = &self.cards[card].id;
        let collapses = !is_collapsed(canvas, id, scope);
        set_collapsed(canvas, id, scope, collapses);
        self.glide = None;
        self.show_collapsed();
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Takes over from the canvas which cards are collapsed and where they are.
    pub(super) fn show_collapsed(&mut self) {
        let Some(canvas) = &self.canvas else { return };
        for card in &mut self.cards {
            if let Some(document) = canvas.document(&card.id) {
                (card.x, card.y) = (document.position.0 as f32, document.position.1 as f32);
                card.change(|card| card.is_collapsed = document.collapsed);
            }
        }
    }

    /// The other mouse button collapses the whole branch.
    pub(super) fn fold_at(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((card, super::Part::Collapse)) = self.hit(position) {
            self.collapse(card, Scope::Branch, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::{Canvas, New, json_canvas};
    use serde_json::json;

    fn tree() -> Canvas {
        let mut canvas = Canvas::new("Root", "root", None);
        let root = canvas.root_id.clone();
        for (id, parent) in [("a", &*root), ("b", &*root), ("c", "a")] {
            canvas.create(
                New { id: id.into(), parent_id: Some(parent.into()), markdown: id.into(), position: (500., 200.), ..Default::default() },
                "now",
            )
            .unwrap();
        }
        canvas
    }

    #[test]
    fn children_fold_where_they_are_and_leave_their_card_open() {
        let mut canvas = tree();
        let root = canvas.root_id.clone();
        set_collapsed(&mut canvas, &root, Scope::Children, true);
        assert!(!canvas.documents[&root].collapsed && ["a", "b", "c"].iter().all(|id| canvas.documents[*id].collapsed && canvas.documents[*id].position == (500., 200.)));
        assert!(is_collapsed(&canvas, &root, Scope::Children) && !is_collapsed(&canvas, &root, Scope::Branch));
        set_collapsed(&mut canvas, "c", Scope::Card, false);
        assert!(is_collapsed(&canvas, &root, Scope::Children), "only the cards right below count");
    }

    #[test]
    fn expanding_one_card_restores_the_dragged_stack_after_reopening() {
        let mut canvas = tree();
        let root = canvas.root_id.clone();
        canvas.set_extension(&root, "canvas", json!({"other": 1}));
        let (x, y) = canvas.document(&root).unwrap().position;
        set_collapsed(&mut canvas, &root, Scope::Branch, true);
        assert_eq!(canvas.document("c").unwrap().position, (x + 48., y + 96.));
        assert_eq!(canvas.document("b").unwrap().position, (x + 24., y + 144.));
        translate(&mut canvas, "a", (12., -5.));
        let mut canvas = json_canvas::read(json_canvas::write(&canvas, &canvas.updated_at)).unwrap();
        set_collapsed(&mut canvas, "a", Scope::Card, false);
        assert_eq!(canvas.document("a").unwrap().position, (512., 195.));
        assert!(!canvas.document("a").unwrap().collapsed);
        assert!(canvas.document("b").unwrap().collapsed);
        assert_eq!(canvas.document(&root).unwrap().extension("canvas"), &json!({"other": 1}));
    }
}
