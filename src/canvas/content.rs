//! Controls that sit over a document in both the canvas and the reader.
use super::Canvas;
use crate::theme::Theme;
use gpui::{AnyElement, ClipboardItem, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, point, px, rgb, svg};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Content {
    copied: Option<(String, usize, Instant)>,
}

impl Canvas {
    pub(super) fn content(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut controls = vec![];
        let theme = *cx.global::<Theme>();
        let active = if self.reader.is_shown {
            self.reader.hovered.and_then(|i| self.reader.panes.get(i)).and_then(|pane| self.index_of(&pane.id)).or_else(|| self.index_of(&self.current))
        } else {
            self.hovered.filter(|i| !self.cards[*i].is_collapsed && self.camera.scale >= super::BUTTONS)
        };
        let Some(index) = active else { return controls };
        let view = self.text_view(index);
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
        controls
    }
}
