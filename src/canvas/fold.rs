use super::{Canvas, Hole, Update};
use gpui::Context;
use serde_json::{Value, json};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Scope {
    Card,
    Branch,
}

fn stack(node: &crate::hole::Node) -> Option<&serde_json::Map<String, Value>> {
    let stack = &node.extension("canvas")["collapse_stack"];
    (stack["version"] == 1).then(|| stack["positions"].as_object()).flatten()
}

pub(super) fn translate(hole: &mut Hole, id: &str, (dx, dy): (f64, f64)) {
    for node in hole.nodes.values_mut() {
        let Some(position) = stack(node).and_then(|positions| positions.get(id)) else {
            continue;
        };
        let (Some(x), Some(y)) = (position["x"].as_f64(), position["y"].as_f64()) else {
            continue;
        };
        std::sync::Arc::make_mut(node).extensions["canvas"]["collapse_stack"]["positions"][id] = json!({"x": x + dx, "y": y + dy});
    }
}

fn restore(hole: &mut Hole, targets: &[(String, usize)]) {
    let owners: Vec<_> = hole
        .nodes
        .values()
        .filter(|node| stack(node).is_some_and(|positions| targets.iter().any(|(id, _)| positions.contains_key(id))))
        .cloned()
        .collect();
    for owner in owners {
        for (id, position) in stack(&owner).unwrap() {
            if let (Some(x), Some(y)) = (position["x"].as_f64(), position["y"].as_f64()) {
                hole.update(
                    id,
                    Update {
                        position: Some((x, y)),
                        ..Default::default()
                    },
                );
            }
        }
        let mut view = owner.extension("canvas").clone();
        view.as_object_mut().unwrap().shift_remove("collapse_stack");
        hole.set_extension(&owner.id, "canvas", view);
    }
}

fn toggle(hole: &mut Hole, root: &str, scope: Scope) {
    let mut targets = vec![];
    let mut pending = vec![(root.to_owned(), 0usize)];
    let mut seen = std::collections::HashSet::new();
    while let Some((id, depth)) = pending.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        if scope == Scope::Branch {
            let children: Vec<_> = hole
                .children(&id)
                .filter(|child| !child.is_docked())
                .map(|child| (child.id.clone(), depth + 1))
                .collect();
            pending.extend(children.into_iter().rev());
        }
        targets.push((id, depth));
    }
    let collapse = targets.iter().any(|(id, _)| !hole.nodes[id].collapsed);
    if !collapse || scope == Scope::Branch {
        restore(hole, &targets);
    }
    let compact = collapse && targets.len() > 1;
    let (x, y) = hole.nodes[root].position;
    let mut positions = serde_json::Map::new();
    for (row, (id, depth)) in targets.iter().enumerate() {
        let position = compact.then(|| {
            let (old_x, old_y) = hole.nodes[id].position;
            positions.insert(id.clone(), json!({"x":old_x,"y":old_y}));
            (x + 24. * (*depth).min(3) as f64, y + row as f64 * (super::card::COLLAPSED as f64 + 12.))
        });
        hole.update(
            id,
            Update {
                collapsed: Some(collapse),
                position,
                ..Default::default()
            },
        );
    }
    if compact {
        let mut view = hole.nodes[root].extension("canvas").as_object().cloned().unwrap_or_default();
        view.insert("collapse_stack".into(), json!({"version":1,"positions":positions}));
        hole.set_extension(root, "canvas", view.into());
    }
}

impl Canvas {
    pub(super) fn fold(&mut self, index: usize, scope: Scope, cx: &mut Context<Self>) {
        let Some(hole) = &mut self.hole else { return };
        toggle(hole, &self.cards[index].id, scope);
        for card in &mut self.cards {
            if let Some(node) = hole.node(&card.id) {
                card.is_collapsed = node.collapsed;
                (card.x, card.y) = (node.position.0 as f32, node.position.1 as f32);
            }
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    pub(super) fn fold_at(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        let (x, y) = self.to_canvas(position);
        if let Some((index, super::Part::Fold)) = self.hit(x, y) {
            self.fold(index, Scope::Branch, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hole::{New, format};

    #[test]
    fn expanding_one_card_restores_the_dragged_stack_after_reopening() {
        let mut hole = Hole::new("Root", "root", None);
        let root = hole.root_id.clone();
        for (id, parent) in [("a", &*root), ("b", &*root), ("c", "a")] {
            hole.create(
                New {
                    id: id.into(),
                    parent_id: Some(parent.into()),
                    markdown: id.into(),
                    position: (500., 200.),
                    ..Default::default()
                },
                "now",
            )
            .unwrap();
        }
        hole.set_extension(&root, "canvas", json!({"other": 1}));
        let (x, y) = hole.node(&root).unwrap().position;
        toggle(&mut hole, &root, Scope::Branch);
        assert_eq!(hole.node("c").unwrap().position, (x + 48., y + 96.));
        assert_eq!(hole.node("b").unwrap().position, (x + 24., y + 144.));
        translate(&mut hole, "a", (12., -5.));
        let mut hole = format::read(format::write(&hole, &hole.updated_at)).unwrap();
        toggle(&mut hole, "a", Scope::Card);
        assert_eq!(hole.node("a").unwrap().position, (512., 195.));
        assert!(!hole.node("a").unwrap().collapsed);
        assert!(hole.node("b").unwrap().collapsed);
        assert_eq!(hole.node(&root).unwrap().extension("canvas"), &json!({"other": 1}));
    }
}
