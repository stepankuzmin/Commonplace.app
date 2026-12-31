//! Shows an image, a diagram or a page of HTML large. Diagrams and pages are alive there, in a web view of their own.

use super::super::{CanvasView, asking::Passage};
use super::images::Image;
use crate::{
    drawing::{edge, raster, web::{News, Web}},
    text::figure::{Figure, Key, Kind, Origin},
    theme::Theme,
};
use anyhow::Result;
use futures::{StreamExt, channel::mpsc};
use gpui::{
    AnyElement, Bounds, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, RenderImage, ScrollDelta, StatefulInteractiveElement, Styled, Task, Window,
    WeakEntity, bounds, div, point, prelude::FluentBuilder, px, rgb, rgba, size, svg,
};
use objc2::MainThreadMarker;
use serde_json::{Value, json};
use std::{rc::Rc, sync::Arc};

const LEAST_ZOOM: f32 = 0.25;
const MOST_ZOOM: f32 = 6.;

pub(super) struct Lightbox {
    what: What,
    focus: FocusHandle,
}

enum What {
    Image { figure: Figure, key: Key, caption: Vec<String>, zoom: Zoom, grab: Option<(Point<Pixels>, Zoom, bool)> },
    Live { web: Rc<Web>, still: Option<Arc<RenderImage>>, card: String, block: Option<String>, _news: Task<()> },
}

/// How an image is enlarged and moved from the middle of the window.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Zoom {
    scale: f32,
    x: f32,
    y: f32,
}

const WHOLE: Zoom = Zoom { scale: 1., x: 0., y: 0. };

impl Zoom {
    /// Changes the size. The point of the image at `(x, y)` from its middle stays where it is.
    fn to(self, scale: f32, x: f32, y: f32) -> Zoom {
        let scale = scale.clamp(LEAST_ZOOM, MOST_ZOOM);
        if scale <= 1. {
            return Zoom { scale, x: 0., y: 0. };
        }
        let ratio = scale / self.scale;
        Zoom { scale, x: x - ratio * (x - self.x), y: y - ratio * (y - self.y) }
    }
}

impl CanvasView {
    pub(super) fn open_figure(&mut self, card: usize, figure: usize, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        let figure = self.text_view(card).layout.parsed.figures[figure].clone();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.popup = None;
        let what = match &figure.kind {
            Kind::Image { address, alt, .. } => {
                if self.content.pictures.image(&figure, key).is_none() {
                    return;
                }
                let caption = self.words_for_image(card, address, alt);
                What::Image { figure, key, caption, zoom: WHOLE, grab: None }
            }
            Kind::Math { .. } => return,
            Kind::Show | Kind::Mermaid => match self.live(card, &figure, window, cx) {
                Some(live) => live,
                None => return,
            },
        };
        self.content.lightbox = Some(Lightbox { what, focus });
        cx.notify();
    }

    /// The words of an image and the request it was made from. Only images made by AI have a caption.
    fn words_for_image(&self, card: usize, address: &str, alt: &str) -> Vec<String> {
        let document = self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id));
        let Some(made) = document.zip(address.strip_prefix("asset:")).map(|(document, name)| &document.extension("generated_images")[name]).filter(|made| made.is_object()) else { return vec![] };
        let request = [&made["revised_prompt"], &made["prompt"]].into_iter().find_map(Value::as_str);
        [Some(alt).filter(|alt| !alt.is_empty()), request].into_iter().map(|words| words.unwrap_or_default().to_string()).collect()
    }

    fn live(&mut self, card: usize, figure: &Figure, window: &mut Window, cx: &mut Context<Self>) -> Option<What> {
        let is_open = figure.web == crate::text::figure::Web::Open;
        let (sender, mut news) = mpsc::unbounded();
        let web = Rc::new(Web::new(MainThreadMarker::new()?, is_open, Box::new(move |part| drop(sender.unbounded_send(part)))));
        let block = figure.id.clone().filter(|id| self.is_single_block(card, id) && !self.cards[card].is_pending);
        let kind = if figure.kind == Kind::Mermaid { "mermaid" } else { "show" };
        let job = json!({ "kind": kind, "source": &*figure.source, "dark": cx.global::<Theme>().is_dark, "asks": block.is_some(), "open": is_open });
        let own = web.clone();
        let task = cx.spawn_in(window, async move |canvas_view: WeakEntity<CanvasView>, cx| {
            let opened: Result<Value> = own.call("lightbox", &job).await;
            let is_open = canvas_view.update_in(cx, |canvas_view, window, cx| {
                match opened {
                    Ok(_) => own.cover(window, true),
                    Err(_) => canvas_view.close_lightbox(window, cx),
                }
            });
            if is_open.is_err() {
                return;
            }
            while let Some(news) = news.next().await {
                match news {
                    News::Link(address) if crate::text::markdown::is_safe_link(&address) && address.contains(':') => {
                        let _ = cx.update(|_, cx| cx.open_url(&address));
                    }
                    News::Message(news) if news["close"] == true => {
                        let _ = canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.close_lightbox(window, cx));
                    }
                    News::Message(news) => {
                        let Ok((w, h, device)) = cx.update(|window, _| (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height), window.scale_factor())) else { return };
                        // The field for the question cannot stand above a web view, so a picture takes the place of the view.
                        let Ok(pdf) = own.print(w.into(), h.into()).await else { continue };
                        let _ = canvas_view.update_in(cx, |canvas_view, window, cx| {
                            let paper = cx.global::<Theme>().card.into();
                            if let Ok(still) = raster::draw(&pdf, [0., 0., w, h], device, paper, true) {
                                canvas_view.ask_in_lightbox(&news, still, window, cx);
                            }
                        });
                    }
                    News::Link(_) => {}
                }
            }
        });
        Some(What::Live { web, still: None, card: self.cards[card].id.clone(), block, _news: task })
    }

    /// Opens the field for a question about words that were selected in the large view.
    fn ask_in_lightbox(&mut self, news: &Value, picture: Arc<RenderImage>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Lightbox { what: What::Live { web, still, card, block: Some(block), .. }, .. }) = &mut self.content.lightbox else { return };
        let (Some(text), Some(area)) = (news["text"].as_str(), news["area"].as_array()) else { return };
        let part = |index: usize| px(area.get(index).and_then(Value::as_f64).unwrap_or(0.) as f32);
        let place = bounds(point(part(0), part(1)), size(part(2), part(3)));
        web.cover(window, false);
        *still = Some(picture);
        let (card, block, text) = (card.clone(), block.clone(), text.to_string());
        if let Some(card) = self.index_of(&card) {
            self.show_popup(card, Passage::Block { block, text, place }, window, cx);
        }
    }

    /// Returns to the large view after the field for a question was closed.
    pub(in crate::canvas) fn resume_lightbox(&mut self, window: &mut Window) {
        if let Some(Lightbox { what: What::Live { web, still, .. }, .. }) = &mut self.content.lightbox
            && still.take().is_some()
        {
            web.cover(window, true);
        }
    }

    pub(in crate::canvas) fn close_lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lightbox) = self.content.lightbox.take() else { return };
        if let What::Live { web, still, .. } = lightbox.what {
            web.cover(window, false);
            if let Some(still) = still {
                let _ = window.drop_image(still);
            }
        }
        self.give_back(None, window, cx);
        cx.notify();
    }

    /// The image without any zoom: no larger than it is, and no larger than the window allows.
    fn image_place(&self, image: &Image, captions: usize) -> Bounds<Pixels> {
        let (width, height) = (f32::from(self.area.size.width), f32::from(self.area.size.height));
        let (w, h) = image.size();
        let below = if captions > 0 { 10. + 19. * captions as f32 } else { 0. };
        let factor = ((width * 0.92).min(width - 112.) / w).min((height * 0.92 - below) / h).min(1.);
        let extent = size(px(w * factor), px(h * factor));
        bounds(point((self.area.size.width - extent.width) / 2., (self.area.size.height - extent.height - px(below)) / 2.), extent)
    }

    pub(in crate::canvas) fn lightbox(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = *cx.global::<Theme>();
        let lightbox = self.content.lightbox.as_ref()?;
        let overlay = div().id("lightbox").role(gpui::Role::Dialog).absolute().size_full().occlude().track_focus(&lightbox.focus).on_key_down(cx.listener(|canvas_view, event: &gpui::KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" {
                canvas_view.close_lightbox(window, cx);
            }
        }));
        let (figure, key, caption, zoom) = match &lightbox.what {
            What::Live { still, .. } => return Some(overlay.bg(theme.card).children(still.clone().map(|still| gpui::canvas(|_, _, _| {}, move |area, _, window, _| edge::paint(&still, 0, area, px(0.), window)).size_full())).into_any_element()),
            What::Image { figure, key, caption, zoom, .. } => (figure, *key, caption, *zoom),
        };
        let image = self.content.pictures.image(figure, key)?.clone();
        let place = self.image_place(&image, caption.len());
        let has_paper = theme.is_dark && !matches!(figure.kind, Kind::Image { origin: Origin::Pasted, .. });
        let extent = size(place.size.width * zoom.scale, place.size.height * zoom.scale);
        let middle = place.center() + point(px(zoom.x), px(zoom.y));
        let shown = bounds(middle - point(extent.width / 2., extent.height / 2.), extent);
        let picture = match &image {
            Image::Pixels(image, _) => image.clone(),
            Image::Vector(tree) => self.content.pictures.large(key, tree, f32::from(extent.width) * window.scale_factor() / image.size().0, cx)?,
        };
        let frame = self.content.pictures.frame(&picture).0;
        let edge = px(if has_paper { 9. * zoom.scale } else { 0. });
        let paper = has_paper.then(|| {
            let area = bounds(shown.origin - point(edge, edge), shown.size + size(edge * 2., edge * 2.));
            div().absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height).rounded(px(8. * zoom.scale)).bg(rgb(0xf4f4f1))
        });
        let label = match &figure.kind {
            Kind::Image { alt, .. } if !alt.is_empty() => alt.clone(),
            _ => "Image preview".to_string(),
        };
        let paint = gpui::canvas(|_, _, _| {}, move |area, _, window, _| {
            edge::paint(&picture, frame, area, px(8.), window);
        });
        let words = (!caption.is_empty()).then(|| {
            div().absolute().left(place.left()).top(place.bottom() + px(10.)).w(place.size.width).text_size(px(12.)).font_family(".SystemUIFont").text_color(theme.dim)
                .child(div().text_color(theme.text).font_weight(FontWeight::SEMIBOLD).child(caption[0].clone()))
                .child(div().mt(px(3.)).child(caption[1].clone()))
        });
        let close = div()
            .id("close-lightbox")
            .role(gpui::Role::Button)
            .aria_label("Close")
            .absolute()
            .top(px(14.))
            .right(px(14.))
            .size(px(36.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.card)
            .shadow_md()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |style| style.bg(theme.bar))
            .child(svg().path("close").size(px(16.)).text_color(theme.heading))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.close_lightbox(window, cx)));
        let overlay = overlay
            .aria_label(label)
            .bg(rgba(0x000000d1))
            .map(|overlay| if zoom.scale > 1. { overlay.cursor_grab() } else { overlay.cursor_pointer() })
            .on_scroll(cx.listener(|canvas_view, event: &gpui::ScrollEvent, _, cx| {
                let delta = match event.delta {
                    ScrollDelta::Pixels(delta) => f32::from(delta.y),
                    ScrollDelta::Lines(lines) => lines.y * 16.,
                };
                let rate = if event.modifiers.control { 0.01 } else { 0.0015 };
                canvas_view.zoom_image((delta * rate).exp().clamp(0.8, 1.25), event.position, cx);
            }))
            .on_pinch(cx.listener(|canvas_view, event: &gpui::PinchEvent, _, cx| canvas_view.zoom_image(1. + event.delta, event.position, cx)))
            .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |canvas_view, event: &gpui::MouseDownEvent, _, _| {
                if let Some(Lightbox { what: What::Image { zoom, grab, .. }, .. }) = &mut canvas_view.content.lightbox {
                    *grab = Some((event.position, *zoom, shown.contains(&event.position)));
                }
            }))
            .on_mouse_move(cx.listener(|canvas_view, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some(Lightbox { what: What::Image { zoom, grab: Some((from, start, true)), .. }, .. }) = &mut canvas_view.content.lightbox
                    && event.dragging()
                    && start.scale > 1.
                {
                    *zoom = Zoom { x: start.x + f32::from(event.position.x - from.x), y: start.y + f32::from(event.position.y - from.y), ..*start };
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|canvas_view, event: &gpui::ClickEvent, window, cx| {
                let Some(Lightbox { what: What::Image { zoom, grab, .. }, .. }) = &mut canvas_view.content.lightbox else { return };
                match grab.take() {
                    Some((_, _, false)) => canvas_view.close_lightbox(window, cx),
                    Some((_, _, true)) if event.click_count() == 2 => {
                        *zoom = Zoom { scale: if zoom.scale == 1. { 2. } else { 1. }, ..WHOLE };
                        cx.notify();
                    }
                    _ => {}
                }
            }))
            .children(paper)
            .child(div().absolute().left(shown.left()).top(shown.top()).w(shown.size.width).h(shown.size.height).child(paint.size_full()))
            .children(words)
            .child(close);
        Some(overlay.into_any_element())
    }

    fn zoom_image(&mut self, factor: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(Lightbox { what: What::Image { figure, key, caption, zoom, .. }, .. }) = &self.content.lightbox else { return };
        let Some(image) = self.content.pictures.image(figure, *key) else { return };
        let from = at - self.image_place(image, caption.len()).center();
        let next = zoom.to(zoom.scale * factor, from.x.into(), from.y.into());
        if let Some(Lightbox { what: What::Image { zoom, .. }, .. }) = &mut self.content.lightbox {
            *zoom = next;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_point_under_the_pointer_stays_while_an_image_grows() {
        let zoom = WHOLE.to(2., 30., -10.);
        assert_eq!(zoom, Zoom { scale: 2., x: -30., y: 10. });
        // The point that was at (30, -10) is still there.
        assert_eq!((30. * zoom.scale + zoom.x, -10. * zoom.scale + zoom.y), (30., -10.));
        assert_eq!(zoom.to(0.1, 5., 5.), Zoom { scale: LEAST_ZOOM, x: 0., y: 0. });
    }
}
