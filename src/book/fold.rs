//! Folds a card, a card with everything below it, or only what is below it.
//!
//! A folded branch becomes a stack. The card at its top keeps where every card was, and gives the places back when one of them opens.

use super::{Book, Node, Update, layout::FOLDED};
use serde_json::{Map, Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum Scope {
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
pub fn translate(book: &mut Book, id: &str, (dx, dy): (f64, f64)) {
    for node in book.nodes.values_mut().filter(|node| stack(node).is_some()) {
        if let Some((x, y)) = stack(node).and_then(|positions| point(positions.get(id)?)) {
            Arc::make_mut(node).extensions["canvas"]["collapse_stack"]["positions"][id] = json!({ "x": x + dx, "y": y + dy });
        }
    }
}

pub fn forget_stacks(book: &mut Book) {
    for node in book.nodes.values_mut().filter(|node| stack(node).is_some()) {
        Arc::make_mut(node).extensions["canvas"].as_object_mut().expect("it holds a stack").shift_remove("collapse_stack");
    }
}

/// Forgets the places in every stack that holds one of these cards. The cards stay where they are.
pub fn forget_stacks_of(book: &mut Book, ids: &[String]) {
    for node in book.nodes.values_mut().filter(|node| stack(node).is_some_and(|positions| ids.iter().any(|id| positions.contains_key(id)))) {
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
pub fn is_folded(book: &Book, root: &str, scope: Scope) -> bool {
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

pub fn set_folded(book: &mut Book, root: &str, scope: Scope, folds: bool) {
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
            let place = (x + INDENT * (*depth).min(MOST_INDENTS) as f64, y + row as f64 * (f64::from(FOLDED) + GAP));
            book.update(id, Update { position: Some(place), ..Default::default() });
        }
        let mut view = book.nodes[root].extension("canvas").as_object().cloned().unwrap_or_default();
        view.insert("collapse_stack".into(), json!({ "version": 1, "positions": positions }));
        book.set_extension(root, "canvas", view.into());
    }
}
