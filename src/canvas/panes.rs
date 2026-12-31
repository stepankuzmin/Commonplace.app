//! Draws the reader: each pane with its text, its bar, its tab and the field for questions.

use super::{
    CanvasView, Drag,
    attached::SIZE,
    paint::TextPainter,
    reader::{BAR, GUTTER, LEAVE, TOP, strip_place},
    tail::{TailPainter, paint_caret},
};
use crate::{
    controls::{press, tip},
    motion::ease_out,
    theme::Theme,
    trail::{Frame, has_title},
};
use gpui::{
    AnyElement, App, Bounds, BoxShadow, ContentMask, Context, Element, ElementId, Entity, FontWeight, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PinchEvent, Pixels, RenderImage, ScrollEvent, StatefulInteractiveElement, Style, Styled, Window, bounds, div,
    fill, img, linear_color_stop, linear_gradient, point, prelude::FluentBuilder, px, relative, size, svg,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

const ENTER: Duration = Duration::from_millis(220);

/// The sideways titles of the tabs, by title and height. A new theme needs new ones.
#[derive(Default)]
pub(super) struct TabTitles(HashMap<(String, u32, bool, bool), Option<Arc<RenderImage>>>);

impl CanvasView {
    /// The reader, and how much of it can be seen while it appears or goes away.
    pub(super) fn reader(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (scale, opacity) = self.flight();
        if opacity <= 0. {
            return None;
        }
        let theme = *cx.global::<Theme>();
        let hint = self.field_hint(cx);
        if let Some((composer, _)) = &self.reader.composer {
            composer.update(cx, |composer, cx| composer.set_hint(hint, window, cx));
        }
        self.fit_panes(window);
        let frames = self.reader.stage.frames();
        let mut order: Vec<usize> = (0..frames.len()).filter(|index| frames[*index].exposed > 0.5).collect();
        order.sort_by_key(|index| frames[*index].z);
        let panes: Vec<AnyElement> = order.into_iter().map(|index| self.pane(index, &frames[index], &theme, window, cx)).collect();
        let mut leaving = vec![];
        for (index, (_, frame, since)) in self.reader.leaving.iter().enumerate() {
            let left = 1. - ease_out(since.elapsed().as_secs_f32() / LEAVE.as_secs_f32());
            leaving.push(div().absolute().left(px(frame.x)).top_0().w(px(frame.width)).h_full().bg(theme.background).opacity(left).child(PaneText { canvas_view: cx.entity(), place: Place::Leaving(index) }));
        }
        let (from, to) = (self.in_flight(self.area.origin), self.in_flight(self.area.bottom_right()));
        let reader = div().absolute().left(from.x).top(from.y).w(to.x - from.x).h(to.y - from.y).occlude().bg(theme.background).opacity(opacity);
        let line = div().absolute().left_0().right_0().top(px((TOP - 1.) * scale)).h(px(1.)).bg(theme.border);
        let trail = div().absolute().left_0().right_0().top(px(TOP * scale)).bottom_0().overflow_hidden().children(panes).children(leaving);
        Some(reader.child(trail).child(line).into_any_element())
    }

    fn pane(&mut self, index: usize, frame: &Frame, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let fold = frame.fold();
        let (scale, _) = self.flight();
        let is_current = self.reader.panes[index].id == self.current;
        let entering = if cx.reduce_motion() { 1. } else { (self.reader.panes[index].opened_at.elapsed().as_secs_f32() / ENTER.as_secs_f32()).min(1.) };
        if entering < 1. {
            window.request_animation_frame();
        }
        let entering = ease_out(entering);
        let (front, pointed) = (self.reader.panes[index].front.amount(), self.reader.panes[index].pointed.amount());
        let veil = if fold > 0.5 { 0. } else { (0.45 - 0.23 * pointed) * (1. - front) };
        let opacity = (1. - (fold * 1.15).min(1.)) * entering;
        // The text under a tab cannot be seen, so it is not drawn.
        let stops = self.pane_stops(index, window.is_a11y_active(), cx);
        let content = (fold * 1.15 < 1.).then(|| div()
            .absolute()
            .size_full()
            .opacity(opacity)
            .child(PaneText { canvas_view: cx.entity(), place: Place::Open(index) })
            .child(self.with_keys(div(), "Stop", cx).children(stops))
            // A PDF fills the whole pane.
            .children((!self.fills_pane(index)).then(|| self.bar(index, theme, cx)))
            .children(is_current.then(|| self.foot(index, frame)).flatten()));
        div()
            .id(("document", index))
            .role(gpui::Role::Article)
            .aria_label(self.title_of(&self.reader.panes[index].id))
            .absolute()
            .left(px(frame.x * scale))
            .top_0()
            .w(px(frame.width * scale))
            .h_full()
            .occlude()
            .overflow_hidden()
            .bg(theme.background)
            // A pane over the one before it is a sheet on a sheet.
            .when(index > 0, |pane| pane.border_l_1().border_color(theme.border).shadow(vec![BoxShadow { color: gpui::black().opacity(0.45), offset: point(px(-18.), px(0.)), blur_radius: px(15.), spread_radius: px(-26.), inset: false }]))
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
        let pointed = pane.pointed.amount();
        let button = |id: &'static str, icon: &'static str, label: String, hint: &'static str, is_on: bool| {
            let hover = theme.text.opacity(0.07);
            press((id, index), label, theme)
                .justify_center()
                .tooltip(tip(hint))
                .opacity(if is_on { 1. } else { 0.6 + 0.4 * pointed })
                .size(px(28.))
                .rounded(px(8.))
                .hover(move |style| style.bg(hover))
                .child(svg().path(icon).size(px(if icon == "close" { 16. } else { 14. })).text_color(if is_on { theme.dim } else { theme.faint }))
        };
        let (solid, clear) = (theme.background, theme.background.opacity(0.));
        self.with_keys(div(), "Stop", cx)
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .when(!pane.ground.is_gone(), |bar| {
                let ground = div().absolute().size_full().opacity(pane.ground.amount());
                bar.child(ground.child(div().absolute().top_0().left_0().right_0().h(px(36.)).bg(solid)).child(div().absolute().top(px(36.)).left_0().right_0().h(px(26.)).bg(linear_gradient(180., linear_color_stop(solid, 0.), linear_color_stop(clear, 1.)))))
            })
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .h(px(BAR))
                    .pl(px(((f32::from(self.pane_view(index).origin.x - self.reader_area().left()) - self.reader.stage.frames()[index].x) - 6.).max(4.)))
                    .pr(px(10. + GUTTER))
                    .font_family(".SystemUIFont")
                    .text_size(px(12.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if is_current { theme.heading } else { theme.dim })
                    .child(div().flex_1().min_w_0().px(px(6.)).overflow_hidden().whitespace_nowrap().text_ellipsis().when(!pane.heading.is_gone(), |bar| bar.child(div().relative().top(px(3. * (1. - pane.heading.amount()))).opacity(pane.heading.amount()).overflow_hidden().text_ellipsis().child(title.clone()))))
                    .when(self.can_stop(&pane.id), |bar| {
                        let id = pane.id.clone();
                        bar.child(button("stop", "stop", "Stop".into(), "Stop writing", true).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.stop(&id, cx))))
                    })
                    .children(self.index_of(&pane.id).filter(|card| self.cards[*card].versions > 1).map(|card| {
                        let label = format!("{} versions", self.cards[card].versions);
                        button("versions", "fold-children", label, "Show versions", false).on_click(cx.listener(move |canvas_view, event: &gpui::ClickEvent, window, cx| {
                            canvas_view.toggle_versions_at(card, bounds(event.position(), size(px(0.), px(0.))), window, cx);
                        }))
                    }))
                    .when(is_alone || self.reader.panes.len() > 1, |bar| {
                        let (icon, label, hint) = if is_alone { ("contract", "Show the whole trail".to_string(), "Show the trail · ⌘D") } else { ("expand", format!("Read {title} alone"), "Read alone · ⌘D") };
                        bar.child(button("alone", icon, label, hint, is_alone).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.toggle_alone(index, window, cx))))
                    })
                    .when(index > 0, |bar| bar.child(button("close", "close", format!("Close {title}"), "Close", false).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.close_pane(index, window, cx))))),
            )
    }

    pub(super) fn title_of(&self, id: &str) -> String {
        let title = self.canvas.as_ref().and_then(|canvas| canvas.document(id)).map(|document| document.title.trim()).unwrap_or_default();
        if title.is_empty() { "Untitled".into() } else { title.to_string() }
    }

    /// The field at the end of the current document. It waits unseen until the document is complete.
    fn foot(&self, index: usize, frame: &Frame) -> Option<AnyElement> {
        let (composer, _) = self.reader.composer.as_ref()?;
        let card = self.index_of(&self.reader.panes[index].id)?;
        let (scale, _) = self.flight();
        let pane = &self.reader.panes[index];
        let room = frame.width - self.gutter(&pane.id, pane.strip.is_some());
        let width = px(room.min(pane.layout_width()) * scale);
        let left = (px(room * scale) - width) / 2.;
        Some(div().absolute().left(left).top(px(self.foot_top(index) * scale)).w(width).when(self.cards[card].is_busy(), |field| field.invisible()).child(composer.clone()).into_any_element())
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
        let accent = theme.accent;
        let tab = div().id(("tab", index)).role(gpui::Role::Button).aria_label(format!("Show {title}")).track_focus(&self.reader.panes[index].tab);
        self.with_keys(tab, "Stop", cx)
            .focus_visible(move |style| style.border_2().border_color(accent))
            .when(fold > 0.5, |tab| tab.tab_index(0))
            .on_scroll(cx.listener(move |canvas_view, event, window, cx| canvas_view.pane_scrolled(index, event, window, cx)))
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
            .on_hover(cx.listener(move |canvas_view, is_over: &bool, _, cx| {
                if canvas_view.reader.stage.point_at(is_over.then_some(index)) {
                    canvas_view.reader.hovered = is_over.then_some(index);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.reveal_pane(index, window, cx)))
            .into_any_element()
    }

    fn paint_pane(&mut self, place: Place, theme: &Theme, window: &mut Window, cx: &mut App) {
        let (pane, frame, open) = match place {
            Place::Open(index) => (&self.reader.panes[index], self.reader.stage.frames()[index], self.reader.panes.get(index + 1).map(|pane| pane.id.as_str())),
            Place::Leaving(index) => (&self.reader.leaving[index].0, self.reader.leaving[index].1, None),
        };
        let Some(card) = self.index_of(&pane.id) else { return };
        let view = self.view_of(pane, &frame);
        // While the reader rises, its lines move apart a little, and the letters stay as large as they are.
        let scale = view.scale;
        let painter = TextPainter { layout: view.layout, origin: view.origin, scale, letters: Some(1.), shifts: view.shifts, pictures: Some(&self.content.pictures), theme };
        let is_pdf = self.cards[card].is_pdf;
        if let Place::Open(index) = place
            && is_pdf
        {
            self.paint_pdf_pane(index, theme, window);
        }
        painter.paint_shapes(view.clip, window);
        self.paint_over_figures(card, &view, theme, window, cx);
        for &child in &self.children[card] {
            let is_lit = self.reader.mark == Some(child) || Some(self.cards[child].id.as_str()) == open;
            let glow = if is_lit { 1. } else { self.mark_glow(child) };
            if let Some(anchor) = &self.cards[child].anchor {
                painter.paint_highlight(&anchor.range, view.clip, self.wash_of(child), glow, window);
            }
        }
        if let Some(selection) = self.selection.as_ref().filter(|selection| selection.card == card) {
            painter.fill(&selection.range, view.clip, theme.highlight_strong, window);
        }
        painter.paint(view.clip, window);
        if let (Some(strip), Some((area, more))) = (&pane.strip, strip_place(pane, &view)) {
            // The question leads to its source, and says so under the pointer.
            let is_lit = matches!(place, Place::Open(index) if self.reader.hovered_strip == Some(index));
            let bar = if is_lit { theme.accent } else { theme.border_strong };
            let mut words = *theme;
            words.dim = if is_lit { theme.text } else { theme.dim };
            let line = Bounds { origin: area.origin - point(px(0.), px(2. * scale)), size: size(px(2.), area.size.height + px(if pane.is_cut() { 22. } else { 4. } * scale)) };
            window.paint_quad(fill(line, bar));
            window.with_content_mask(Some(ContentMask { bounds: area.intersect(&view.clip) }), |window| {
                let text = TextPainter { layout: strip, origin: area.origin + point(px(14. * scale), px(0.)), scale, letters: Some(1.), shifts: &[], pictures: None, theme: &words };
                text.paint_shapes(area, window);
                text.paint(area, window);
            });
            self.paint_attached(&pane.attached, view.origin + point(px(14.), px(-28. - SIZE.1)), 1., window);
            if pane.is_cut() {
                let label = if pane.is_strip_open { "LESS" } else { "MORE" };
                super::tail::paint_label(label, more.origin, theme.dim, window, cx);
            }
        }
        let tail = &self.cards[card].tail;
        let is_empty = self.cards[card].is_empty();
        if let Some((since, moves)) = tail.caret().filter(|_| !is_empty) {
            paint_caret(&view, since, pane.em, moves && !cx.reduce_motion(), theme, window);
        }
        let origin = view.origin + point(px(0.), px((view.layout.height + tail.above(is_empty)) * scale));
        TailPainter { origin, width: pane.layout_width(), scale, theme: *theme }.paint(tail, is_empty, window, cx);
        if let Place::Open(index) = place {
            self.paint_margin(card, theme.background, theme, window, cx);
            if !is_pdf {
                self.paint_pane_bar(index, view.clip, theme, window);
            }
        }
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

/// The text of one pane. It takes the mouse as the canvas view does for cards.
struct PaneText {
    canvas_view: Entity<CanvasView>,
    place: Place,
}

/// A pane of the trail, or one that was closed and fades away.
#[derive(Clone, Copy)]
enum Place {
    Open(usize),
    Leaving(usize),
}

impl Element for PaneText {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(match self.place {
            Place::Open(index) => ("pane", index).into(),
            Place::Leaving(index) => ("leaving-pane", index).into(),
        })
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
        let place = self.place;
        self.canvas_view.update(cx, |canvas_view, cx| window.with_content_mask(Some(ContentMask { bounds: area }), |window| canvas_view.paint_pane(place, &theme, window, cx)));
        let Place::Open(index) = place else { return };
        if hitbox.is_hovered(window) || matches!(self.canvas_view.read(cx).drag, Drag::Select) {
            window.set_cursor_style(self.canvas_view.read(cx).pane_cursor(index, window.mouse_position()), hitbox);
        }
        let (canvas_view, own) = (self.canvas_view.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && own.is_hovered(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.pane_pressed(index, event, window, cx));
            }
        });
        let (canvas_view, own) = (self.canvas_view.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let is_over = own.is_hovered(window);
                canvas_view.update(cx, |canvas_view, cx| canvas_view.pane_moved(index, is_over, event, window, cx));
            }
        });
        let canvas_view = self.canvas_view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.mouse_up(event, window, cx));
            }
        });
        let (canvas_view, own) = (self.canvas_view.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && own.should_handle_scroll(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.pane_scrolled(index, event, window, cx));
            }
        });
        let (canvas_view, own) = (self.canvas_view.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase.bubble() && own.is_hovered(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.pane_pinched(index, event.position, 1. + event.delta, window, cx));
            }
        });
    }
}
