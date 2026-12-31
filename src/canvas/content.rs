//! Figures, code and quizzes: the controls over them, on cards and in the reader.

mod images;
mod lightbox;
pub(super) mod pictures;
pub(super) mod visual;

use super::{CanvasView, paint::TextPainter, view::TextView};
use crate::{
    settings::access::{self, Access},
    text::{
        figure,
        layout::{Allow, Paint, Shape},
        markdown::{Kind, Titled, parse_document, shown_address},
        remote::names,
    },
    theme::{Theme, between},
};
use gpui::{AnyElement, Bounds, ClipboardItem, Context, BoxShadow, Div, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Point, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, bounds, div, point, px, size, svg};
use pictures::Pictures;
use std::{sync::Arc, time::{Duration, Instant}};

#[derive(Default)]
pub(super) struct Content {
    pub pictures: Pictures,
    pub picked: Option<visual::Picked>,
    lightbox: Option<lightbox::Lightbox>,
    /// The block under the pointer, whose buttons show.
    pointed: Option<(usize, Block)>,
    copied: Option<(String, usize, Instant)>,
    /// The link under the pointer, or the image that has a title: its card, its place and what it says.
    titled: Option<(usize, Bounds<Pixels>, SharedString)>,
    /// A quiz that starts again and waits for the keyboard, by its card and its block.
    restarted: Option<(String, usize)>,
    /// The first option of that quiz.
    pub first_option: Option<(String, usize, FocusHandle)>,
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

    /// Forgets the places in a text that is another one now.
    pub fn forget_places(&mut self) {
        (self.picked, self.pointed, self.titled) = (None, None, None);
    }

    pub fn has_lightbox(&self) -> bool {
        self.lightbox.is_some()
    }
}

/// A small button of the document, at a place in the window.
fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>, area: Bounds<Pixels>, (icon, icon_size): (&'static str, f32), (ink, hovered): (Hsla, Hsla), scale: f32) -> Stateful<Div> {
    div()
        .id(id)
        .group("button")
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
        .child(svg().path(icon).size(px(icon_size * scale)).text_color(ink).group_hover("button", move |style| style.text_color(hovered)))
}

impl CanvasView {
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
                view.layout.parsed.figures[placed.figure].kind == figure::Kind::Mermaid && TextPainter::enlarge(&view, placed, true).contains(&at)
            };
            let figure = self.figure_at(card, at).or_else(|| (0..view.layout.figures.len()).find(is_near));
            let block = figure.map(Block::Figure).or_else(|| view.layout.wides.iter().position(is_on).map(Block::Code))?;
            Some((card, block))
        });
        let titled = card.and_then(|card| self.titled_at(card, at, cx.global::<Theme>()));
        if std::mem::replace(&mut self.content.pointed, pointed) != pointed || self.content.titled != titled {
            self.content.titled = titled;
            cx.notify();
        }
    }

    fn titled_at(&self, card: usize, at: Point<Pixels>, theme: &Theme) -> Option<(usize, Bounds<Pixels>, SharedString)> {
        let view = self.text_view(card);
        let parsed = &view.layout.parsed;
        if !view.clip.contains(&at) {
            return None;
        }
        let figure = self.figure_at(card, at);
        if let Some((_, place, words)) = figure.and_then(|index| self.chip(card, index)).filter(|(_, place, _)| place.contains(&at)) {
            return Some((card, place, words.into()));
        }
        let (words, place) = match figure {
            Some(index) => match self.link_in_figure(&view, index, at, theme) {
                Some((place, address)) => (shown_address(&address), place),
                None => (parsed.title_of(Titled::Image(view.layout.figures[index].figure))?.to_string(), view.figure(&view.layout.figures[index])),
            },
            None => {
                let (x, y) = view.to_text(at);
                let link = view.layout.link_index_at(x, y, view.shifts)?;
                let mut runs = parsed.runs.iter().filter(|(_, style)| style.link == Some(link)).map(|(range, _)| range);
                let first = runs.next()?;
                (parsed.words_of_link(link)?, view.passage(&(first.start..runs.next_back().unwrap_or(first).end))?)
            }
        };
        Some((card, place.intersect(&view.clip), words.into()))
    }

    /// Gives the keyboard to the first option of a quiz that was just started again, as soon as it is there.
    pub(super) fn focus_first_option(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, block)) = self.content.restarted.clone() else { return };
        let Some(card) = self.index_of(&id) else { return self.content.restarted = None };
        if self.options(card).iter().any(|(own, option, ..)| (*own, *option) == (block, Some(0))) {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.content.restarted = None;
            self.content.first_option = Some((id, block, focus));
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
        controls.extend(self.allow_buttons(card).into_iter().map(|(allow, _, area)| self.allow_control(card, allow, area, &theme, cx)));
        if let Some((_, place, title)) = self.content.titled.clone().filter(|(titled, ..)| *titled == card) {
            // Each has its own name, so that its words do not stay over a link right beside it.
            controls.push(div().id(title.clone()).absolute().left(place.left()).top(place.top()).w(place.size.width).h(place.size.height).tooltip(crate::controls::tip(title)).into_any_element());
        }
        let view = self.text_view(card);
        let id = &self.cards[card].id;
        let copied = self.content.copied.as_ref().filter(|(document, ..)| document == id).map(|(_, block, _)| *block);
        let pointed = self.content.pointed.filter(|(pointed, _)| *pointed == card).map(|(_, block)| block);
        let code = match pointed {
            Some(Block::Code(index)) => Some(index),
            _ => None,
        };
        controls.extend([code, copied.filter(|copied| Some(*copied) != code)].into_iter().flatten().filter_map(|index| self.copy_button(card, &view, index, copied == Some(index), &theme, cx)));
        if let Some(Block::Figure(index)) = pointed {
            controls.extend(self.figure_button(card, &view, index, &theme, cx));
        }
        controls
    }

    fn copy_button(&self, card: usize, view: &TextView, index: usize, is_copied: bool, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let wide = view.layout.wides.get(index)?;
        wide.code.as_ref()?;
        let scale = view.scale;
        let area = bounds(view.origin + point(px((wide.x + wide.width - 33.) * scale), px((wide.y + 7.) * scale)), size(px(26. * scale), px(26. * scale)));
        if !view.clip.contains(&area.origin) || !view.clip.contains(&area.bottom_right()) {
            return None;
        }
        let theme = *theme;
        let button = button(("copy-code", index), if is_copied { "Copied" } else { "Copy code" }, area, if is_copied { ("check", 14.) } else { ("copy", 14.) }, if is_copied { (theme.success, theme.success) } else { (theme.dim, theme.heading) }, scale);
        let border = if is_copied { between(theme.border, theme.success, 0.45) } else { theme.border };
        let button = button.bg(theme.code).border_color(border).hover(move |style| style.bg(theme.card).border_color(if is_copied { border } else { theme.border_strong }));
        Some(button.tooltip(crate::controls::tip(if is_copied { "Copied" } else { "Copy" })).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.copy_code(card, index, cx))).into_any_element())
    }

    pub(super) fn copy_code(&mut self, card: usize, index: usize, cx: &mut Context<Self>) {
        let view = self.text_view(card);
        let Some(range) = view.layout.wides.get(index).and_then(|wide| wide.code.clone()) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(view.layout.parsed.text[range].to_owned()));
        let now = Instant::now();
        self.content.copied = Some((self.cards[card].id.clone(), index, now));
        cx.notify();
        cx.spawn(async move |canvas_view, cx| {
            cx.background_executor().timer(Duration::from_millis(1800)).await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                if canvas_view.content.copied.as_ref().is_some_and(|(_, _, last)| *last == now) {
                    canvas_view.content.copied = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// The corner that changes the size of an image, or the button that enlarges a diagram or a page.
    fn figure_button(&self, card: usize, view: &TextView, index: usize, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let placed = *view.layout.figures.get(index)?;
        let kind = &view.layout.parsed.figures[placed.figure].kind;
        if placed.is_unknown {
            return None;
        }
        if matches!(kind, figure::Kind::Image { origin: figure::Origin::Area, .. }) {
            return None;
        }
        if matches!(kind, figure::Kind::Image { .. }) {
            // The press itself goes to the text, which changes the size.
            let (area, scale) = (TextPainter::corner(view, &placed), view.scale);
            let ink = theme.dim;
            let edge = div().absolute().right(px(3. * scale)).bottom(px(3. * scale)).size(px(7. * scale)).border_r(px(2. * scale)).border_b(px(2. * scale)).border_color(ink);
            let corner = div().id("image-size").absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height).rounded(px(6. * scale)).border(px(scale)).border_color(theme.text.opacity(0.28)).bg(theme.card);
            let can_drag = self.reader.is_shown || self.is_active(card);
            return (can_drag && view.clip.contains(&area.origin)).then(|| corner.cursor_nwse_resize().tooltip(crate::controls::tip("Drag to resize · double-click to reset")).child(edge).into_any_element());
        }
        let area = TextPainter::enlarge(view, &placed, *kind == figure::Kind::Mermaid);
        let label = if *kind == figure::Kind::Mermaid { "Open diagram fullscreen" } else { "Open visual fullscreen" };
        let (theme, key) = (*theme, placed.key);
        let button = button(("enlarge", index), label, area, ("expand", 16.), (theme.dim, theme.heading), view.scale).tooltip(crate::controls::tip("Open fullscreen")).bg(theme.card).border_color(theme.text.opacity(0.22)).shadow_sm().hover(move |style| style.bg(theme.bar));
        (view.clip.contains(&area.origin) && view.clip.contains(&area.bottom_right())).then(|| button.on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.open_figure(card, placed.figure, key, window, cx))).into_any_element())
    }

    /// Where a button above the text is that asks for the web.
    pub(super) fn allow_button(&self, card: usize, allow: Allow) -> Option<Bounds<Pixels>> {
        let view = self.text_view(card);
        let (_, shape) = view.layout.allows().find(|(own, _)| *own == allow)?;
        Some(view.place(shape.x, shape.y, shape.w, shape.h).intersect(&view.clip)).filter(|area| area.size.height > px(0.))
    }

    /// The buttons above the text that can be seen, with what they say to somebody who does not see the bar.
    pub(super) fn allow_buttons(&self, card: usize) -> Vec<(Allow, String, Bounds<Pixels>)> {
        let layout = self.text_view(card).layout;
        let about = layout.parsed.wish.clone().unwrap_or_else(|| format!("Web images from {}", names(&layout.parsed.blocked_sites)));
        layout.allows().filter_map(|(allow, _)| Some((allow, format!("{}: {about}", allow.words()), self.allow_button(card, allow)?))).collect()
    }

    fn allow_control(&self, card: usize, allow: Allow, area: Bounds<Pixels>, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (scale, theme) = (self.text_view(card).scale, *theme);
        let button = div().id(("allow", allow as usize)).absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height).block_mouse_except_scroll().cursor_pointer().rounded(px(6. * scale));
        button.hover(move |style| style.bg(theme.highlight)).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.allow(card, allow, cx))).into_any_element()
    }

    /// Does what a button above the text says.
    pub(super) fn allow(&mut self, card: usize, allow: Allow, cx: &mut Context<Self>) {
        match allow {
            // Any other picture in this text waits for another click.
            Allow::Images => self.load_pictures(card, cx),
            Allow::Search => self.decide_web(&self.cards[card].id.clone(), true, cx),
            Allow::NoSearch => self.decide_web(&self.cards[card].id.clone(), false, cx),
            Allow::AllImages => access::set(access::Kind::Images, true, cx),
            Allow::AllSearch => access::set(access::Kind::Search, true, cx),
        }
    }

    /// Loads the pictures from the web that a text shows now.
    pub(super) fn load_pictures(&mut self, card: usize, cx: &mut Context<Self>) {
        let pictures: Vec<String> = self.cards[card].parsed.blocked().collect();
        cx.global_mut::<Access>().images.load(pictures);
    }

    /// Follows what the person has allowed or taken back while the cards were made. It does not wait, because the first frame loads pictures.
    pub(super) fn follow_loads(&mut self, cx: &mut Context<Self>) {
        let system = self.system(cx);
        let is_old = |figure: &figure::Figure| figure.web != figure::Web::None && figure.remote().is_some_and(|(picture, _)| self.loads.allows(&picture) != (figure.web == figure::Web::Open));
        let mut rough = vec![];
        for card in self.cards.iter_mut().filter(|card| card.parsed.figures.iter().any(is_old)) {
            let Some(document) = self.canvas.as_ref().and_then(|canvas| canvas.document(&card.id)) else { continue };
            let parsed = Arc::new(parse_document(document, &self.loads));
            rough.extend(parsed.is_rough.then(|| card.id.clone()));
            card.change(|card| card.set_parsed(parsed.clone(), &system));
        }
        rough.iter().for_each(|id| self.lay_out_soon(id, cx));
    }

    /// Follows what the person has allowed or taken back in any window: shows or hides pictures, and lets answers go on that wait for the web.
    pub(super) fn follow_access(&mut self, cx: &mut Context<Self>) {
        let access = cx.global::<Access>();
        if self.loads != access.images {
            self.loads = access.images.clone();
            let ids: Vec<String> = self.cards.iter().filter(|card| card.parsed.figures.iter().any(|figure| figure.web != figure::Web::None)).map(|card| card.id.clone()).collect();
            ids.iter().for_each(|id| self.lay_out_soon(id, cx));
        }
        if cx.global::<Access>().allows(access::Kind::Search) {
            self.go_on_with_web(cx);
        }
        cx.notify();
    }

    /// The options of the quizzes in a text that can be chosen now, and the buttons that start one again: block, option, words and place.
    pub(super) fn options(&self, card: usize) -> Vec<(usize, Option<usize>, String, Bounds<Pixels>)> {
        let view = self.text_view(card);
        let buttons = view.layout.shapes.iter().filter_map(|shape| {
            let (block, option) = match shape.paint {
                Paint::Choice(block, option, None) => (block, Some(option)),
                Paint::Again(block) => (block, None),
                _ => return None,
            };
            let Kind::Check { check, state, .. } = &view.layout.parsed.blocks[block].kind else { return None };
            let Shape { x, y, w, h, .. } = *shape;
            let area = bounds(view.origin + point(px(x * view.scale), px(y * view.scale)), size(px(w * view.scale), px(h * view.scale)));
            // After an answer the other options cannot be chosen any more.
            let can_choose = area.intersects(&view.clip) && (option.is_none() || state["revealed"] != true);
            can_choose.then(|| (block, option, option.map_or("Try again".to_string(), |option| check.options[option].clone()), area.intersect(&view.clip)))
        });
        buttons.collect()
    }

    pub(super) fn choose_option(&mut self, card: usize, block: usize, option: Option<usize>, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        // A quiz without an id cannot keep its answer.
        let Some(Kind::Check { id: Some(quiz), check, .. }) = self.text_view(card).layout.parsed.blocks.get(block).map(|block| block.kind.clone()) else { return };
        if let Some(canvas) = &mut self.canvas {
            canvas.choose(&id, &quiz, option, check.answer);
            // In the canvas view only a card that the keyboard has reached has options for the keyboard.
            if option.is_none() && (self.reader.is_shown || self.is_keyed(card)) {
                self.content.restarted = Some((id.clone(), block));
            }
            self.lay_out_soon(&id, cx);
            self.save_soon(false, cx);
        }
    }

    /// The options of a quiz under the pointer. The text itself paints them.
    fn quiz_controls(&self, card: usize, theme: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (theme, scale) = (*theme, self.text_view(card).scale);
        let glow = BoxShadow { color: theme.accent.opacity(0.28), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2. * scale), inset: false };
        let controls = self.options(card).into_iter().map(|(block, option, _, area)| {
            div()
                .id(("option", block * 10 + option.unwrap_or(9)))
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
                .hover(|style| style.border_color(theme.accent).shadow(vec![glow.clone()]))
                .on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.choose_option(card, block, option, cx)))
                .into_any_element()
        });
        controls.collect()
    }
}

#[cfg(test)]
mod tests;
