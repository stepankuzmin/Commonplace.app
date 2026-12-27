//! Figures, code and quizzes: the controls over them, on cards and in the reader.

mod images;
mod lightbox;
pub(super) mod pictures;
pub(super) mod visual;

use super::{Canvas, paint::TextPainter, view::TextView};
use crate::{
    hole::Hole,
    text::{
        figure,
        layout::{Paint, Shape},
        markdown::Kind,
    },
    theme::{Theme, between},
};
use gpui::{AnyElement, Bounds, ClipboardItem, Context, Div, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, Stateful, StatefulInteractiveElement, Styled, bounds, div, point, prelude::FluentBuilder, px, size, svg};
use pictures::Pictures;
use serde_json::json;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Content {
    pub pictures: Pictures,
    pub picked: Option<visual::Picked>,
    lightbox: Option<lightbox::Lightbox>,
    /// The block under the pointer, whose buttons show.
    pointed: Option<(usize, Block)>,
    copied: Option<(String, usize, Instant)>,
    /// The options of quizzes that the keyboard can reach.
    options: Vec<(String, FocusHandle)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Block {
    /// An index into the figures of the layout.
    Figure(usize),
    /// An index into its wide boxes.
    Code(usize),
}

impl Content {
    /// Forgets the document.
    pub fn clear(&mut self) {
        let mut pictures = std::mem::take(&mut self.pictures);
        pictures.clear();
        *self = Self { pictures, ..Default::default() };
    }

    pub fn has_lightbox(&self) -> bool {
        self.lightbox.is_some()
    }
}

/// A small button of the document, at a place in the window.
fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, area: Bounds<Pixels>, icon: &'static str, icon_size: f32, scale: f32, theme: &Theme) -> Stateful<Div> {
    let theme = *theme;
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label.into())
        .absolute()
        .left(area.left())
        .top(area.top())
        .w(area.size.width)
        .h(area.size.height)
        .rounded(px(6. * scale))
        .border(px(scale.max(0.5)))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme.dim)
        .hover(move |style| style.text_color(theme.heading))
        .child(svg().path(icon).size(px(icon_size * scale)))
}

impl Canvas {
    /// Follows the pointer to the block below it.
    pub(super) fn point_at_block(&mut self, card: Option<usize>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let pointed = card.and_then(|card| {
            let view = self.text_view(card);
            if view.scale < super::BUTTONS || !view.clip.contains(&at) {
                return None;
            }
            let (x, y) = view.to_text(at);
            let is_on = |wide: &crate::text::layout::Wide| wide.code.is_some() && x >= wide.x && x < wide.x + wide.width && y >= wide.y && y < wide.y + wide.height;
            // The button of a diagram stands over the corner of its box.
            let is_near = |index: &usize| {
                let placed = &view.layout.figures[*index];
                view.layout.document.figures[placed.figure].kind == figure::Kind::Mermaid && TextPainter::enlarge(&view, placed, true).contains(&at)
            };
            let figure = self.figure_at(card, at).or_else(|| (0..view.layout.figures.len()).find(is_near));
            let block = figure.map(Block::Figure).or_else(|| view.layout.wides.iter().position(is_on).map(Block::Code))?;
            Some((card, block))
        });
        if std::mem::replace(&mut self.content.pointed, pointed) != pointed {
            cx.notify();
        }
    }

    pub(super) fn content(&mut self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = *cx.global::<Theme>();
        let active = if self.reader.is_shown {
            self.reader.hovered.and_then(|i| self.reader.panes.get(i)).and_then(|pane| self.index_of(&pane.id)).or_else(|| self.index_of(&self.current))
        } else {
            self.hovered.filter(|i| !self.cards[*i].is_collapsed && self.camera_of(*i).scale >= super::BUTTONS)
        };
        let Some(card) = active else { return vec![] };
        let mut controls = self.quiz_controls(card, &theme, cx);
        let view = self.text_view(card);
        let id = &self.cards[card].id;
        let copied = self.content.copied.as_ref().filter(|(node, ..)| node == id).map(|(_, block, _)| *block);
        let pointed = self.content.pointed.filter(|(pointed, _)| *pointed == card).map(|(_, block)| block);
        let code = match pointed {
            Some(Block::Code(index)) => Some(index),
            _ => None,
        };
        controls.extend([code, copied.filter(|copied| Some(*copied) != code)].into_iter().flatten().filter_map(|index| self.copy_button(card, &view, index, copied == Some(index), &theme, cx)));
        if let Some(Block::Figure(index)) = pointed {
            controls.extend(self.figure_button(card, &view, index, &theme, cx));
        }
        let labels = view.layout.figures.iter().enumerate().filter_map(|(index, placed)| {
            let label = match &view.layout.document.figures[placed.figure].kind {
                figure::Kind::Image { alt, .. } => alt.clone(),
                figure::Kind::Mermaid => "Mermaid diagram".to_string(),
                figure::Kind::Show => "Visual".to_string(),
                figure::Kind::Math { .. } => view.layout.document.figures[placed.figure].source.to_string(),
            };
            let area = bounds(view.origin + point(px(placed.x * view.scale), px(placed.y * view.scale)), size(px(placed.w * view.scale), px(placed.h * view.scale)));
            (placed.piece == 0 && area.intersects(&view.clip)).then(|| div().id(("figure", index)).role(gpui::Role::Image).aria_label(label).absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height).into_any_element())
        });
        controls.extend(labels);
        controls
    }

    fn copy_button(&self, card: usize, view: &TextView, index: usize, is_copied: bool, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let wide = view.layout.wides.get(index)?;
        let range = wide.code.clone()?;
        let scale = view.scale;
        let area = bounds(view.origin + point(px((wide.x + wide.width - 33.) * scale), px((wide.y + 7.) * scale)), size(px(26. * scale), px(26. * scale)));
        if !view.clip.contains(&area.origin) || !view.clip.contains(&area.bottom_right()) {
            return None;
        }
        let (document, id, theme) = (view.layout.document.clone(), self.cards[card].id.clone(), *theme);
        let button = button(("copy-code", index), if is_copied { "Copied" } else { "Copy code" }, area, if is_copied { "check" } else { "copy" }, 14., scale, &theme);
        let border = if is_copied { between(theme.border, theme.success, 0.45) } else { theme.border };
        let button = button.bg(theme.code).border_color(border).when(is_copied, |button| button.text_color(theme.success)).hover(move |style| {
            let style = style.bg(theme.card);
            if is_copied { style } else { style.border_color(theme.border_strong).text_color(theme.heading) }
        });
        Some(button.on_click(cx.listener(move |canvas, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(document.text[range.clone()].to_owned()));
            let now = Instant::now();
            canvas.content.copied = Some((id.clone(), index, now));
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
        })).into_any_element())
    }

    /// The corner that changes the size of an image, or the button that enlarges a diagram or a page.
    fn figure_button(&self, card: usize, view: &TextView, index: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let placed = *view.layout.figures.get(index)?;
        let kind = &view.layout.document.figures[placed.figure].kind;
        if placed.is_unknown {
            return None;
        }
        if matches!(kind, figure::Kind::Image { .. }) {
            // The press itself goes to the text, which changes the size.
            let (area, scale) = (TextPainter::corner(view, &placed), view.scale);
            let ink = theme.dim;
            let edge = div().absolute().right(px(3. * scale)).bottom(px(3. * scale)).size(px(7. * scale)).border_r(px(2. * scale)).border_b(px(2. * scale)).border_color(ink);
            let corner = div().id("image-size").absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height).rounded(px(6. * scale)).border(px(scale)).border_color(theme.text.opacity(0.28)).bg(theme.card);
            return view.clip.contains(&area.origin).then(|| corner.cursor_nwse_resize().child(edge).into_any_element());
        }
        let area = TextPainter::enlarge(view, &placed, *kind == figure::Kind::Mermaid);
        let label = if *kind == figure::Kind::Mermaid { "Open diagram fullscreen" } else { "Open visual fullscreen" };
        let (theme, key) = (*theme, placed.key);
        let button = button(("enlarge", index), label, area, "expand", 16., view.scale, &theme).bg(theme.card).border_color(theme.text.opacity(0.22)).shadow_sm().hover(move |style| style.bg(theme.bar));
        (view.clip.contains(&area.origin) && view.clip.contains(&area.bottom_right())).then(|| button.on_click(cx.listener(move |canvas, _, window, cx| canvas.open_figure(card, placed.figure, key, window, cx))).into_any_element())
    }

    /// The options of a quiz. The text itself paints them.
    fn quiz_controls(&mut self, card: usize, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let view = self.text_view(card);
        let (id, layout, scale, origin, clip) = (self.cards[card].id.clone(), view.layout, view.scale, view.origin, view.clip);
        let mut found = vec![];
        for shape in &layout.shapes {
            let (block, option) = match shape.paint {
                Paint::Choice(block, option, None) => (block, Some(option)),
                Paint::Again(block) => (block, None),
                _ => continue,
            };
            let Kind::Check { id: quiz, check, state } = &layout.document.blocks[block].kind else { continue };
            let Shape { x, y, w, h, .. } = *shape;
            let bounds = bounds(origin + point(px(x * scale), px(y * scale)), size(px(w * scale), px(h * scale)));
            // After an answer the other options cannot be chosen any more.
            if bounds.intersects(&clip) && (option.is_none() || state["revealed"] != true) {
                let label = option.map_or("Try again".to_string(), |option| check.options[option].clone());
                found.push((format!("{id}/{block}/{option:?}"), bounds, quiz.clone(), option, check.answer, label));
            }
        }
        // The keyboard keeps its place while the same options are shown.
        let last = std::mem::take(&mut self.content.options);
        let theme = *theme;
        let mut controls = vec![];
        for (name, bounds, quiz, option, answer, label) in found {
            let focus = last.iter().find(|(known, _)| *known == name).map_or_else(|| cx.focus_handle().tab_stop(true), |(_, focus)| focus.clone());
            let area = bounds.intersect(&clip);
            let (id, own_focus) = (id.clone(), focus.clone());
            let ring = move |style: gpui::StyleRefinement| style.border_color(theme.accent).shadow(vec![gpui::BoxShadow { color: theme.accent.opacity(0.28), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2. * scale), inset: false }]);
            controls.push(
                div()
                    .id(SharedString::from(name.clone()))
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .track_focus(&focus)
                    .absolute()
                    .left(area.left())
                    .top(area.top())
                    .w(area.size.width)
                    .h(area.size.height)
                    .block_mouse_except_scroll()
                    .cursor_pointer()
                    .rounded(px(7. * scale))
                    .border(px(scale.max(0.5)))
                    .border_color(theme.border.opacity(0.))
                    .hover(ring)
                    .focus(ring)
                    .on_click(cx.listener(move |canvas, _, window, cx| {
                        let Some(hole) = &mut canvas.hole else { return };
                        // A quiz without an id cannot keep its answer.
                        let Some(quiz) = &quiz else { return };
                        choose(hole, &id, quiz, option, answer);
                        window.focus(if option.is_some() { &canvas.focus } else { &own_focus }, cx);
                        canvas.lay_out_soon(&id, cx);
                        canvas.save_soon(false, cx);
                    }))
                    .into_any_element(),
            );
            self.content.options.push((name, focus));
        }
        controls
    }
}

/// What a question about words in a block is attached to.
pub(super) fn block_anchor(block: &str, text: &str) -> serde_json::Value {
    json!({ "block": { "block_id": block, "selected_text": text } })
}

fn choose(hole: &mut Hole, id: &str, quiz: &str, option: Option<usize>, answer: usize) {
    let Some(node) = hole.node(id) else { return };
    let state = &node.extension("learn")[quiz];
    let revealed = state["revealed"] == true;
    if option.is_some() == revealed {
        return;
    }
    let attempts = state["attempts"].as_u64().unwrap_or(0);
    let next = match option {
        Some(i) => json!({ "attempts": attempts.saturating_add(1), "last": { "option": i, "correct": i == answer }, "revealed": true }),
        None => json!({ "attempts": attempts, "last": state["last"], "revealed": false }),
    };
    hole.set_block_state(id, quiz, next.as_object().expect("it was written as an object"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hole::format, text::markdown};

    #[test]
    fn a_quiz_keeps_its_answers_and_never_changes_the_text() {
        let mut hole = Hole::new("quiz", "```check id=test1\n{\"question\":\"Q?\",\"options\":[\"no\",\"yes\"],\"answer\":1,\"explanation\":\"Because.\"}\n```\nafter", None);
        let id = hole.root_id.clone();
        let state = |hole: &Hole| {
            let document = markdown::parse_node(hole.node(&id).unwrap());
            assert_eq!(document.text, "after");
            let Kind::Check { state, .. } = document.blocks[0].kind.clone() else { panic!("the block is a quiz") };
            state
        };
        choose(&mut hole, &id, "test1", Some(0), 1);
        let mut hole = format::read(format::write(&hole, &hole.updated_at)).unwrap();
        assert_eq!(state(&hole), json!({ "attempts": 1, "last": { "option": 0, "correct": false }, "revealed": true }));
        choose(&mut hole, &id, "test1", None, 1);
        choose(&mut hole, &id, "test1", None, 1);
        assert_eq!((&state(&hole)["last"]["correct"], &state(&hole)["revealed"]), (&json!(false), &json!(false)));
        choose(&mut hole, &id, "test1", Some(1), 1);
        assert_eq!(state(&hole), json!({ "attempts": 2, "last": { "option": 1, "correct": true }, "revealed": true }));
    }
}
