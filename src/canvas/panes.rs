//! Draws the reader: each pane with its text, its bar, its tab and the field for questions.

use super::{
    Canvas, Drag,
    letters::level_for,
    paint::TextPainter,
    reader::{BAR, RISE, SETTLE, TOP},
    tail::{TailPainter, paint_caret},
};
use crate::{
    canvas::card::Tail,
    motion::ease_in_out,
    theme::Theme,
    trail::{Frame, has_title},
};
use gpui::{
    AnyElement, App, Bounds, ContentMask, Context, Element, ElementId, Entity, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderImage, ScrollEvent, StatefulInteractiveElement, Style, Styled, Window, bounds, div,
    fill, img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder, px, relative, size, svg,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

const ENTER: Duration = Duration::from_millis(220);

/// The sideways titles of the tabs, by title and height. A new theme needs new ones.
#[derive(Default)]
pub(super) struct TabTitles(HashMap<(String, u32, bool, bool), Option<Arc<RenderImage>>>);

impl Canvas {
    /// The reader, and how much of it can be seen while it appears or goes away.
    pub(super) fn reader(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let moves = !cx.reduce_motion();
        let since = self.reader.changed_at.filter(|_| moves).map(|at| at.elapsed().as_secs_f32());
        let opacity = match (self.reader.is_shown, since) {
            (true, None) => 1.,
            (true, Some(since)) => ease_in_out(since / RISE.as_secs_f32()),
            (false, Some(since)) => 1. - ease_in_out(since / SETTLE.as_secs_f32()),
            (false, None) => return None,
        };
        if opacity <= 0. {
            return None;
        }
        let theme = *cx.global::<Theme>();
        self.fit_panes(window);
        let frames = self.reader.stage.frames();
        let mut order: Vec<usize> = (0..frames.len()).filter(|index| frames[*index].exposed > 0.5).collect();
        order.sort_by_key(|index| frames[*index].z);
        let panes: Vec<AnyElement> = order.into_iter().map(|index| self.pane(index, &frames[index], &theme, window, cx)).collect();
        let reader = div().absolute().size_full().occlude().bg(theme.background).opacity(opacity);
        let line = div().absolute().left_0().right_0().top(px(TOP - 1.)).h(px(1.)).bg(theme.border);
        Some(reader.child(div().absolute().left_0().right_0().top(px(TOP)).bottom_0().overflow_hidden().children(panes)).child(line).into_any_element())
    }

    fn pane(&mut self, index: usize, frame: &Frame, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fold = frame.fold();
        let is_current = self.reader.panes[index].id == self.current;
        let entering = if cx.reduce_motion() { 1. } else { (self.reader.panes[index].opened_at.elapsed().as_secs_f32() / ENTER.as_secs_f32()).min(1.) };
        if entering < 1. {
            window.request_animation_frame();
        }
        let veil = if is_current || fold > 0.5 { 0. } else if self.reader.hovered == Some(index) { 0.22 } else { 0.45 };
        let opacity = (1. - (fold * 1.15).min(1.)) * entering;
        // The text under a tab cannot be seen, so it is not drawn.
        let pdf = (opacity >= 0.99 && self.reader.is_shown && !self.reader.panes[index].pdf_as_text).then(|| self.pdf_pane(index, window, cx)).flatten();
        let shows_text = pdf.is_none();
        let content = (fold * 1.15 < 1.).then(|| div()
            .absolute()
            .size_full()
            .opacity(opacity)
            .when(shows_text, |pane| pane.child(PaneText { canvas: cx.entity(), index }))
            .children(pdf)
            .child(self.bar(index, theme, cx))
            .children((is_current && shows_text).then(|| self.foot(index, frame, cx)).flatten()));
        div()
            .absolute()
            .left(px(frame.x))
            .top_0()
            .w(px(frame.width))
            .h_full()
            .occlude()
            .overflow_hidden()
            .bg(theme.background)
            .when(index > 0, |pane| pane.border_l_1().border_color(theme.border))
            .children(content)
            .when(veil > 0., |pane| pane.child(div().absolute().size_full().bg(theme.background.opacity(veil))))
            .children(self.index_of(&self.reader.panes[index].id).filter(|_| fold < 0.01).and_then(|card| self.dot_tip(card, self.pane_area(frame), cx)))
            .when(fold > 0.01, |pane| pane.child(self.tab(index, frame, fold, theme, window, cx)))
            .into_any_element()
    }

    /// The bar at the top of a pane. It shows the title when the text is scrolled down.
    fn bar(&self, index: usize, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pane = &self.reader.panes[index];
        let title = self.title_of(&pane.id);
        let is_alone = self.reader.stage.is_alone;
        let is_current = pane.id == self.current;
        let button = |id: &'static str, icon: &'static str, label: String| {
            let (hover, bold) = (theme.text.opacity(0.07), theme.heading);
            div()
                .id((id, index))
                .role(gpui::Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.))
                .rounded(px(8.))
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .child(svg().path(icon).size(px(if icon == "close" { 16. } else { 14. })).text_color(if is_current { bold.opacity(0.6) } else { theme.faint }))
        };
        let (solid, clear) = (theme.background, theme.background.opacity(0.));
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .when(pane.scroll > 4., |bar| {
                bar.child(div().absolute().top_0().left_0().right_0().h(px(36.)).bg(solid))
                    .child(div().absolute().top(px(36.)).left_0().right_0().h(px(26.)).bg(linear_gradient(180., linear_color_stop(solid, 0.), linear_color_stop(clear, 1.))))
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(BAR))
                    .pl(px(((f32::from(self.pane_view(index).origin.x - self.reader_area().left()) - self.reader.stage.frames()[index].x) - 6.).max(4.)))
                    .pr(px(10.))
                    .font_family(".SystemUIFont")
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if is_current { theme.heading } else { theme.dim })
                    .child(div().flex_1().min_w_0().px(px(6.)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(pane.scroll > 64., |bar| bar.child(title.clone())))
                    .when(is_alone || self.reader.panes.len() > 1, |bar| {
                        let (icon, label) = if is_alone { ("contract", "Show the whole trail".to_string()) } else { ("expand", format!("Read {title} alone")) };
                        bar.child(button("alone", icon, label).on_click(cx.listener(move |canvas, _, window, cx| canvas.toggle_alone(index, window, cx))))
                    })
                    .when(index > 0, |bar| bar.child(button("close", "close", format!("Close {title}")).on_click(cx.listener(move |canvas, _, window, cx| canvas.close_pane(index, window, cx))))),
            )
    }

    pub(super) fn title_of(&self, id: &str) -> String {
        let title = self.hole.as_ref().and_then(|hole| hole.node(id)).map(|node| node.title.trim()).unwrap_or_default();
        if title.is_empty() { "Untitled".into() } else { title.to_string() }
    }

    /// The field at the end of the current document. It waits unseen until the document is complete.
    fn foot(&self, index: usize, frame: &Frame, cx: &Context<Self>) -> Option<AnyElement> {
        let (composer, _) = self.reader.composer.as_ref()?;
        let card = self.index_of(&self.reader.panes[index].id)?;
        let width = self.pane_view(index).clip.size.width.min(px(self.reader.panes[index].layout_width()));
        let left = (px(frame.width) - width) / 2.;
        let _ = cx;
        Some(div().absolute().left(left).top(px(self.foot_top(index))).w(width).when(self.cards[card].is_pending, |field| field.invisible()).child(composer.clone()).into_any_element())
    }

    fn tab(&mut self, index: usize, frame: &Frame, fold: f32, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title_of(&self.reader.panes[index].id);
        let is_hovered = self.reader.hovered == Some(index);
        let height = (f32::from(self.reader_area().size.height) - 44.).max(1.);
        let key = (title.clone(), height as u32, theme.is_dark, is_hovered);
        let image = self.tabs.0.entry(key).or_insert_with(|| {
            let color = if is_hovered { theme.heading } else { theme.dim };
            crate::sideways::draw(&title, 12., color, 40., height, window.scale_factor())
        });
        let image = image.clone().filter(|_| has_title(frame.tab));
        div()
            .id(("tab", index))
            .role(gpui::Role::Button)
            .aria_label(format!("Show {title}"))
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(px(frame.tab))
            .overflow_hidden()
            .opacity(fold)
            .bg(if is_hovered { theme.tab_active } else { theme.tab })
            .children(image.map(|image| img(image).absolute().top(px(22.)).left(px((frame.tab - 40.) / 2.)).w(px(40.)).h(px(height))))
            .when(fold > 0.5, |tab| tab.occlude().cursor_pointer())
            .on_hover(cx.listener(move |canvas, is_over: &bool, _, cx| {
                if canvas.reader.stage.point_at(is_over.then_some(index)) {
                    canvas.reader.hovered = is_over.then_some(index);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.reveal_pane(index, window, cx)))
            .into_any_element()
    }

    fn paint_pane(&mut self, index: usize, theme: &Theme, window: &mut Window, cx: &mut App) {
        let Some(card) = self.index_of(&self.reader.panes[index].id) else { return };
        // Letters at this one size are drawn as they are needed.
        let level = level_for(1., false);
        let pane = &mut self.reader.panes[index];
        self.letters.drew(level, &pane.layout, &mut pane.ready[0]);
        let (pane, view) = (&self.reader.panes[index], self.pane_view(index));
        let painter = TextPainter { layout: view.layout, origin: view.origin, scale: 1., letters: Some(1.), shifts: view.shifts, theme };
        let open = self.reader.panes.get(index + 1).map(|pane| pane.id.as_str());
        painter.paint_shapes(view.clip, window);
        for &child in &self.children[card] {
            let is_active = self.reader.mark == Some(child) || Some(self.cards[child].id.as_str()) == open || self.is_flashing(child) || self.is_pointed(child);
            if let Some(anchor) = &self.cards[child].anchor {
                painter.paint_highlight(&anchor.range, view.clip, self.wash_of(child), is_active, window);
            }
        }
        if let Some(selection) = self.selection.as_ref().filter(|selection| selection.card == card) {
            painter.fill(&selection.range, view.clip, theme.highlight_strong, window);
        }
        painter.paint(view.clip, window);
        if let (Some(strip), Some((area, more))) = (&pane.strip, self.strip_place(index)) {
            window.paint_quad(fill(Bounds { size: size(px(2.), area.size.height + if pane.is_cut() { px(18.) } else { px(0.) }), ..area }, theme.border_strong));
            window.with_content_mask(Some(ContentMask { bounds: area.intersect(&view.clip) }), |window| {
                TextPainter { layout: strip, origin: area.origin + point(px(14.), px(0.)), scale: 1., letters: Some(1.), shifts: &[], theme }.paint(area, window);
            });
            if pane.is_cut() {
                let label = if pane.is_strip_open { "LESS" } else { "MORE" };
                super::tail::paint_label(label, more.origin, theme.faint, window, cx);
            }
        }
        let tail = &self.cards[card].tail;
        let is_empty = self.cards[card].is_empty();
        if let Tail::Writing(since) = tail
            && !is_empty
        {
            paint_caret(&view, *since, pane.em, !cx.reduce_motion(), theme, window);
        }
        let origin = view.origin + point(px(0.), px(view.layout.height + tail.above(is_empty)));
        TailPainter { origin, width: pane.layout_width(), scale: 1., theme: *theme }.paint(tail, is_empty, window, cx);
        self.paint_margin(card, theme.background, theme, window, cx);
        self.paint_pane_bar(index, view.clip, theme, window);
    }

    fn paint_pane_bar(&self, index: usize, clip: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
        let pane = &self.reader.panes[index];
        let shown = f32::from(clip.size.height);
        let whole = self.foot_top(index) + pane.scroll + 120.;
        if whole <= shown {
            return;
        }
        let length = (shown * shown / whole).max(24.);
        let top = (shown - length) * (pane.scroll / (whole - shown)).min(1.);
        let bar = bounds(point(clip.right() - px(7.5), clip.top() + px(top + 2.5)), size(px(5.), px(length - 5.)));
        window.paint_quad(fill(bar, theme.text.opacity(0.18)).corner_radii(px(2.5)));
    }
}

/// The text of one pane. It takes the mouse as the canvas does for cards.
struct PaneText {
    canvas: Entity<Canvas>,
    index: usize,
}

impl Element for PaneText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(("pane", self.index).into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, area: Bounds<Pixels>, _: &mut (), window: &mut Window, _: &mut App) -> Hitbox {
        window.insert_hitbox(area, HitboxBehavior::Normal)
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, area: Bounds<Pixels>, _: &mut (), hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
        let theme = *cx.global::<Theme>();
        let index = self.index;
        self.canvas.update(cx, |canvas, cx| window.with_content_mask(Some(ContentMask { bounds: area }), |window| canvas.paint_pane(index, &theme, window, cx)));
        if hitbox.is_hovered(window) || matches!(self.canvas.read(cx).drag, Drag::Select) {
            window.set_cursor_style(self.canvas.read(cx).pane_cursor(index, window.mouse_position()), hitbox);
        }
        let (canvas, own) = (self.canvas.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && own.is_hovered(window) {
                canvas.update(cx, |canvas, cx| canvas.pane_pressed(index, event, window, cx));
            }
        });
        let (canvas, own) = (self.canvas.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let is_over = own.is_hovered(window);
                canvas.update(cx, |canvas, cx| canvas.pane_moved(index, is_over, event, window, cx));
            }
        });
        let canvas = self.canvas.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                canvas.update(cx, |canvas, cx| canvas.mouse_up(event, window, cx));
            }
        });
        let (canvas, own) = (self.canvas.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && own.should_handle_scroll(window) {
                canvas.update(cx, |canvas, cx| canvas.pane_scrolled(index, event, window, cx));
            }
        });
    }
}
