#[test]
fn copied_trail_preserves_headings_quotes_and_pending_answers() {
    use crate::hole::{Ask, Hole};
    let mut hole = Hole::new("One", "First", None);
    hole.ask(
        Ask { node_id: "two".into(), parent_id: Some(hole.root_id.clone()), selected_text: "First".into(), question: "Why?".into(), ..Default::default() },
        "now",
    )
    .unwrap();
    assert_eq!(markdown(&hole, "two", true), "# One\n\nFirst\n\n---\n\n## Why?\n\n> Asked about: “First” — Why?\n\n_(still being written)_\n");
    assert!(markdown(&hole, "two", false).starts_with("# Why?\n"));
}

use super::{Canvas, button, icon};
use crate::{
    hole::{Hole, LENSES, portable},
    theme::Theme,
};
use gpui::{AppContext, ClipboardItem, Context, Div, ParentElement, StatefulInteractiveElement, Styled, px};

fn markdown(hole: &Hole, id: &str, trail: bool) -> String {
    let path = if trail { hole.lineage(id) } else { hole.node(id).into_iter().collect() };
    let mut parts = Vec::new();
    for (depth, node) in path.iter().enumerate() {
        let title = if node.title.is_empty() { "Untitled" } else { &node.title };
        let mut part = format!("{} {title}\n\n", "#".repeat(1 + depth.min(3)));
        let text = |name: &str| node.origin[name].as_str().filter(|s| !s.is_empty());
        let mut asks = Vec::new();
        if let Some(key) = text("lens") {
            asks.push(LENSES.iter().find(|(k, ..)| *k == key).map_or(key, |(_, label, _)| label));
        }
        asks.extend(text("question"));
        if let Some(selected) = text("selected_text") {
            part += &format!("> Asked about: “{selected}”");
            if !asks.is_empty() {
                part += &format!(" — {}", asks.join(" — "));
            }
            part += "\n\n";
        } else if !asks.is_empty() {
            part += &format!("> Follow-up — {}\n\n", asks.join(" — "));
        }
        let body = node.markdown.trim();
        part += if body.is_empty() { "_(still being written)_" } else { body };
        part.push('\n');
        parts.push(part);
    }
    parts.join("\n---\n\n")
}

impl Canvas {
    pub(in crate::canvas) fn copy_document(&self, id: &str, trail: bool, cx: &mut Context<Self>) {
        if let Some(hole) = &self.hole {
            cx.write_to_clipboard(ClipboardItem::new_string(markdown(hole, id, trail)));
        }
    }

    fn export_file(&self, snapshot: bool, cx: &mut Context<Self>) {
        let Some(mut hole) = self.hole.clone() else { return };
        hole.set_view_state(&self.view_state());
        let store = self.store.clone();
        let name = portable::file_name(&hole.title, if snapshot { "html" } else { "rabbithole" });
        let chosen = cx.prompt_for_new_path(&std::env::home_dir().unwrap_or_default(), Some(&name));
        cx.spawn(async move |canvas, cx| {
            let result = cx
                .background_spawn(async move {
                    let Some(path) = chosen.await?? else { return Ok::<_, anyhow::Error>(()) };
                    let files = store.files(&hole.id)?;
                    let body = if snapshot { portable::snapshot(&hole, &files) } else { portable::export(&hole, &files) };
                    crate::store::write(&path, body.as_bytes())
                })
                .await;
            if let Err(error) = result {
                let _ = canvas.update(cx, |canvas, cx| canvas.file_error(error, cx));
            }
        })
        .detach();
    }

    pub(super) fn share_options(&self, panel: Div, cx: &mut Context<Self>) -> Div {
        let theme = *cx.global::<Theme>();
        let option = |name, label| button(name, label, &theme).justify_start().h(px(36.)).child(icon(name, &theme)).child(label);
        panel
            .children([("copy", "Copy document as Markdown", false), ("trail", "Copy trail as Markdown", true)].map(|(name, label, trail)| {
                option(name, label).on_click(cx.listener(move |canvas, _, window, cx| {
                    canvas.dismiss_library(window, cx);
                    canvas.copy_document(&canvas.current, trail, cx);
                }))
            }))
            .children([("package", "Save .rabbithole file…", false), ("download", "Save HTML snapshot…", true)].map(|(name, label, snapshot)| {
                option(name, label).on_click(cx.listener(move |canvas, _, window, cx| {
                    canvas.dismiss_library(window, cx);
                    canvas.export_file(snapshot, cx);
                }))
            }))
    }
}
