//! Paints the canvas and turns the mouse and the trackpad into changes.

use crate::{
    card::{Button, Card, HEADER, Part, Rect, TEXT_INSET},
    document::string,
    editor::unit_at,
    icons,
    markdown::{Face, Look, Rich},
    mindmap::{Drag, MindMap, STILL_AFTER},
    settings::{self, Settings},
    text::{PaintStyle, TextLayout},
    theme::Theme,
};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, BoxShadow, ContentMask, Context, Corners, CursorStyle, Element, ElementId, Entity,
    GlobalElementId, Hitbox, HitboxBehavior, Hsla, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, PathBuilder, PinchEvent, Pixels, Point, ScrollDelta, ScrollEvent, Style, TouchPhase, TransformationMatrix,
    Window, bounds, fill, point, px, quad, relative, size,
};
use std::{ops::Range, sync::Arc, time::Instant};

pub struct Board(pub Entity<MindMap>);

/// What to paint for one visible card, prepared before painting.
struct Shown {
    card: usize,
    place: Bounds<Pixels>,
    layout: Option<Arc<TextLayout>>,
    title: TextLayout,
    editor: Option<AnyElement>,
}

pub struct Prepared {
    hitbox: Hitbox,
    shown: Vec<Shown>,
}

pub fn icon(name: &'static str, place: Bounds<Pixels>, color: Hsla, window: &mut Window, cx: &App) {
    // The icons are part of the app, so the only failure is a full texture, which leaves a gap for one frame.
    let _ = window.paint_svg(place, name.into(), icons::bytes(name), TransformationMatrix::unit(), color, cx);
}

/// A single line that ends in … when it does not fit.
pub fn one_line(text: &str, look: Look, width: f32, window: &Window) -> TextLayout {
    let lay_out = |text: &str| TextLayout::new(Arc::new(Rich::plain(text, look.clone(), 0.)), f32::MAX / 4., 1., window.text_system());
    let layout = lay_out(text);
    if layout.lines.first().is_none_or(|line| line.width <= width) {
        return layout;
    }
    let end = layout.index_at(width - 12., 0.);
    lay_out(&format!("{}…", text[..end].trim_end()))
}

impl Element for Board {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        Some("board".into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size = size(relative(1.).into(), relative(1.).into());
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let hitbox = window.insert_hitbox(area, HitboxBehavior::Normal);
        let reading_size = cx.global::<Settings>().number("readingSize") as f32 / 100.;
        let mut shown = self.0.update(cx, |map, cx| {
            map.area = area;
            let view = map.view;
            let visible = Rect::new(view.x, view.y, f32::from(area.size.width) / view.scale, f32::from(area.size.height) / view.scale).grown(20.);
            let places: Vec<_> = map.cards.iter().map(|card| (!card.hidden && card.frame.intersects(&visible)).then(|| map.window_bounds(&card.frame))).collect();
            // Links start at the height of a passage, which is only known once the text has lines.
            for i in 0..map.links.len() {
                let (from, to) = map.links[i];
                if places[to].is_some() && !map.cards[from].passages.is_empty() && !map.cards[from].has_layout() {
                    map.cards[from].layout(reading_size, window.text_system());
                }
            }
            let mut shown = vec![];
            for (i, place) in places.into_iter().enumerate() {
                let Some(place) = place else { continue };
                let card = &mut map.cards[i];
                let layout = (card.editor.is_none() && !card.is_collapsed()).then(|| card.layout(reading_size, window.text_system()));
                if layout.is_some() {
                    card.scroll_by(0.); // Stays inside a text that became shorter.
                }
                let title = one_line(&card.name, Look { bold: true, ..Look::plain(Face::Ui, 13.) }, card.title_width() - 4., window);
                let editor = card.editor.clone().filter(|_| !card.is_collapsed()).map(|editor| {
                    editor.update(cx, |editor, _| (editor.zoom, editor.raster_zoom) = (view.scale, map.raster_scale));
                    editor.into_any_element()
                });
                shown.push(Shown { card: i, place, layout, title, editor });
            }
            shown
        });
        for card in &mut shown {
            let Some(editor) = &mut card.editor else { continue };
            let map = self.0.read(cx);
            let text = map.cards[card.card].text_place();
            let scale = map.view.scale;
            let origin = card.place.origin + point(px(text.x * scale), px(text.y * scale));
            let space = size(px(text.w * scale), px(text.h * scale)).map(AvailableSpace::Definite);
            window.with_content_mask(Some(ContentMask { bounds: area }), |window| editor.prepaint_as_root(origin, space, window, cx));
        }
        Prepared { hitbox, shown }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        area: Bounds<Pixels>,
        _: &mut (),
        prepared: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = cx.global::<settings::Look>().theme.clone();
        window.with_content_mask(Some(ContentMask { bounds: area }), |window| {
            window.paint_layer(|window| self.0.read(cx).paint_dots(area, &theme, window));
            window.paint_layer(|window| self.0.read(cx).paint_links(area, &theme, window));
            for shown in &mut prepared.shown {
                window.paint_layer(|window| self.0.update(cx, |map, cx| map.paint_card(shown, &theme, window, cx)));
                if let Some(editor) = &mut shown.editor {
                    editor.paint(window, cx);
                }
            }
        });
        if prepared.hitbox.is_hovered(window) || !matches!(self.0.read(cx).drag, Drag::None) {
            let cursor = self.0.read(cx).cursor(window.mouse_position());
            window.set_cursor_style(cursor, &prepared.hitbox);
        }
        self.listen(prepared.hitbox.clone(), window);
    }
}

impl Board {
    fn listen(&self, hitbox: Hitbox, window: &mut Window) {
        let (map, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !area.is_hovered(window) {
                return;
            }
            if event.button == MouseButton::Right && phase.bubble() {
                map.update(cx, |map, cx| {
                    let (x, y) = map.to_canvas(event.position);
                    if let Some((i, Part::Button(Button::Collapse))) = map.hit(x, y) {
                        let id = map.cards[i].id.clone();
                        map.toggle_branch(&id, window, cx);
                    }
                });
            }
            if event.button != MouseButton::Left {
                return;
            }
            map.update(cx, |map, cx| {
                if phase.capture() {
                    map.focus_edited_card(event.position, window, cx);
                } else {
                    map.mouse_down(event, window, cx);
                }
            });
        });
        let (map, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let is_over = area.is_hovered(window);
                map.update(cx, |map, cx| map.mouse_moved(event, is_over, window, cx));
            }
        });
        let map = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase.bubble() && event.button == MouseButton::Left {
                map.update(cx, |map, cx| map.mouse_up(event, window, cx));
            }
        });
        let (map, area) = (self.0.clone(), hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && area.should_handle_scroll(window) {
                map.update(cx, |map, cx| map.scrolled(event, window, cx));
            }
        });
        let map = self.0.clone();
        window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
            if phase.bubble() && hitbox.is_hovered(window) {
                map.update(cx, |map, cx| map.zoom(1. + event.delta, event.position, window, cx));
            }
        });
    }
}

// MARK: Painting

impl MindMap {
    fn paint_dots(&self, area: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
        let scale = self.view.scale;
        let spacing = if scale < 0.6 { 72. } else { 24. };
        let (left, top) = ((self.view.x / spacing).floor() * spacing, (self.view.y / spacing).floor() * spacing);
        let (columns, rows) = (f32::from(area.size.width) / scale / spacing, f32::from(area.size.height) / scale / spacing);
        let dot = quad(Bounds::default(), px(0.8), theme.rule, px(0.), theme.rule, gpui::BorderStyle::Solid);
        for row in 0..=rows as usize + 1 {
            for column in 0..=columns as usize + 1 {
                let origin = self.window_point(left + column as f32 * spacing, top + row as f32 * spacing);
                let mut dot = dot.clone();
                dot.bounds = bounds(origin, size(px(1.6), px(1.6)));
                window.paint_quad(dot);
            }
        }
    }

    /// The two ends of a link on the canvas, and whether it starts at a passage.
    pub fn ends(&self, link: usize) -> ((f32, f32), (f32, f32), bool) {
        let (a, b) = (&self.cards[self.links[link].0], &self.cards[self.links[link].1]);
        let mut start = a.frame.center();
        let passage = string(&self.edges[link], "mindMapSelection").and_then(|quote| a.passage_height(quote));
        if let Some(y) = passage {
            start = (a.frame.right() - 2., y.clamp(a.frame.y + 45., (a.frame.bottom() - 10.).max(a.frame.y + 45.)));
        }
        let x = if b.frame.x > a.frame.right() { b.frame.x + 2. } else { b.frame.center().0 };
        (start, (x, b.frame.center().1), passage.is_some())
    }

    fn paint_links(&self, area: Bounds<Pixels>, theme: &Theme, window: &mut Window) {
        let scale = self.view.scale;
        for i in 0..self.links.len() {
            let (from, to) = self.links[i];
            if self.cards[from].hidden || self.cards[to].hidden {
                continue;
            }
            let (start, end, at_passage) = self.ends(i);
            let (a, b) = (self.window_point(start.0, start.1), self.window_point(end.0, end.1));
            if !Bounds::from_corners(a.min(&b), a.max(&b)).dilate(px(4.)).intersects(&area) {
                continue;
            }
            let is_selected = self.selected_link == Some(i);
            let mut path = PathBuilder::stroke(px((if is_selected { 3. } else { 1.5 } * scale).max(0.5)));
            let middle = (a.x + b.x) / 2.;
            path.move_to(a);
            path.cubic_bezier_to(b, point(middle, a.y), point(middle, b.y));
            if let Ok(path) = path.build() {
                window.paint_path(path, if is_selected { theme.focus } else { theme.stone.opacity(0.43) });
            }
            if at_passage {
                let r = 3. * scale;
                let mark = bounds(a - point(px(r), px(r)), size(px(2. * r), px(2. * r)));
                window.paint_quad(quad(mark, px(r), theme.blue, px(0.), theme.blue, gpui::BorderStyle::Solid));
            }
        }
    }

    /// The link under a point of the canvas. The clickable area is wider than the line.
    fn link_at(&self, x: f32, y: f32) -> Option<usize> {
        let reach = 6. / self.view.scale;
        (0..self.links.len()).rfind(|&i| {
            let (from, to) = self.links[i];
            let (a, b, _) = self.ends(i);
            let middle = (a.0 + b.0) / 2.;
            let near = |x0: f32, y0: f32, x1: f32, y1: f32| {
                let (dx, dy) = (x1 - x0, y1 - y0);
                let t = (((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0., 1.);
                (x0 + t * dx - x).hypot(y0 + t * dy - y) <= reach
            };
            let on_curve = |t: f32| {
                let u = 1. - t;
                let mix = |p0: f32, p1: f32, p2: f32, p3: f32| u * u * u * p0 + 3. * u * u * t * p1 + 3. * u * t * t * p2 + t * t * t * p3;
                (mix(a.0, middle, middle, b.0), mix(a.1, a.1, b.1, b.1))
            };
            !self.cards[from].hidden
                && !self.cards[to].hidden
                && (0..32).any(|step| {
                    let ((x0, y0), (x1, y1)) = (on_curve(step as f32 / 32.), on_curve((step + 1) as f32 / 32.));
                    near(x0, y0, x1, y1)
                })
        })
    }

    fn paint_card(&mut self, shown: &Shown, theme: &Theme, window: &mut Window, cx: &mut Context<Self>) {
        let (scale, raster_zoom) = (self.view.scale, self.raster_scale);
        let is_focused = self.focused.as_ref() == Some(&self.cards[shown.card].id);
        let is_pending = self.pending.as_ref() == Some(&self.cards[shown.card].id);
        let pressed = match &self.drag {
            Drag::Button { card, button, inside: true } if *card == self.cards[shown.card].id => Some(*button),
            _ => None,
        };
        let card = &mut self.cards[shown.card];
        let place = |area: Rect| {
            let origin = shown.place.origin + point(px(area.x * scale), px(area.y * scale));
            bounds(origin, size(px(area.w * scale), px(area.h * scale)))
        };
        let radius = px(11. * scale);
        if !card.is_group() {
            let shadow = BoxShadow {
                color: theme.shadow,
                offset: point(px(0.), px(3. * scale)),
                blur_radius: px(10. * scale),
                spread_radius: px(0.),
                inset: false,
            };
            window.paint_drop_shadows(shown.place, Corners::all(radius), &[shadow]);
        }
        let paper = if card.is_group() { theme.blue.opacity(0.06) } else { theme.paper };
        let (width, border) = match (is_pending, is_focused) {
            (true, _) => (2., theme.blue),
            (_, true) => (2., theme.focus),
            _ => (1., theme.rule),
        };
        window.paint_quad(quad(shown.place, radius, paper, px((width * scale).max(0.5)), border, gpui::BorderStyle::Solid));
        if !card.is_collapsed() {
            window.paint_quad(fill(place(Rect::new(1., 37., card.frame.w - 2., 1.)), theme.rule));
        }

        let style = |selection: Range<usize>| PaintStyle { zoom: scale, raster_zoom, theme, selection, passages: &[] };
        shown.title.paint(place(Rect::new(32., 10., 0., 0.)).origin, shown.place, style(0..0), window);
        for button in card.buttons() {
            let area = card.button_place(button);
            if pressed == Some(button) {
                let highlight = place(Rect::new(area.x + 2., area.y + 3., area.w - 4., area.h - 6.));
                window.paint_quad(quad(highlight, px(6. * scale), theme.stone.opacity(0.18), px(0.), theme.stone, gpui::BorderStyle::Solid));
            }
            let is_editing = card.editor.is_some();
            let (name, tint) = match button {
                Button::Port => ("port", theme.blue),
                Button::Expand => ("expand", theme.stone),
                Button::Collapse => (if card.is_collapsed() { "plus" } else { "minus" }, theme.stone),
                Button::Edit if is_editing => ("done", theme.blue),
                Button::Edit => ("edit", theme.stone.opacity(if card.is_generating() { 0.4 } else { 1. })),
                Button::Ask if card.is_generating() => ("stop", theme.stone),
                Button::Ask => ("ask", theme.stone),
                Button::Retry => ("retry", theme.blue),
            };
            let (x, y) = (area.x + area.w / 2., area.y + area.h / 2.);
            icon(name, place(Rect::new(x - 8.5, y - 8.5, 17., 17.)), tint, window, cx);
        }

        if !card.is_collapsed() {
            icon("grip", place(Rect::new(card.frame.w - 17., card.frame.h - 17., 17., 17.)), theme.stone.opacity(0.5), window, cx);
        }

        let Some(layout) = &shown.layout else { return };
        let text = card.text_place();
        let clip = place(text).intersect(&window.content_mask().bounds);
        let origin = place(Rect::new(text.x + TEXT_INSET.0, text.y + TEXT_INSET.1 - card.scroll, 0., 0.)).origin;
        let selection = card.selection.clone();
        let opacity = card.scroll_bar_opacity();
        let (scroll, overflow) = (card.scroll, card.overflow());
        let passages = card.passage_ranges();
        window.with_content_mask(Some(ContentMask { bounds: clip }), |window| {
            layout.paint(origin, clip, PaintStyle { passages, ..style(selection) }, window);
        });
        if opacity > 0. && overflow > 0. {
            window.paint_quad(scroll_bar(place(text), scroll, overflow, text.h, scale, theme.stone.opacity(0.55 * opacity)));
        }
    }
}

/// The bar that shows how far a text is scrolled.
pub fn scroll_bar(area: Bounds<Pixels>, scroll: f32, overflow: f32, height: f32, scale: f32, color: Hsla) -> gpui::PaintQuad {
    let track = height - 6.;
    let length = (track * height / (height + overflow)).max(24.);
    let top = 3. + (track - length) * scroll / overflow;
    let origin = point(area.right() - px(9. * scale), area.top() + px(top * scale));
    quad(bounds(origin, size(px(6. * scale), px(length * scale))), px(3. * scale), color, px(0.), color, gpui::BorderStyle::Solid)
}

impl Card {
    /// Where a linked passage is on the canvas, as far as the text has been laid out.
    fn passage_height(&self, quote: &str) -> Option<f32> {
        let middle = self.passage_middle(quote)?;
        Some(self.frame.y + self.text_place().y + TEXT_INSET.1 + middle - self.scroll)
    }

    /// Turns a point of the canvas into a point of the text.
    pub fn text_point(&self, x: f32, y: f32) -> (f32, f32) {
        let text = self.text_place();
        (x - self.frame.x - text.x - TEXT_INSET.0, y - self.frame.y - text.y - TEXT_INSET.1 + self.scroll)
    }
}

// MARK: Mouse and trackpad

impl MindMap {
    /// The topmost card at a point of the canvas and the part of it that is there.
    pub fn hit(&self, x: f32, y: f32) -> Option<(usize, Part)> {
        self.cards.iter().enumerate().rev().find_map(|(i, card)| Some((i, card.part_at(x, y)?)))
    }

    fn cursor(&self, position: Point<Pixels>) -> CursorStyle {
        let (x, y) = self.to_canvas(position);
        match (&self.drag, self.hit(x, y)) {
            (Drag::Select { .. }, _) => CursorStyle::IBeam,
            (Drag::None, Some((i, Part::Text))) if self.cards[i].editor.is_none() && !self.cards[i].is_generating() => {
                let card = &self.cards[i];
                let (x, y) = card.text_point(x, y);
                let link = card.laid_out().and_then(|layout| layout.link_at(x, y));
                if link.is_some() { CursorStyle::PointingHand } else { CursorStyle::IBeam }
            }
            (Drag::None, Some((_, Part::Corner))) | (Drag::Resize { .. }, _) => CursorStyle::ResizeUpLeftDownRight,
            _ => CursorStyle::Arrow,
        }
    }

    /// The text field of a card handles its own clicks, but the click still selects the card.
    fn focus_edited_card(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.to_canvas(position);
        if let Some((i, Part::Text)) = self.hit(x, y)
            && self.cards[i].editor.is_some()
            && self.focused.as_ref() != Some(&self.cards[i].id)
        {
            self.focus_card(Some(self.cards[i].id.clone()), false, window, cx);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (x, y) = self.to_canvas(event.position);
        self.pointer = event.position;
        self.hover = None;
        window.prevent_default();
        window.focus(&self.focus, cx);
        let Some((i, part)) = self.hit(x, y) else {
            self.focus_card(None, false, window, cx);
            self.pending = None;
            self.selected_link = self.link_at(x, y);
            if event.click_count == 2 && self.selected_link.is_none() {
                self.add(x, y, "text", window, cx);
            } else {
                self.drag = Drag::Pan;
            }
            return cx.notify();
        };
        let id = self.cards[i].id.clone();
        match part {
            Part::Button(Button::Edit) if self.cards[i].is_generating() => {}
            Part::Button(button) => self.drag = Drag::Button { card: id, button, inside: true },
            Part::Text if !self.cards[i].is_text() => self.edit(&id, window, cx),
            Part::Text if !self.cards[i].is_generating() => {
                self.focus_card(Some(id.clone()), false, window, cx);
                let card = &mut self.cards[i];
                let (x, y) = card.text_point(x, y);
                let Some(layout) = card.laid_out() else { return };
                let index = layout.index_at(x, y);
                let anchor = if event.modifiers.shift && !card.selection.is_empty() {
                    card.selection.start..card.selection.start
                } else {
                    unit_at(&layout.rich.text, index, event.click_count)
                };
                self.drag = Drag::Select { card: id, anchor, clicks: event.click_count };
                self.select_to(index);
            }
            Part::Corner => {
                self.record(cx);
                self.focus_card(Some(id.clone()), false, window, cx);
                let size = (self.cards[i].frame.w, self.cards[i].frame.h);
                self.drag = Drag::Resize { card: id, size, from: event.position };
            }
            Part::Handle if event.click_count == 2 && y < self.cards[i].frame.y + HEADER => self.open_document(&id, window, cx),
            _ => {
                let mut moving = vec![id.clone()];
                if self.cards[i].is_group() {
                    let area = self.cards[i].frame;
                    moving.extend(self.cards.iter().enumerate().filter(|(j, card)| *j != i && area.encloses(&card.frame)).map(|(_, card)| card.id.clone()));
                }
                self.navigate(Some(id), window, cx);
                self.drag = Drag::Cards(moving);
            }
        }
        cx.notify();
    }

    /// Extends the selection of the current drag to a character.
    pub fn select_to(&mut self, index: usize) {
        let Drag::Select { card, anchor, clicks } = &self.drag else { return };
        let (anchor, clicks) = (anchor.clone(), *clicks);
        let Some(i) = self.position(&card.clone()) else { return };
        let rich = self.cards[i].rich();
        let unit = unit_at(&rich.text, index.min(rich.text.len()), clicks);
        self.cards[i].selection = anchor.start.min(unit.start)..anchor.end.max(unit.end);
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, is_over: bool, window: &mut Window, cx: &mut Context<Self>) {
        let delta = event.position - std::mem::replace(&mut self.pointer, event.position);
        let (x, y) = self.to_canvas(event.position);
        if !event.dragging() && !matches!(self.drag, Drag::None) {
            self.drag = Drag::None; // The button was released outside the window.
            self.record_soon(cx);
        }
        let hit = is_over.then(|| self.hit(x, y)).flatten();
        let over = hit.and_then(|(i, part)| match part {
            Part::Button(button) => Some((self.cards[i].id.clone(), button)),
            _ => None,
        });
        match &mut self.drag {
            Drag::None => {
                self.hover(over, cx);
                if is_over {
                    let cursor = self.cursor(event.position);
                    if std::mem::replace(&mut self.shown_cursor, cursor) != cursor {
                        cx.notify();
                    }
                }
            }
            Drag::Pan => self.pan(delta.x.into(), delta.y.into(), window, cx),
            Drag::Cards(ids) => {
                let ids = ids.clone();
                self.move_cards(&ids, delta.x.into(), delta.y.into(), window, cx);
            }
            Drag::Resize { card, size, from } => {
                let (id, (w, h), moved) = (card.clone(), *size, event.position - *from);
                let scale = self.view.scale;
                if let Some(card) = self.card_mut(&id) {
                    card.resize(w + f32::from(moved.x) / scale, h + f32::from(moved.y) / scale);
                    cx.notify();
                }
            }
            Drag::Divider => {}
            Drag::Button { card, button, inside } => {
                let now = over.as_ref() == Some(&(card.clone(), *button));
                if std::mem::replace(inside, now) != now {
                    cx.notify();
                }
            }
            Drag::Select { card, .. } if self.reading.is_none() => {
                let id = card.clone();
                let Some(card) = self.card_mut(&id) else { return };
                let (x, y) = card.text_point(x, y);
                // Dragging past the edge scrolls towards the pointer.
                let height = card.text_place().h - 2. * TEXT_INSET.1;
                let beyond = (y - card.scroll).min(0.) + (y - card.scroll - height).max(0.);
                card.scroll_by(beyond * 0.2);
                if let Some(index) = card.laid_out().map(|layout| layout.index_at(x, y)) {
                    self.select_to(index);
                }
                cx.notify();
            }
            Drag::Select { .. } => {}
        }
    }

    pub fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::None | Drag::Pan | Drag::Divider => {}
            Drag::Resize { .. } => self.changed(window, cx),
            Drag::Cards(_) => self.record_soon(cx),
            Drag::Button { card, button, inside } => {
                if inside {
                    self.press(&card, button, window, cx);
                }
            }
            Drag::Select { card: id, .. } => {
                let Some(card) = self.card(&id) else { return };
                if !card.selection.is_empty() {
                    if card.is_text() && !card.is_generating() {
                        self.show_question(&id, false, window, cx);
                    }
                } else {
                    let (x, y) = self.to_canvas(event.position);
                    let link = match &self.reading {
                        Some(reading) => reading.link_at(event.position),
                        None => {
                            let (x, y) = card.text_point(x, y);
                            card.laid_out().and_then(|layout| layout.link_at(x, y)).map(str::to_string)
                        }
                    };
                    if let Some(link) = link {
                        cx.open_url(&link);
                    }
                }
            }
        }
        cx.notify();
    }

    fn scrolled(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_precise = event.delta.precise();
        // AppKit moves ten points for each line of a wheel.
        let delta = match event.delta {
            ScrollDelta::Pixels(delta) => delta,
            ScrollDelta::Lines(lines) => lines.map(|n| px(n * 10.)),
        };
        if event.modifiers.platform {
            let steps = match event.delta {
                ScrollDelta::Pixels(delta) => f32::from(delta.y) * 0.006,
                ScrollDelta::Lines(lines) => lines.y * 0.1,
            };
            return self.zoom(steps.exp(), event.position, window, cx);
        }
        let paused = self.gesture.last.is_none_or(|last| last.elapsed() >= STILL_AFTER);
        self.gesture.last = Some(Instant::now());
        let is_new = match event.touch_phase {
            TouchPhase::Started => {
                (self.gesture.is_touching, self.gesture.is_trackpad) = (true, is_precise);
                true
            }
            // While fingers rest on the trackpad a pause does not end the gesture. A wheel has no gestures, so a pause does.
            TouchPhase::Moved if !self.gesture.is_touching && paused => {
                self.gesture.is_trackpad = false;
                true
            }
            TouchPhase::Moved => false,
            TouchPhase::Ended | TouchPhase::Cancelled => {
                self.gesture.is_touching = false;
                false
            }
        };
        if is_new {
            let (x, y) = self.to_canvas(event.position);
            let over = self.hit(x, y).filter(|(_, part)| *part == Part::Text).map(|(i, _)| self.cards[i].id.clone());
            self.gesture.card = over.filter(|id| self.focused.as_ref() == Some(id) && self.has_more_text(id, cx));
        }
        if let Some(id) = self.gesture.card.clone() {
            return self.scroll_card(&id, -f32::from(delta.y), cx);
        }
        if delta.x == px(0.) && delta.y == px(0.) {
            return; // Fingers that rest or lift send events without movement.
        }
        let speed = if self.gesture.is_trackpad { cx.global::<Settings>().number("trackpadPanSpeed") as f32 / 100. } else { 1. };
        self.pan(f32::from(delta.x) * speed, f32::from(delta.y) * speed, window, cx);
    }
}
