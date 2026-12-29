//! Folds a card, a card with everything below it, or only what is below it.
//!
//! A folded branch becomes a stack. The card at its top keeps where every card was, and gives the places back when one of them opens.

use super::{Canvas, card::COLLAPSED};
use crate::book::{Book, Node, Update};
use gpui::{Context, Pixels, Point};
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Card,
    Branch,
    Children,
}

const GAP: f64 = 12.;
const INDENT: f64 = 24.;
/// Deeper cards are not indented further.
const MOST_INDENTS: usize = 3;

fn stack(node: &Node) -> Option<&Map<String, Value>> {
    let stack = &node.extension("canvas")["collapse_stack"];
    (stack["version"] == 1).then(|| stack["positions"].as_object()).flatten()
}

fn point(position: &Value) -> Option<(f64, f64)> {
    position["x"].as_f64().zip(position["y"].as_f64())
}

/// Moves the place that a stack keeps for a card, because the card itself has moved.
pub(super) fn translate(book: &mut Book, id: &str, (dx, dy): (f64, f64)) {
    for node in book.nodes.values_mut().filter(|node| stack(node).is_some()) {
        if let Some((x, y)) = stack(node).and_then(|positions| point(positions.get(id)?)) {
            Arc::make_mut(node).extensions["canvas"]["collapse_stack"]["positions"][id] = json!({ "x": x + dx, "y": y + dy });
        }
    }
}

pub(super) fn forget_stacks(book: &mut Book) {
    for node in book.nodes.values_mut().filter(|node| stack(node).is_some()) {
        Arc::make_mut(node).extensions["canvas"].as_object_mut().expect("it holds a stack").shift_remove("collapse_stack");
    }
}

/// Opens every stack that holds one of these cards.
fn restore(book: &mut Book, cards: &[(String, usize)]) {
    let holds_one = |node: &&Arc<Node>| stack(node).is_some_and(|positions| cards.iter().any(|(id, _)| positions.contains_key(id)));
    let owners: Vec<Arc<Node>> = book.nodes.values().filter(holds_one).cloned().collect();
    for owner in owners {
        for (id, position) in stack(&owner).expect("it holds a stack") {
            if let Some(position) = point(position) {
                book.update(id, Update { position: Some(position), ..Default::default() });
            }
        }
        let mut view = owner.extension("canvas").clone();
        view.as_object_mut().expect("it holds a stack").shift_remove("collapse_stack");
        book.set_extension(&owner.id, "canvas", view);
    }
}

/// A card and the cards below it, each before its own branches, with how deep they are.
fn branch(book: &Book, root: &str) -> Vec<(String, usize)> {
    let mut found: Vec<(String, usize)> = vec![];
    let mut pending = vec![(root.to_string(), 0)];
    while let Some((id, depth)) = pending.pop() {
        if found.iter().any(|(known, _)| *known == id) {
            continue;
        }
        let mut children: Vec<(String, usize)> = book.children(&id).filter(|child| !child.is_docked()).map(|child| (child.id.clone(), depth + 1)).collect();
        children.reverse();
        pending.extend(children);
        found.push((id, depth));
    }
    found
}

/// Whether the cards that a person means are folded already, so that the next step opens them.
pub(super) fn is_folded(book: &Book, root: &str, scope: Scope) -> bool {
    let is_folded = |id: &str| book.node(id).is_some_and(|node| node.collapsed);
    match scope {
        Scope::Card => is_folded(root),
        Scope::Branch => branch(book, root).iter().all(|(id, _)| is_folded(id)),
        // What is deeper does not count, because the person sees the cards right below as one shut row.
        Scope::Children => {
            let mut children = book.children(root).filter(|child| !child.is_docked()).peekable();
            children.peek().is_some() && children.all(|child| child.collapsed)
        }
    }
}

pub(super) fn set_folded(book: &mut Book, root: &str, scope: Scope, folds: bool) {
    let mut cards = if scope == Scope::Card { vec![(root.to_string(), 0)] } else { branch(book, root) };
    if scope == Scope::Children {
        cards.remove(0);
    }
    if !folds || scope == Scope::Branch {
        restore(book, &cards);
    }
    for (id, _) in &cards {
        book.update(id, Update { collapsed: Some(folds), ..Default::default() });
    }
    if folds && scope == Scope::Branch && cards.len() > 1 {
        let (x, y) = book.nodes[root].position;
        let mut positions = Map::new();
        for (row, (id, depth)) in cards.iter().enumerate() {
            let (old_x, old_y) = book.nodes[id].position;
            positions.insert(id.clone(), json!({ "x": old_x, "y": old_y }));
            let place = (x + INDENT * (*depth).min(MOST_INDENTS) as f64, y + row as f64 * (f64::from(COLLAPSED) + GAP));
            book.update(id, Update { position: Some(place), ..Default::default() });
        }
        let mut view = book.nodes[root].extension("canvas").as_object().cloned().unwrap_or_default();
        view.insert("collapse_stack".into(), json!({ "version": 1, "positions": positions }));
        book.set_extension(root, "canvas", view.into());
    }
}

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
    use crate::book::{New, json_canvas};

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
