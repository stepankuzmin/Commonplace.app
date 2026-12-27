//! Controls that sit over a document in both the canvas and the reader.
mod images;
use super::Canvas;
use crate::{hole::Hole, text::{layout::Paint, markdown::Kind}};
use serde_json::json;
use crate::theme::Theme;
use gpui::{AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, point, px, rgb, svg};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Content {
    images: images::Images,
    copied: Option<(String, usize, Instant)>,
}

impl Canvas {
    pub(super) fn content(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.load_images(cx);
        if let Some(lightbox) = self.lightbox(cx) {
            return vec![lightbox];
        }
        let mut controls = vec![];
        let theme = *cx.global::<Theme>();
        let active = if self.reader.is_shown {
            self.reader.hovered.and_then(|i| self.reader.panes.get(i)).and_then(|pane| self.index_of(&pane.id)).or_else(|| self.index_of(&self.current))
        } else {
            self.hovered.filter(|i| !self.cards[*i].is_collapsed && self.camera_of(*i).scale >= super::BUTTONS)
        };
        let Some(index) = active else { return controls };
        let view = self.text_view(index);
        controls.extend(self.image_controls(&view, cx));
        let id = &self.cards[index].id;
        for (i, wide) in view.layout.wides.iter().enumerate() {
            let Some(range) = &wide.code else { continue };
            let at = view.origin + point(px((wide.x + wide.width - 30.) * view.scale), px((wide.y + 5.) * view.scale));
            let size = px(24. * view.scale);
            if !view.clip.contains(&at) || !view.clip.contains(&(at + point(size, size))) { continue; }
            let copied = self.content.copied.as_ref().is_some_and(|(node, block, _)| node == id && *block == i);
            let document = view.layout.document.clone();
            let range = range.clone();
            let id = id.clone();
            controls.push(div().id(("copy-code", i)).role(gpui::Role::Button).aria_label(if copied { "Copied" } else { "Copy code" })
                .absolute().left(at.x).top(at.y).size(size).rounded(px(5. * view.scale)).bg(theme.code)
                .occlude().cursor_pointer().flex().items_center().justify_center()
                .text_color(theme.dim).hover(move |style| style.bg(theme.border))
                .child(svg().path(if copied { "check" } else { "copy" }).size(px(14. * view.scale))
                    .text_color(if copied { rgb(0x349e55).into() } else { theme.dim }))
                .on_click(cx.listener(move |canvas, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(document.text[range.clone()].to_owned()));
                    let now = Instant::now();
                    canvas.content.copied = Some((id.clone(), i, now));
                    cx.notify();
                    cx.spawn(async move |canvas, cx| {
                        cx.background_executor().timer(Duration::from_millis(1800)).await;
                        let _ = canvas.update(cx, |canvas, cx| {
                            if canvas.content.copied.as_ref().is_some_and(|(_, _, last)| *last == now) {
                                canvas.content.copied = None;
                                cx.notify();
                            }
                        });
                    }).detach();
                })).into_any_element());
        }
        let options = view.layout.document.blocks.iter().filter(|block| matches!(block.kind, Kind::Choice { .. }));
        let frames = view.layout.shapes.iter().filter(|shape| matches!(shape.paint, Paint::Choice(_)));
        for (i, (block, shape)) in options.zip(frames).enumerate() {
            let Kind::Choice { id: quiz, option, answer, enabled: true, .. } = block.kind.clone() else { continue };
            let at = view.origin + point(px(shape.x * view.scale), px(shape.y * view.scale));
            let bounds = gpui::bounds(at, gpui::size(px(shape.w * view.scale), px(shape.h * view.scale)));
            if !bounds.intersects(&view.clip) { continue; }
            let area = bounds.intersect(&view.clip);
            let id = id.clone();
            let label = &view.layout.document.text[block.range.clone()];
            controls.push(div().id(("choice", i)).role(gpui::Role::Button).aria_label(label.to_owned())
                .absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height)
                .occlude().cursor_pointer().rounded(px(7. * view.scale)).hover(move |style| style.bg(theme.highlight))
                .on_click(cx.listener(move |canvas, _, _, cx| {
                    let Some(hole) = &mut canvas.hole else { return };
                    choose(hole, &id, &quiz, option, answer);
                    canvas.lay_out_soon(&id, cx);
                    canvas.save_soon(false, cx);
                })).into_any_element());
        }
        controls
    }
}

fn choose(hole: &mut Hole, id: &str, quiz: &str, option: Option<usize>, answer: usize) {
    let Some(node) = hole.node(id) else { return };
    let state = &node.extension("learn")[quiz];
    let revealed = state["revealed"] == true;
    if option.is_some() == revealed { return; }
    let attempts = state["attempts"].as_u64().unwrap_or(0);
    let next = match option {
        Some(i) => json!({"attempts": attempts.saturating_add(1), "last": {"option": i, "correct": i == answer}, "revealed": true}),
        None => json!({"attempts": attempts, "last": state["last"], "revealed": false}),
    };
    hole.set_block_state(id, quiz, next.as_object().unwrap());
}

#[test]
fn retry_preserves_attempts_and_reveals_the_explanation_only_after_a_choice() {
    use crate::{hole::Hole, text::markdown, hole::format};
    let mut hole = Hole::new("quiz", "```check id=test1\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1,\"explanation\":\"Because.\"}\n```", None);
    let id = hole.root_id.clone();
    let parse = |hole: &Hole| {
        let node = hole.node(&id).unwrap();
        markdown::parse_with_state(&node.markdown, node.extension("learn"))
    };
    assert_eq!(parse(&hole).text, "Q?noyes");
    choose(&mut hole, &id, "test1", Some(0), 1);
    let mut hole = format::read(format::write(&hole, &hole.updated_at)).unwrap();
    assert!(parse(&hole).text.contains("Because."));
    choose(&mut hole, &id, "test1", None, 1);
    assert_eq!(parse(&hole).text, "Q?noyes");
    assert_eq!(hole.node(&id).unwrap().extension("learn")["test1"]["last"]["correct"], false);
    choose(&mut hole, &id, "test1", Some(1), 1);
    let state = &hole.node(&id).unwrap().extension("learn")["test1"];
    assert_eq!(state["last"]["correct"], true);
    assert_eq!(state["attempts"], 2);
}
