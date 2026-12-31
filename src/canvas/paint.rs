//! Paints the canvas view. Only what is on the screen is painted.

use super::{
    attached::ROW,
    content::pictures::Pictures,
    auto_tidy::SLIDE,
    BUTTONS, CanvasView, Drag, IDLE, ZOOM_REST,
    camera::{Camera, Rect},
    card::{BAR, Card, EDGE, EM, HEAD, RADIUS, em_for, text_width},
    edges,
    tail::{TailPainter, paint_caret},
    letters::{self, icon_scale, letter_scale, readable_scale},
    view::TextView,
};
use crate::{
    motion::ease_out,
    text::{
        figure,
        layout::{Inset, Line, MarkKind, Paint, Placed, Span, TextLayout},
    },
    theme::{Theme, between},
};
use gpui::{
    InteractiveElement, ParentElement, StatefulInteractiveElement, div,
    App, BorderStyle, Bounds, BoxShadow, ContentMask, Corners, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, LineCap, PathBuilder, PathStyle, StrokeOptions, PinchEvent, Pixels, Point, RenderImage, ScrollEvent, Style, Styled, TransformationMatrix, Window, bounds, fill, linear_color_stop,
    linear_gradient, point, px, quad, relative, rgb, size,
};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

/// How a card is painted: where it is on the screen, at which scale its letters are drawn, and its colors.
pub(super) struct Look {
    pub index: usize,
    pub camera: Camera,
    /// The scale the letters are drawn at. Without letters, each line is a bar.
    pub letters: Option<f32>,
    pub theme: Theme,
}

pub struct Surface(pub Entity<CanvasView>);

const GRID: f32 = 26.;
/// How long a new card takes to appear.
pub(super) const ENTER: Duration = Duration::from_millis(160);
pub(super) const FLIGHT: Duration = Duration::from_millis(340);
/// The time in a frame after which drawing ahead waits for the next frame.
const AHEAD_TIME: Duration = Duration::from_micros(1500);
/// The most letters that one frame adds to what the frame before it showed.
const NEW_LETTERS: usize = 12_000;

impl Element for Surface {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some("canvas".into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, area: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Hitbox {
        self.0.update(cx, |canvas_view, _| {
            if std::mem::take(&mut canvas_view.frames_all) {
                canvas_view.frame_all();
            }
        });
        window.insert_hitbox(area, HitboxBehavior::Normal)
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, area: Bounds<Pixels>, _: &mut (), hitbox: &mut Hitbox, window: &mut Window, cx: &mut App) {
        let theme = *cx.global::<Theme>();
        self.0.update(cx, |canvas_view, cx| {
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
                window.paint_layer(|window| canvas_view.paint_dots(&theme, window));
                window.paint_layer(|window| canvas_view.paint_edges(&theme, window));
                canvas_view.paint_cards(&theme, window, cx);
            });
            let needs_frame = canvas_view.needs_frame();
            // Frames with bars take little time, so they prepare the letters while the zoom goes on.
            let is_free = !needs_frame || !canvas_view.is_readable();
            if (is_free && canvas_view.draw_ahead(&theme, window, cx)) || needs_frame {
                window.request_animation_frame();
            }
            #[cfg(feature = "bench")]
            canvas_view.report();
        });
        if hitbox.is_hovered(window) || !matches!(self.0.read(cx).drag, Drag::None) {
            window.set_cursor_style(self.0.read(cx).cursor(window.mouse_position()), hitbox);
        }
        self.listen(hitbox, window);
    }
}

/// Follows the pointer. It lies over the cards with their fields and buttons and under every other window, so what covers it also covers the cards.
pub(super) fn pointer(canvas_view: Entity<CanvasView>) -> impl IntoElement {
    let listen = move |_, area: Hitbox, window: &mut Window, _: &mut App| {
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.mouse_moved(event, !area.is_hovered(window), window, cx));
            }
        });
    };
    gpui::canvas(|area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal), listen).absolute().size_full()
}

pub(super) fn minimap(canvas_view: Entity<CanvasView>, theme: &Theme) -> impl IntoElement {
    let map = gpui::canvas(|area, window, _| window.insert_hitbox(area, HitboxBehavior::Normal), move |area, hitbox, window, cx| {
        let entity = canvas_view.clone();
        let canvas_view = canvas_view.read(cx);
        let Some(cards) = canvas_view.card_bounds() else { return };
        let visible = canvas_view.visible();
        let map = if let Drag::Minimap { map, .. } = canvas_view.drag {
            map
        } else {
            let mut map = Camera::minimap(cards.union(&visible), area.size.width.into(), area.size.height.into());
            map.x += f32::from(area.left());
            map.y += f32::from(area.top());
            map
        };
        let viewport = map.place_rect(visible);
        let cursor = if matches!(canvas_view.drag, Drag::Minimap { .. }) { gpui::CursorStyle::ClosedHand } else { gpui::CursorStyle::OpenHand };
        window.set_cursor_style(cursor, &hitbox);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                entity.update(cx, |canvas_view, cx| {
                    let press = event.position;
                    let grab = if viewport.contains(&press) { press - viewport.center() } else { Point::default() };
                    canvas_view.glide = None;
                    canvas_view.drag = Drag::Minimap { map, press, grab, moved: false };
                    cx.notify();
                });
            }
        });
        let theme = cx.global::<Theme>();
        for &index in &canvas_view.order {
            let card = &canvas_view.cards[index];
            let color = if canvas_view.is_active(index) { theme.edge_anchor } else if card.is_note { theme.note_border } else { theme.border_strong };
            window.paint_quad(fill(map.place_rect(card.frame()), color));
        }
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            window.paint_quad(quad(viewport, px(2.), theme.accent.opacity(0.04), px(1.), theme.edge_anchor, BorderStyle::Solid));
        });
    });
    div()
        .absolute()
        .right(px(14.))
        .bottom(px(14.))
        .id("minimap")
        .role(gpui::Role::Group)
        .aria_label("Canvas minimap")
        .debug_selector(|| "minimap".into())
        .bg(theme.background.opacity(0.92))
        .border_1()
        .border_color(theme.border)
        .rounded(px(8.))
        .occlude()
        .p(px(6.))
        .child(map.w(px(144.)).h(px(90.)))
}

impl Surface {
    fn listen(&self, hitbox: &Hitbox, window: &mut Window) {
        let (canvas_view, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Right && area.is_hovered(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.fold_at(event.position, cx));
            } else if phase.bubble() && event.button == MouseButton::Left && area.is_hovered(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.mouse_down(event, window, cx));
            }
        });
        let canvas_view = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.mouse_up(event, window, cx));
            }
        });
        let (canvas_view, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && area.should_handle_scroll(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.scrolled(event, window, cx));
            }
        });
        let (canvas_view, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase.bubble() && area.is_hovered(window) {
                canvas_view.update(cx, |canvas_view, cx| canvas_view.pinched(event, window, cx));
            }
        });
    }
}

impl CanvasView {
    /// Where a point of the canvas view is in the window.
    pub(super) fn place(&self, x: f32, y: f32) -> Point<Pixels> {
        self.camera.place(x, y)
    }

    pub(super) fn place_rect(&self, rect: Rect) -> Bounds<Pixels> {
        self.camera.place_rect(rect)
    }

    /// The dots stay where they are while the canvas view moves.
    fn paint_dots(&mut self, theme: &Theme, window: &mut Window) {
        const TILES: u32 = 10;
        let tile = GRID * TILES as f32;
        if self.dots.as_ref().is_none_or(|(is_dark, _)| *is_dark != theme.is_dark) {
            let image = dots(theme.grid, (tile * window.scale_factor()) as u32, TILES);
            if let Some((_, old)) = self.dots.replace((theme.is_dark, image)) {
                let _ = window.drop_image(old);
            }
        }
        let Some((_, image)) = &self.dots else { return };
        let columns = (f32::from(self.area.size.width) / tile).ceil() as usize;
        let rows = (f32::from(self.area.size.height) / tile).ceil() as usize;
        for at in 0..columns * rows {
            let origin = self.area.origin + point(px((at % columns) as f32 * tile), px((at / columns) as f32 * tile));
            let place = bounds(origin, size(px(tile), px(tile)));
            let _ = window.paint_image(place, place, Corners::default(), image.clone(), 0, false);
        }
    }

    fn paint_edges(&self, theme: &Theme, window: &mut Window) {
        let visible = self.visible();
        for &child in &self.order {
            let Some(parent) = self.parents[child] else { continue };
            let (from, to) = (self.cards[parent].frame(), self.cards[child].frame());
            // The curve stays inside the two cards and the space between them, apart from its bend.
            if !from.union(&to).grown(60.).intersects(&visible) {
                continue;
            }
            let mark = self.cards[child].anchor.as_ref().and_then(|anchor| self.cards[parent].mark(&anchor.range));
            let edge = edges::route(&from, &to, mark, self.cards[child].is_followup);
            self.paint_edge(&edge, self.edge_glow(child), theme, window);
        }
        // A branch is joined while it is written.
        if let Some((from, to)) = self.branch_in_writing() {
            self.paint_edge(&edges::route(&from, &to, None, true), 1., theme, window);
        }
    }

    fn paint_edge(&self, edge: &edges::Edge, glow: f32, theme: &Theme, window: &mut Window) {
        let scale = self.camera.scale;
        let place = |(x, y): (f32, f32)| self.place(x, y);
        let mut path = PathBuilder::stroke(px((1.5 * scale).max(0.4)));
        path.move_to(place(edge.start));
        path.cubic_bezier_to(place(edge.end), place(edge.start_control), place(edge.end_control));
        if let Ok(path) = path.build() {
            window.paint_path(path, between(theme.edge, theme.edge_active, glow));
        }
        let radius = px(3. * scale);
        let color = between(if edge.is_anchored { theme.edge_anchor } else { theme.edge }, theme.edge_dot_active, glow);
        let dot = bounds(place(edge.start) - point(radius, radius), size(radius * 2., radius * 2.));
        window.paint_quad(quad(dot, radius, color, px(0.), color, BorderStyle::Solid));
    }

    fn paint_cards(&mut self, theme: &Theme, window: &mut Window, cx: &mut App) {
        let visible = self.visible().grown(40. / self.camera.scale.max(0.4));
        let is_readable = self.is_readable();
        let mut new_letters = 0;
        self.waits_for_letters = false;
        for at in 0..self.order.len() {
            let index = self.order[at];
            if !self.cards[index].frame().intersects(&visible) {
                self.cards[index].has_letters = false;
                continue;
            }
            let card = &mut self.cards[index];
            // When many cards become readable at once, a frame that switched all of them would be late.
            let may_switch = card.has_letters || new_letters < NEW_LETTERS;
            self.waits_for_letters |= is_readable && !may_switch;
            let letters = (is_readable && may_switch).then(|| letter_scale(self.camera.scale));
            let had_letters = std::mem::replace(&mut card.has_letters, letters.is_some());
            if card.has_letters && !had_letters {
                // Only the part of the text inside the card is painted.
                let shown = (card.body().h / card.layout.height.max(1.)).min(1.);
                new_letters += (card.layout.glyphs.len() as f32 * shown) as usize;
            }
            let (camera, theme) = self.flight_of(index, theme).unwrap_or_else(|| self.on_its_way(index, theme));
            let look = Look { index, camera, letters, theme };
            window.paint_layer(|window| self.paint_card(&self.cards[index], &look, window, cx));
            if self.cards[index].pin.is_some() {
                window.paint_layer(|window| self.paint_origin(&self.cards[index], &theme, window, cx));
            }
        }
    }

    /// Where a card is drawn and with which colors while it slides to its place or appears.
    fn on_its_way(&self, card: usize, theme: &Theme) -> (Camera, Theme) {
        let card = &self.cards[card];
        let left = |since: Instant, time: Duration| 1. - ease_out(since.elapsed().as_secs_f32() / time.as_secs_f32());
        let (dx, dy) = card.slide.map_or((0., 0.), |(dx, dy, since)| (dx * left(since, SLIDE), dy * left(since, SLIDE)));
        let unseen = card.entered_at.map_or(0., |since| left(since, ENTER));
        let scale = self.camera.scale;
        let camera = Camera { x: self.camera.x + dx * scale, y: self.camera.y + (dy + 8. * unseen) * scale, scale };
        (camera, if unseen > 0. { theme.faded(1. - unseen) } else { *theme })
    }

    pub(super) fn wash_of(&self, child: usize) -> Wash {
        match &self.cards[child] {
            card if card.is_note && self.is_reaction(child) => Wash::Reaction,
            card if card.is_note => Wash::Note,
            card if card.is_pending => Wash::Waiting,
            _ => Wash::Answer,
        }
    }

    /// A card that flies to its place is painted as if the canvas view were elsewhere.
    fn flight_of(&self, card: usize, theme: &Theme) -> Option<(Camera, Theme)> {
        let flight = self.flight.as_ref().filter(|flight| flight.card == card)?;
        let to = self.place_rect(self.cards[card].frame());
        let share = crate::motion::ease_out(flight.since.elapsed().as_secs_f32() / FLIGHT.as_secs_f32());
        let between = |from: Pixels, to: Pixels| f32::from(from) + f32::from(to - from) * share;
        let scale = self.camera.scale * between(flight.from.size.width, to.size.width) / f32::from(to.size.width);
        let (x, y) = (between(flight.from.origin.x, to.origin.x), between(flight.from.origin.y, to.origin.y));
        Some((Camera { x: x - self.cards[card].x * scale, y: y - self.cards[card].y * scale, scale }, theme.faded(0.05 + 0.95 * share)))
    }

    fn readable_scale(&self) -> f32 {
        readable_scale(self.area.size.width.into(), self.area.size.height.into())
    }

    fn is_readable(&self) -> bool {
        self.camera.scale >= self.readable_scale()
    }

    /// The color and the width of the edge of a card.
    pub(super) fn edge_of(&self, index: usize, card: &Card, scale: f32, theme: &Theme) -> (Hsla, Pixels) {
        // A pinned card is selected in its window and not at its place in the canvas view.
        if self.selected_card.as_ref() == Some(&card.id) && card.is_window == self.cards[index].pin.is_some() {
            return (theme.accent, px((1.5 * scale).max(1.5)));
        }
        let color = if card.is_root || card.id == self.current { theme.border_strong } else if card.is_note { theme.note_border } else { theme.border };
        (color, px(scale.max(0.5)))
    }

    pub(super) fn paint_card(&self, card: &Card, look: &Look, window: &mut Window, cx: &mut App) {
        let Look { index, camera, letters, theme } = look;
        let (index, scale, letters) = (*index, camera.scale, *letters);
        let frame = camera.place_rect(card.frame());
        let radius = px(RADIUS * scale);
        let (paper, head) = if card.is_note { (theme.note, theme.note_head) } else { (theme.card, theme.card_head) };
        let (border, line) = self.edge_of(index, card, scale, theme);
        // A window is glass above the canvas view.
        let head = if card.is_window { theme.bar } else { head };
        let (drop, blur) = if card.is_window { (16., 20.) } else if theme.is_dark { (6., 12.) } else { (4., 9.) };
        // The farther edge comes first, and the card covers the lower part of both.
        for edge in (1..=card.edges()).rev() {
            let by = EDGE * edge as f32;
            let sheet = Rect { x: card.x + by, y: card.y - by, w: card.w - 2. * by, h: card.height().min(HEAD) };
            window.paint_quad(quad(camera.place_rect(sheet), radius, head, px(scale.max(0.5)), theme.border, BorderStyle::Solid));
        }
        let shadow = BoxShadow { color: theme.shadow, offset: point(px(0.), px(drop * scale)), blur_radius: px(blur * scale), spread_radius: px(0.), inset: false };
        window.paint_drop_shadows(frame, Corners::all(radius), &[shadow]);
        window.paint_quad(quad(frame, radius, paper, line, border, BorderStyle::Solid));
        let head_area = camera.place_rect(Rect { h: if card.is_collapsed { card.height() } else { HEAD }, ..card.frame() });
        let corners = if card.is_collapsed { Corners::all(radius) } else { Corners { top_left: radius, top_right: radius, bottom_left: px(0.), bottom_right: px(0.) } };
        window.paint_quad(quad(head_area, corners, head, line, border, BorderStyle::Solid));
        if !card.is_collapsed {
            // The first and the current card have a strong edge, but the line below their head is like that of others.
            let below = if card.is_note { theme.note_border } else { theme.border };
            window.paint_quad(fill(Bounds::from_corners(point(head_area.left() + line, head_area.bottom() - line), point(head_area.right() - line, head_area.bottom())), below));
        }

        let title = TextPainter { layout: &card.title, origin: camera.place(card.x + card.title_left(), card.y + 9.), scale, letters, shifts: &[], pictures: None, theme };
        title.paint(frame, window);
        self.paint_head(card, look, window, cx);
        let flash = theme.accent.opacity(0.16 * self.flash_of(index));
        if flash.a > 0. {
            window.paint_quad(quad(frame, radius, flash, px(0.), flash, BorderStyle::Solid));
        }
        if card.is_collapsed {
            return;
        }
        if card.bar() > 0. {
            self.paint_pdf_card(look, window, cx);
        }
        if card.is_pdf {
            // The pages cover the lower edge and the corner.
            return window.paint_layer(|window| {
                window.paint_quad(quad(frame, radius, border.opacity(0.), line, border, BorderStyle::Solid));
                if scale >= BUTTONS {
                    paint_corner(card, look, self.hovered_corner == Some(look.index), window);
                }
            });
        }
        let body = camera.place_rect(card.body());
        let origin = card.text_origin();
        let view = TextView { layout: &card.layout, shifts: &card.shifts, origin: camera.place(origin.0, origin.1), scale, clip: body };
        let text = TextPainter { layout: &card.layout, origin: view.origin, scale, letters, shifts: &card.shifts, pictures: Some(&self.content.pictures), theme };
        window.with_content_mask(Some(ContentMask { bounds: body }), |window| {
            text.paint_shapes(body, window);
            self.paint_over_figures(index, &view, theme, window, cx);
            for &child in &self.children[index] {
                if let Some(anchor) = &self.cards[child].anchor {
                    text.paint_highlight(&anchor.range, body, self.wash_of(child), self.mark_glow(child), window);
                }
            }
            if let Some(selection) = self.selection.as_ref().filter(|selection| selection.card == index && card.pin.is_none()) {
                text.fill(&selection.range, body, theme.highlight_strong, window);
            }
            text.paint(body, window);
            if let Some(height) = card.question_height() {
                let (x, y) = card.question_origin();
                window.paint_quad(fill(camera.place_rect(Rect { x: x - BAR, y, w: 2., h: height + if card.attached.is_empty() { 0. } else { ROW } }), theme.border_strong));
                self.paint_attached(&card.attached, camera.place(x, y + height + 8.), scale, window);
                // The field has the words while they are changed.
                if let Some(question) = card.question.as_ref().filter(|_| card.writing.is_none()) {
                    TextPainter { layout: question, origin: camera.place(x, y), scale, letters, shifts: &[], pictures: None, theme }.paint(body, window);
                }
            }
            if let Some((since, moves)) = card.tail.caret().filter(|_| !card.is_empty()) {
                paint_caret(&view, since, em_for(EM, card.text_scale), moves && !cx.reduce_motion(), theme, window);
            }
            let (x, y) = card.tail_origin();
            TailPainter { origin: camera.place(x, y), width: text_width(card.w), scale, theme: *theme }.paint(&card.tail, card.is_empty(), window, cx);
            // Behind the reader the dots are only in the reader. A pinned card has them in its window.
            if !self.reader.is_shown && card.is_window == self.cards[index].pin.is_some() {
                self.paint_margin(index, paper, theme, window, cx);
            }
        });
        paint_scroll_bar(card, look, window);
    }

    /// What stands in the head of a card beside its title, and the corner that changes its size.
    fn paint_head(&self, card: &Card, look: &Look, window: &mut Window, cx: &mut App) {
        let Look { index, camera, theme, .. } = look;
        let scale = camera.scale;
        if scale < BUTTONS {
            return;
        }
        let y = card.y + HEAD / 2.;
        if card.is_window {
            paint_icon("pin-active", camera.place(card.x + 21., y), 13., scale, theme.accent, window, cx);
        }
        if let Some((icon, _)) = &card.title_mark {
            paint_icon(icon, camera.place(card.x + card.title_left() - 14., y), 14., scale, theme.dim, window, cx);
        }
        let color = if self.hovered == Some(*index) { theme.dim } else { theme.faint };
        for (_, icon, from_right) in card.buttons() {
            paint_icon(icon, camera.place(card.x + card.w - from_right + 12., y), 16., scale, color, window, cx);
        }
        window.paint_quad(fill(camera.place_rect(Rect { x: card.x + card.w - 35., y: card.y + (HEAD - 14.) / 2., w: 1., h: 14. }), theme.border));
        // The buttons below a question that is changed cover the corner.
        if !card.is_collapsed && card.writing.is_none() {
            paint_corner(card, look, self.hovered_corner == Some(look.index), window);
        }
    }

    /// Whether something may still change without input. After an input, frames keep coming for a moment, so that the next input is shown without delay.
    fn needs_frame(&mut self) -> bool {
        let needs_frame = self.zoomed_at.is_some_and(|at| at.elapsed() < ZOOM_REST) || self.active_at.elapsed() <= IDLE || !matches!(self.drag, Drag::None) || self.waits_for_letters;
        if needs_frame && self.is_readable() {
            self.drawn_ahead = 0;
        }
        needs_frame
    }

    /// Paints cards where nobody sees them at the zooms around this one, which makes GPUI keep the letters.
    /// Otherwise the first frame of a zoom is late, and all frames after it too. Behind bars, it does the same for the
    /// zoom at which letters appear, with a few cards, because cards share most letters. Returns whether there is more to do.
    fn draw_ahead(&mut self, theme: &Theme, window: &mut Window, cx: &mut App) -> bool {
        let (visible, readable, is_readable) = (self.visible(), self.readable_scale(), self.is_readable());
        let shown = self.order.iter().copied().filter(|card| self.cards[*card].has_letters == is_readable && self.cards[*card].frame().intersects(&visible));
        let cards: Vec<usize> = shown.take(if is_readable { usize::MAX } else { 10 }).collect();
        let zooms = letters::neighbours(self.camera.scale.max(readable)).filter(|scale| *scale >= readable);
        let zooms = zooms.flat_map(|scale| cards.iter().map(move |card| (scale, *card)));
        let until = Instant::now() + AHEAD_TIME;
        for (scale, index) in zooms.skip(self.drawn_ahead) {
            if Instant::now() >= until {
                return true;
            }
            let look = Look { index, camera: Camera { scale, ..self.camera }, letters: Some(letter_scale(scale)), theme: *theme };
            let nowhere = ContentMask { bounds: Bounds::default() };
            window.with_content_mask(Some(nowhere), |window| self.paint_card(&self.cards[index], &look, window, cx));
            self.drawn_ahead += 1;
        }
        false
    }

    /// One step of a movement for `bench::print_costs`.
    #[cfg(feature = "bench")]
    pub fn bench_step(&mut self, kind: &str, step: usize, cx: &mut gpui::Context<Self>) {
        let middle = self.cards.len() / 2;
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        let angle = step as f32 / 60. * std::f32::consts::TAU;
        if step == 0 {
            let (x, y) = self.cards[middle].frame().center();
            self.camera = super::camera::Camera { x: w / 2. - x * 0.9, y: h / 2. - y * 0.9, scale: 0.9 };
            if kind == "pan-far" {
                self.frame_all();
            }
        }
        self.active_at = std::time::Instant::now();
        match kind {
            "zoom" => {
                self.camera.zoom_at(w / 2., h / 2., if step < 60 { 0.97 } else { 1. / 0.97 });
                self.zoomed_at = Some(self.active_at);
            }
            "drag" => (self.cards[middle].x, self.cards[middle].y) = (self.cards[middle].x + 5. * angle.cos(), self.cards[middle].y + 5. * angle.sin()),
            "scroll" => drop(self.cards[middle].scroll_by(if step < 60 { 9. } else { -9. })),
            _ => (self.camera.x, self.camera.y) = (self.camera.x + 14. * angle.cos(), self.camera.y + 14. * angle.sin()),
        }
        cx.notify();
    }

    #[cfg(feature = "bench")]
    fn report(&self) {
        crate::bench::drawing(|text| {
            let front = self.order.last().map(|i| &self.cards[*i]);
            let hovered = self.hovered.map_or(0., |i| self.cards[i].scroll);
            let (x, y) = front.map_or((0., 0.), |card| (card.x, card.y));
            let (from, to) = self.selection.as_ref().map_or((0, 0), |selection| (selection.range.start, selection.range.end));
            crate::bench::numbers(text, &[self.camera.x, self.camera.y, self.camera.scale, x, y, hovered, from as f32, to as f32, self.cards.len() as f32]);
        });
    }
}

/// Paints an icon around a point. Icons are drawn at a few sizes only and stretched a little, so that a zoom does not draw them anew for each frame.
pub(super) fn paint_icon(icon: &'static str, middle: Point<Pixels>, side: f32, scale: f32, color: Hsla, window: &mut Window, cx: &App) {
    let drawn = icon_scale(scale);
    let (stretch, side) = (scale / drawn, px(side * drawn));
    let center = middle.scale(window.scale_factor());
    let turn = TransformationMatrix::unit().translate(center).scale(size(stretch, stretch)).translate(point(-center.x, -center.y));
    let _ = window.paint_svg(bounds(middle - point(side / 2., side / 2.), size(side, side)), icon.into(), None, turn, color, cx);
}

/// The corner that changes the size of a card: a line along the round corner, inside its edge.
fn paint_corner(card: &Card, Look { camera, theme, .. }: &Look, is_pointed: bool, window: &mut Window) {
    /// How far the line is from the edge, and how far its straight ends reach.
    const LINE: (f32, f32) = (4.5, 14.);
    let (right, bottom) = (card.x + card.w, card.y + card.height());
    let at = |x: f32, y: f32| camera.place(right - x, bottom - y);
    // How far the handles of a quarter of a circle are from its ends.
    let round = (RADIUS - LINE.0) * 0.448;
    let options = StrokeOptions { line_width: 1.75 * camera.scale, line_cap: LineCap::Round, ..Default::default() };
    let mut line = PathBuilder::default().with_style(PathStyle::Stroke(options));
    line.move_to(at(LINE.0, LINE.1));
    line.line_to(at(LINE.0, RADIUS));
    line.cubic_bezier_to(at(RADIUS, LINE.0), at(LINE.0, LINE.0 + round), at(LINE.0 + round, LINE.0));
    line.line_to(at(LINE.1, LINE.0));
    if let Ok(line) = line.build() {
        window.paint_path(line, if is_pointed { theme.dim } else { theme.border_strong });
    }
}

fn paint_scroll_bar(card: &Card, look: &Look, window: &mut Window) {
    let overflow = card.overflow();
    if overflow <= 0. {
        return;
    }
    let body = card.body();
    let length = (body.h * body.h / (body.h + overflow)).max(24.);
    let y = body.y + (body.h - length) * card.scroll / overflow;
    let bar = look.camera.place_rect(Rect { x: body.right() - 7.5, y: y + 2.5, w: 5., h: length - 5. });
    let color = look.theme.text.opacity(0.18);
    window.paint_quad(quad(bar, bar.size.width / 2., color, px(0.), color, BorderStyle::Solid));
}

/// A picture of the dots: one in the middle of each square.
fn dots(color: Hsla, side: u32, tiles: u32) -> Arc<RenderImage> {
    let color = color.to_rgb();
    let step = side as f32 / tiles as f32;
    let radius = step / GRID;
    let from_dot: Vec<f32> = (0..side).map(|at| (at as f32 + 0.5) % step - step / 2.).collect();
    let image = image::RgbaImage::from_fn(side, side, |x, y| {
        let coverage = (radius + 0.5 - from_dot[x as usize].hypot(from_dot[y as usize])).clamp(0., 1.);
        // GPUI takes blue first, and mixes the color with the paper itself.
        image::Rgba([color.b, color.g, color.r, coverage].map(|part| (part * 255.).round() as u8))
    });
    Arc::new(RenderImage::new(vec![image::Frame::new(image)]))
}

/// How a passage is marked: by what is about it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Wash {
    Answer,
    /// The answer is not complete.
    Waiting,
    Note,
    Reaction,
}

pub(super) struct TextPainter<'a> {
    pub layout: &'a TextLayout,
    /// Where the text starts in the window.
    pub origin: Point<Pixels>,
    pub scale: f32,
    /// The scale the letters are drawn at. Without letters, each line is a bar.
    pub letters: Option<f32>,
    pub shifts: &'a [f32],
    /// The pictures of figures, for texts that may have some.
    pub pictures: Option<&'a Pictures>,
    pub theme: &'a Theme,
}

impl TextPainter<'_> {
    fn shift(&self, wide: Option<u32>) -> f32 {
        wide.and_then(|wide| self.shifts.get(wide as usize)).copied().unwrap_or(0.)
    }

    fn area(&self, x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        bounds(self.origin + point(px(x * self.scale), px(y * self.scale)), size(px(w * self.scale), px(h * self.scale)))
    }

    /// The lines inside `clip`.
    fn lines(&self, clip: Bounds<Pixels>) -> &[Line] {
        // Cells of a table row are beside each other, so lines are not strictly ordered by height. The margin covers that.
        const MARGIN: f32 = 300.;
        let top = f32::from(clip.top() - self.origin.y) / self.scale;
        let bottom = f32::from(clip.bottom() - self.origin.y) / self.scale;
        let lines = &self.layout.lines;
        let first = lines.partition_point(|line| line.y + line.height < top - MARGIN);
        let last = first + lines[first..].partition_point(|line| line.y < bottom + MARGIN);
        &lines[first..last]
    }

    fn is_shown(&self, y: f32, h: f32, clip: Bounds<Pixels>) -> bool {
        let top = self.origin.y + px(y * self.scale);
        top < clip.bottom() && top + px(h * self.scale) > clip.top()
    }

    /// Paints inside the box a wide line belongs to, so that it does not reach over the edge.
    fn within(&self, wide: Option<u32>, window: &mut Window, paint: impl FnOnce(&mut Window)) {
        match wide.map(|wide| &self.layout.wides[wide as usize]).filter(|wide| wide.overflow > 0.) {
            Some(wide) => window.with_content_mask(Some(ContentMask { bounds: self.area(wide.x, wide.y, wide.width, wide.height) }), paint),
            None => paint(window),
        }
    }

    pub fn paint_shapes(&self, clip: Bounds<Pixels>, window: &mut Window) {
        let theme = self.theme;
        for shape in self.layout.shapes.iter().filter(|shape| self.is_shown(shape.y, shape.h, clip)) {
            let area = self.area(shape.x - self.shift(shape.wide), shape.y, shape.w, shape.h);
            let hairline = px(self.scale.max(0.5));
            self.within(shape.wide, window, |window| {
                let shape = match shape.paint {
                    Paint::CodeBox => quad(area, px(8. * self.scale), theme.code, hairline, theme.border, BorderStyle::Solid),
                    Paint::Frame => quad(area, px(8. * self.scale), theme.card, hairline, theme.border, BorderStyle::Solid),
                    Paint::Pending => {
                        window.paint_quad(quad(area, px(8. * self.scale), theme.skeleton, hairline, theme.border, BorderStyle::Solid));
                        return self.paint_shimmer(area, window);
                    }
                    // In the dark theme, images stand on light paper.
                    Paint::Matte if !theme.is_dark => return,
                    Paint::Matte => {
                        let paper = Hsla::from(rgb(0xf4f4f1));
                        quad(area, px(6. * self.scale), paper, hairline, between(paper, theme.border, 0.6), BorderStyle::Solid)
                    }
                    Paint::Choice(_, _, result) => {
                        let color = result.map(|is_right| Hsla::from(rgb(if is_right { 0x2f9e44 } else { 0xe03131 })));
                        let paper = color.map_or(theme.card, |color| between(theme.card, color, if result == Some(true) { 0.13 } else { 0.12 }));
                        quad(area, px(7. * self.scale), paper, hairline, color.map_or(theme.border, |color| between(theme.border, color, 0.7)), BorderStyle::Solid)
                    }
                    Paint::Banner => quad(area, px(8. * self.scale), theme.bar, hairline, theme.border, BorderStyle::Solid),
                    Paint::Allow(allow) if allow.is_main() => quad(area, px(6. * self.scale), theme.card, hairline, theme.border_strong, BorderStyle::Solid),
                    Paint::Allow(_) => return,
                    Paint::Again(_) => quad(area, px(7. * self.scale), theme.card, hairline, theme.border, BorderStyle::Solid),
                    Paint::Explanation => {
                        window.paint_quad(fill(area, theme.accent.opacity(0.07)));
                        fill(Bounds { size: size(px(3. * self.scale), area.size.height), ..area }, theme.accent)
                    }
                    Paint::Wash(light, dark) => fill(area, rgb(if theme.is_dark { dark } else { light })),
                    Paint::Pill => quad(area, area.size.height / 2., theme.accent.opacity(0.07), hairline, theme.accent.opacity(0.3), BorderStyle::Solid),
                    Paint::InlineCode => quad(area, px(4. * self.scale), theme.code, px(0.), theme.code, BorderStyle::Solid),
                    Paint::QuoteBar => fill(area, theme.border_strong),
                    Paint::Rule => fill(Bounds { size: size(area.size.width, hairline), ..area }, theme.border),
                    Paint::HeadRule => fill(Bounds { size: size(area.size.width, hairline), ..area }, theme.border_strong),
                };
                window.paint_quad(shape);
            });
        }
        for placed in self.layout.figures.iter().filter(|placed| self.is_shown(placed.y - 40., placed.h + 80., clip)) {
            self.within(placed.wide, window, |window| self.paint_figure(placed, window));
        }
        for inset in self.layout.insets.iter().filter(|inset| self.is_shown(inset.y, inset.layout.height, clip)) {
            self.inset(inset).paint_shapes(clip, window);
        }
    }

    fn paint_figure(&self, placed: &Placed, window: &mut Window) {
        let figure = &self.layout.parsed.figures[placed.figure];
        let mut area = self.area(placed.x - self.shift(placed.wide), placed.y, placed.w, placed.h);
        if self.theme.is_dark && matches!(figure.kind, figure::Kind::Image { origin: figure::Origin::Text, .. }) {
            // The paper around the image.
            let edge = px(crate::text::layout::PAPER * self.scale).min(area.size.width / 4.);
            area = Bounds { origin: area.origin + point(edge, edge), size: size(area.size.width - edge * 2., area.size.height - edge * 2.) };
        }
        if let Some(pictures) = self.pictures {
            pictures.paint(placed, figure, area, self.scale, self.theme, window);
        }
    }

    /// Words that are not part of the text, such as those of a quiz.
    fn inset<'a>(&'a self, inset: &'a Inset) -> TextPainter<'a> {
        let origin = self.origin + point(px(inset.x * self.scale), px(inset.y * self.scale));
        TextPainter { layout: &inset.layout, origin, shifts: self.shifts.get(inset.wide..).unwrap_or_default(), ..*self }
    }

    /// The light that moves over a block that is still arriving.
    fn paint_shimmer(&self, area: Bounds<Pixels>, window: &mut Window) {
        const PERIOD: u128 = 1350;
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_millis() % PERIOD);
        let share = crate::motion::ease_in_out(since as f32 / PERIOD as f32);
        let light = self.theme.text.opacity(0.09);
        let clear = light.opacity(0.);
        let half = area.size.width / 2.;
        let left = area.left() + area.size.width * (share * 2. - 1.);
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            for (x, from, to) in [(left, clear, light), (left + half, light, clear)] {
                let background = linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.));
                window.paint_quad(fill(bounds(point(x, area.top()), size(half, area.size.height)), background));
            }
        });
    }

    fn parts(&self, range: &Range<usize>, clip: Bounds<Pixels>, mut paint: impl FnMut(&Line, f32, f32)) {
        for line in self.lines(clip) {
            let (start, end) = (range.start.max(line.range.start), range.end.min(line.range.end));
            if start < end && self.is_shown(line.y, line.height, clip) {
                let shift = self.shift(line.wide);
                let (from, to) = (self.layout.offset(line, start), self.layout.offset(line, end));
                paint(line, line.x + from - shift, to - from);
            }
        }
    }

    pub fn fill(&self, range: &Range<usize>, clip: Bounds<Pixels>, color: Hsla, window: &mut Window) {
        if !range.is_empty() {
            self.parts(range, clip, |line, x, w| self.within(line.wide, window, |window| window.paint_quad(fill(self.area(x, line.y, w, line.height), color))));
        }
    }

    /// The text a branch or a note is about.
    pub fn paint_highlight(&self, range: &Range<usize>, clip: Bounds<Pixels>, kind: Wash, glow: f32, window: &mut Window) {
        let theme = self.theme;
        let is_note = matches!(kind, Wash::Note | Wash::Reaction);
        let (wash, line) = if is_note { (theme.note_highlight, theme.note_line) } else { (theme.highlight, theme.mark_line) };
        let (strong_wash, strong_line) = if is_note { (wash.opacity(1.9), theme.note_ink) } else { (theme.highlight_strong, theme.accent) };
        let (wash, line_color) = (between(wash, strong_wash, glow), between(line, strong_line, glow));
        self.parts(range, clip, |line, x, w| {
            let size = self.layout.spans[line.spans.clone()].iter().filter(|span| !span.is_emoji).map(|span| span.size).fold(0., f32::max);
            let baseline = self.layout.spans[line.spans.clone()].first().map_or(line.height, |span| span.baseline);
            let (top, bottom) = (line.y + baseline - size, line.y + baseline + size * 0.34);
            self.within(line.wide, window, |window| {
                window.paint_quad(quad(self.area(x - 1., top, w + 2., bottom - top), px(2. * self.scale), wash, px(0.), wash, BorderStyle::Solid));
                match kind {
                    Wash::Reaction => {}
                    Wash::Waiting => {
                        for dot in 0..((w + 2.) / 4.).ceil() as usize {
                            window.paint_quad(fill(self.area(x - 1. + dot as f32 * 4., bottom, 2., 2.), line_color).corner_radii(px(self.scale)));
                        }
                    }
                    Wash::Note | Wash::Answer => window.paint_quad(fill(self.area(x - 1., bottom, w + 2., 2.), line_color)),
                }
            });
        });
    }

    fn color(&self, span: &Span) -> Hsla {
        self.theme.ink(span.ink)
    }

    pub fn paint(&self, clip: Bounds<Pixels>, window: &mut Window) {
        for line in self.lines(clip).iter().filter(|line| self.is_shown(line.y, line.height, clip)) {
            self.within(line.wide, window, |window| self.paint_line(line, window));
        }
        for inset in self.layout.insets.iter().filter(|inset| self.is_shown(inset.y, inset.layout.height, clip)) {
            self.inset(inset).paint(clip, window);
        }
        for mark in self.layout.marks.iter().filter(|mark| self.is_shown(mark.y, 30., clip)) {
            match &mark.kind {
                MarkKind::Dot { radius, depth } => {
                    let area = self.area(mark.x - radius, mark.y - radius, radius * 2., radius * 2.);
                    let (corner, ink, line) = match depth {
                        1 => (area.size.width / 2., self.theme.faint, 0.),
                        2 => (area.size.width / 2., self.theme.faint.opacity(0.), self.scale),
                        _ => (px(0.), self.theme.faint, 0.),
                    };
                    window.paint_quad(quad(area, corner, ink, px(line), self.theme.faint, BorderStyle::Solid));
                }
                MarkKind::Box { is_checked, size } => {
                    let area = self.area(mark.x, mark.y, *size, *size);
                    let paper = if *is_checked { self.theme.accent } else { self.theme.card };
                    window.paint_quad(quad(area, px(2.5 * self.scale), paper, px(self.scale.max(0.5)), self.theme.border_strong, BorderStyle::Solid));
                }
                MarkKind::Number { spans, .. } if self.letters.is_some() => self.paint_spans(spans.clone(), mark.x, mark.y, window),
                MarkKind::Number { .. } => {}
            }
        }
    }

    fn paint_line(&self, line: &Line, window: &mut Window) {
        let x = line.x - self.shift(line.wide);
        let spans = &self.layout.spans[line.spans.clone()];
        if self.letters.is_none() {
            // One bar for each line, about as dark as its letters look from far away.
            if let Some(span) = spans.first() {
                let area = self.area(x, line.y + span.baseline - span.size * 0.5, line.width, span.size * 0.55);
                window.paint_quad(fill(area, self.color(span).opacity(0.34)));
            }
            return;
        }
        self.paint_spans(line.spans.clone(), x, line.y, window);
        for span in spans.iter().filter(|span| span.is_link || span.is_struck) {
            let glyphs = &self.layout.glyphs[span.glyphs.0 as usize..span.glyphs.1 as usize];
            let from = glyphs.first().map_or(0., |glyph| glyph.x);
            let to = if span.glyphs.1 as usize >= line.glyphs.end { line.width } else { self.layout.glyphs[span.glyphs.1 as usize].x };
            let y = line.y + span.baseline + if span.is_struck { -span.size * 0.28 } else { span.size * 0.18 };
            let color = if span.is_struck { self.color(span) } else { self.color(span).opacity(0.42) };
            let area = self.area(x + from, y, to - from, 1.);
            window.paint_quad(fill(Bounds { size: size(area.size.width, px(self.scale.max(0.5))), ..area }, color));
        }
    }

    fn paint_spans(&self, spans: Range<usize>, x: f32, y: f32, window: &mut Window) {
        let Some(scale) = self.letters else { return };
        let pixels = window.scale_factor();
        for span in &self.layout.spans[spans] {
            let color = self.color(span);
            let size = px(span.size * scale);
            let origin = self.origin + point(px(x * self.scale), px((y + span.baseline) * self.scale));
            for glyph in &self.layout.glyphs[span.glyphs.0 as usize..span.glyphs.1 as usize] {
                let at = point(px(letters::place(f32::from(origin.x) + glyph.x * self.scale, pixels)), origin.y);
                // A letter that cannot be drawn leaves a gap, as in every text view.
                let _ = if span.is_emoji { window.paint_emoji(at, span.font, glyph.id, size) } else { window.paint_glyph(at, span.font, glyph.id, size, color) };
            }
        }
    }
}
