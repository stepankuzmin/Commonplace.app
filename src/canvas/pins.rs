//! Pinned windows: cards that stay in their place in the window of the app while the canvas view moves below them.

use super::{
    BUTTONS, CanvasView,
    camera::{Camera, MAX_SCALE, MIN_SCALE},
    card::Card,
    letters::letter_scale,
    paint::Look,
    tail::TailPainter,
};
use crate::{
    book::{Document, SMALLEST, Update},
    theme::{MEDIUM, Theme},
};
use gpui::{
    App, Bounds, Context, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton, MouseDownEvent, PinchEvent, Pixels, ScrollEvent, Style,
    Window, WindowTextSystem, point, px, quad, relative, size,
};
use serde_json::json;

/// This much of a window can always be seen and grabbed.
const GRIP: f32 = 44.;

/// The window of a pinned card. It has its own place, size and text size, and the card in the canvas view keeps its own.
pub struct Pin {
    pub camera: Camera,
    pub card: Card,
    /// Whether the text has another size than in the canvas view.
    has_text_size: bool,
}

impl Pin {
    /// Reads the window from the canvas, and makes it for a card that is laid out.
    pub fn read(document: &Document, card: &Card, system: &WindowTextSystem) -> Option<Pin> {
        let pin = &document.extension("canvas")["pin"];
        let number = |name: &str| pin[name].as_f64().map(|n| n as f32);
        let camera = Camera { x: number("x")?, y: number("y")?, scale: number("scale").filter(|scale| (MIN_SCALE..=MAX_SCALE).contains(scale))? };
        if document.is_docked() {
            return None;
        }
        let w = number("w").filter(|w| *w >= SMALLEST.0).unwrap_or(card.w.max(SMALLEST.0));
        let h = number("h").filter(|h| *h >= SMALLEST.1).unwrap_or(card.height().max(SMALLEST.1));
        let own_size = pin["fontScale"].as_f64();
        let mut window = Card::sized(document, card.parsed.clone(), (w, h), own_size.unwrap_or(document.font_scale), system);
        (window.x, window.y, window.is_window, window.is_root, window.is_pdf) = (0., 0., true, card.is_root, card.is_pdf);
        (window.tail, window.asking) = (card.tail.clone(), card.asking);
        window.tail.fit(w, system);
        window.set_title(&document.title, system);
        window.sizes = card.sizes.clone();
        Some(Pin { camera, card: window, has_text_size: own_size.is_some() })
    }

    fn value(&self) -> serde_json::Value {
        let mut value = json!({ "x": self.camera.x, "y": self.camera.y, "scale": self.camera.scale, "w": self.card.w, "h": self.card.max_h });
        if self.has_text_size {
            value["fontScale"] = self.card.text_scale.into();
        }
        value
    }
}

impl CanvasView {
    /// Pins a card where it is on the screen, or puts it back in the canvas view.
    pub(super) fn set_pinned(&mut self, card: usize, is_pinned: bool, window: &Window, cx: &mut Context<Self>) {
        if self.cards[card].is_docked || self.cards[card].pin.is_some() == is_pinned {
            return;
        }
        let shown = &mut self.cards[card];
        if is_pinned {
            let (at, h) = (self.camera.place(shown.x, shown.y), shown.height().max(SMALLEST.1));
            let pin = json!({ "x": f32::from(at.x), "y": f32::from(at.y), "scale": self.camera.scale, "w": shown.w, "h": h });
            self.write_pin(card, Some(pin));
            let system = window.text_system().clone();
            let Some(document) = self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id)) else { return };
            let shown = &mut self.cards[card];
            shown.pin = Pin::read(document, shown, &system).map(Box::new);
            let scroll = shown.scroll;
            shown.live_mut().scroll_by(scroll);
            self.pins.push(card);
        } else {
            let pin = shown.pin.take().expect("it is pinned");
            // The text stays where the person has read to.
            shown.scroll = if pin.card.scroll > 0. { shown.layout.height_of(pin.card.layout.place_at(pin.card.scroll)) } else { 0. };
            shown.scroll_by(0.);
            self.pins.retain(|other| *other != card);
            self.write_pin(card, None);
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Changes where the canvas says that a card is pinned, and keeps everything else that is known about the card.
    fn write_pin(&mut self, card: usize, pin: Option<serde_json::Value>) {
        let (Some(canvas), id) = (&mut self.canvas, &self.cards[card].id) else { return };
        let mut view = canvas.document(id).and_then(|document| document.extension("canvas").as_object().cloned()).unwrap_or_default();
        match pin {
            Some(pin) => drop(view.insert("pin".into(), pin)),
            None => drop(view.shift_remove("pin")),
        }
        canvas.set_extension(id, "canvas", view.into());
    }

    /// Writes where a window was moved to or how large it is now into the canvas.
    pub(super) fn keep_window(&mut self, card: usize, cx: &mut Context<Self>) {
        if let Some(pin) = &self.cards[card].pin {
            let value = pin.value();
            self.write_pin(card, Some(value));
            self.save_soon(false, cx);
        }
    }

    pub(super) fn move_window(&mut self, card: usize, x: f32, y: f32) {
        let (w, h) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        if let Some(pin) = &mut self.cards[card].pin {
            let shown = pin.card.w * pin.camera.scale;
            (pin.camera.x, pin.camera.y) = (x.min((w - GRIP).max(0.)).max(GRIP - shown), y.min((h - GRIP).max(0.)).max(0.));
        }
    }

    /// The size of the text in a pinned window belongs to the window. The document keeps its own.
    pub(super) fn set_window_text_size(&mut self, card: usize, scale: f64, cx: &mut Context<Self>) {
        let Some(pin) = &mut self.cards[card].pin else { return };
        pin.card.text_scale = scale;
        pin.has_text_size = true;
        let id = pin.card.id.clone();
        self.lay_out_soon(&id, cx);
        self.keep_window(card, cx);
        cx.notify();
    }

    /// Goes to the place of a pinned card in the canvas view. Cards above it in the tree are expanded.
    pub(super) fn show_origin(&mut self, card: usize, is_instant: bool, cx: &mut Context<Self>) {
        let mut above = self.parents[card];
        while let Some(parent) = above {
            if self.cards[parent].is_collapsed {
                self.cards[parent].change(|card| card.is_collapsed = false);
                if let Some(canvas) = &mut self.canvas {
                    canvas.update(&self.cards[parent].id, Update { collapsed: Some(false), ..Default::default() });
                }
                self.save_soon(false, cx);
            }
            above = self.parents[parent];
        }
        self.dive_to(card, is_instant, cx);
    }

    /// Covers the card in the canvas view and says where it is.
    pub(super) fn paint_origin(&self, card: &Card, theme: &Theme, window: &mut Window, cx: &mut App) {
        let scale = self.camera.scale;
        let frame = self.place_rect(card.frame());
        window.paint_quad(quad(frame, px(10. * scale), theme.card.opacity(0.76), px(0.), theme.border, Default::default()));
        if scale < BUTTONS {
            return;
        }
        let (w, h) = (150. * scale, 28. * scale);
        let area = Bounds { origin: frame.center() - point(px(w / 2.), px(h / 2.)), size: size(px(w), px(h)) };
        window.paint_quad(quad(area, px(6. * scale), theme.card, px(scale.max(0.5)), theme.border, Default::default()));
        super::paint::paint_icon("pin-active", area.origin + point(px(19. * scale), px(h / 2.)), 14., scale, theme.accent, window, cx);
        TailPainter { origin: area.origin + point(px(32. * scale), px(0.)), width: 0., scale, theme: *theme }.words("Pinned to screen", (0., 0.), (MEDIUM, 12., 28.), theme.heading, window, cx);
    }

    fn paint_windows(&mut self, theme: &Theme, window: &mut Window, cx: &mut App) {
        for index in self.pins.clone() {
            let camera = self.camera_of(index);
            let look = Look { index, camera, letters: Some(letter_scale(camera.scale)), theme: *theme };
            window.paint_layer(|window| self.paint_card(self.cards[index].live(), &look, window, cx));
        }
    }
}

/// Draws the pinned windows. They take the mouse before everything in the canvas view.
pub struct Windows(pub Entity<CanvasView>);

impl Element for Windows {
    type RequestLayoutState = ();
    type PrepaintState = Vec<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        Some("pinned-windows".into())
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Default::default() };
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) -> Vec<Hitbox> {
        let canvas_view = self.0.read(cx);
        let area = |pin: &usize| {
            let card = canvas_view.cards[*pin].live();
            canvas_view.camera_of(*pin).place_rect(card.stack().map_or(card.frame(), |stack| card.frame().union(&stack)))
        };
        let areas: Vec<_> = canvas_view.pins.iter().map(area).collect();
        areas.into_iter().map(|area| window.insert_hitbox(area, HitboxBehavior::BlockMouse)).collect()
    }

    fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, _: Bounds<Pixels>, _: &mut (), areas: &mut Vec<Hitbox>, window: &mut Window, cx: &mut App) {
        let theme = *cx.global::<Theme>();
        self.0.update(cx, |canvas_view, cx| canvas_view.paint_windows(&theme, window, cx));
        for area in areas.drain(..) {
            if area.is_hovered(window) {
                window.set_cursor_style(self.0.read(cx).cursor(window.mouse_position()), &area);
            }
            let (canvas_view, own) = (self.0.clone(), area.clone());
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && own.is_hovered(window) {
                    canvas_view.update(cx, |canvas_view, cx| match event.button {
                        MouseButton::Left => canvas_view.mouse_down(event, window, cx),
                        MouseButton::Right => canvas_view.fold_at(event.position, cx),
                        _ => {}
                    });
                }
            });
            let (canvas_view, own) = (self.0.clone(), area.clone());
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                if phase.bubble() && own.should_handle_scroll(window) {
                    canvas_view.update(cx, |canvas_view, cx| canvas_view.scrolled(event, window, cx));
                }
            });
            let canvas_view = self.0.clone();
            window.on_mouse_event(move |event: &PinchEvent, phase, window, cx| {
                if phase.bubble() && area.is_hovered(window) {
                    canvas_view.update(cx, |canvas_view, cx| canvas_view.pinched(event, window, cx));
                }
            });
        }
    }
}
