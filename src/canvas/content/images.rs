use super::Canvas;
use crate::{canvas::{card::{EM, em_for, text_width}, view::TextView}, hole::assets, store::Store, text::{layout::{Paint, lay_out}, markdown::Kind}};
use anyhow::{Context as _, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use gpui::{AnyElement, AppContext, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, RenderImage, StatefulInteractiveElement, Styled, Window, div, img, point, px, rgb, rgba};
use std::{collections::HashMap, io::Cursor, sync::Arc};
use url::Url;

#[derive(Default)]
pub(super) struct Images {
    loaded: HashMap<(String, Arc<str>), Option<Arc<RenderImage>>>,
    loading: usize,
    open: Option<(Arc<RenderImage>, String, FocusHandle)>,
}

fn load(store: &Store, hole: &str, base: Option<&str>, source: &str) -> Result<Arc<RenderImage>> {
    let limit = assets::size_limit("image.png");
    let bytes = if let Some(name) = source.strip_prefix("asset:") {
        ensure!(assets::is_image(name), "Not an image.");
        let path = store.asset(hole, name)?;
        ensure!(path.metadata()?.len() <= limit as u64, "Image exceeds 20 MB.");
        std::fs::read(path)?
    } else if let Some(data) = source.strip_prefix("data:image/") {
        let (kind, content) = data.split_once(";base64,").context("Missing image data.")?;
        ensure!(matches!(kind, "png" | "jpeg" | "jpg" | "gif" | "webp" | "svg+xml" | "svg"), "Unsupported image.");
        ensure!(content.len() <= limit.div_ceil(3) * 4, "Image exceeds 20 MB.");
        BASE64.decode(content)?
    } else {
        let base = base.and_then(|b| Url::parse(b).ok());
        let url = Url::options().base_url(base.as_ref()).parse(source)?;
        ensure!(matches!(url.scheme(), "http" | "https"), "Unsupported image address.");
        crate::ingest::link::fetch_image(&url)?
    };
    ensure!(bytes.len() <= limit, "Image exceeds 20 MB.");
    let mut reader = image::ImageReader::new(Cursor::new(&bytes)).with_guessed_format()?;
    if reader.format().is_none() {
        return svg(std::str::from_utf8(&bytes)?);
    }
    ensure!(matches!(reader.format(), Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::Gif | image::ImageFormat::WebP)), "Unsupported image.");
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let mut pixels = reader.decode()?.to_rgba8();
    for pixel in pixels.chunks_exact_mut(4) { pixel.swap(0, 2); }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

fn svg(source: &str) -> Result<Arc<RenderImage>> {
    use resvg::{tiny_skia, usvg};
    // A linked image inside an untrusted SVG must never read a local file.
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.image_href_resolver.resolve_data = Box::new(|_, _, _| None);
    options.fontdb_mut().load_system_fonts();
    let tree = usvg::Tree::from_str(source, &options)?;
    let size = tree.size();
    let scale = (4096. / size.width().max(size.height())).min(2.);
    let (w, h) = ((size.width() * scale).ceil() as u32, (size.height() * scale).ceil() as u32);
    let mut map = tiny_skia::Pixmap::new(w, h).context("Invalid image dimensions.")?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut map.as_mut());
    let mut pixels = image::RgbaImage::from_raw(w, h, map.take()).context("Invalid SVG.")?;
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = pixel[3] as u16;
        if alpha != 0 {
            for c in &mut pixel[..3] { *c = (*c as u16 * 255 / alpha) as u8; }
        }
    }
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

impl Canvas {
    pub(super) fn load_images(&mut self, cx: &mut Context<Self>) {
        let Some(hole) = &self.hole else { return };
        let visible = self.visible();
        let images = &mut self.content.images;
        for card in &mut self.cards {
            if self.reader.is_shown {
                if self.reader.index_of(&card.id).is_none() { continue; }
            } else if card.is_collapsed || card.is_docked || (card.pin.is_none() && !card.frame().intersects(&visible)) {
                continue;
            }
            let Some(node) = hole.node(&card.id) else { continue };
            if node.is_pending { continue; }
            let mut next = None;
            for (index, block) in card.document.blocks.iter().enumerate() {
                let Kind::Image { source, picture: None } = &block.kind else { continue };
                let key = (card.id.clone(), source.clone());
                if let Some(result) = images.loaded.get(&key) {
                    if let Some(image) = result {
                        let doc = next.get_or_insert_with(|| (*card.document).clone());
                        if let Kind::Image { picture, .. } = &mut doc.blocks[index].kind {
                            *picture = Some(image.clone());
                        }
                    }
                    continue;
                }
                if images.loading >= 4 { continue; }
                images.loading += 1;
                images.loaded.insert(key.clone(), None);
                let (store, id, base) = (self.store.clone(), hole.id.clone(), node.base_url.clone());
                let url = source.clone();
                let file = id.clone();
                let work = cx.background_spawn(async move { load(&store, &file, base.as_deref(), &url).ok() });
                cx.spawn(async move |canvas, cx| {
                    let result = work.await;
                    let _ = canvas.update(cx, |canvas, cx| {
                        if canvas.hole.as_ref().is_some_and(|hole| hole.id == id) {
                            let images = &mut canvas.content.images;
                            images.loading = images.loading.saturating_sub(1);
                            images.loaded.insert(key, result);
                            cx.notify();
                        }
                    });
                }).detach();
            }
            if let Some(doc) = next {
                let doc = Arc::new(doc);
                let system = gpui::WindowTextSystem::new(cx.text_system().clone());
                card.change(|card| {
                    let layout = lay_out(doc.clone(), text_width(card.w), em_for(EM, card.text_scale), &system);
                    if card.scroll > 0. {
                        card.scroll = layout.height_of(card.layout.place_at(card.scroll));
                    }
                    card.set_text(doc.clone(), Arc::new(layout));
                });
                cx.notify();
            }
        }
    }

    pub(super) fn image_controls(&self, view: &TextView<'_>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut controls = vec![];
        for shape in &view.layout.shapes {
            let Paint::Image(index) = shape.paint else { continue };
            let block = &view.layout.document.blocks[index];
            let Kind::Image { picture: Some(image), .. } = &block.kind else { continue };
            let at = view.origin + point(px(shape.x * view.scale), px(shape.y * view.scale));
            let bounds = gpui::bounds(at, gpui::size(px(shape.w * view.scale), px(shape.h * view.scale)));
            if !bounds.intersects(&view.clip) { continue; }
            let area = bounds.intersect(&view.clip);
            let image = image.clone();
            let alt = view.layout.document.text[block.range.clone()].to_owned();
            controls.push(div().id(("picture", index)).role(gpui::Role::Button).aria_label(format!("Enlarge image {alt}"))
                .absolute().left(area.left()).top(area.top()).w(area.size.width).h(area.size.height)
                .occlude().cursor_pointer()
                .on_click(cx.listener(move |canvas, _, window, cx| {
                    let focus = cx.focus_handle();
                    window.focus(&focus, cx);
                    canvas.content.images.open = Some((image.clone(), alt.clone(), focus));
                    cx.notify();
                })).into_any_element());
        }
        controls
    }

    fn close_image(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content.images.open = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn lightbox(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (image, alt, focus) = self.content.images.open.as_ref()?;
        let (w, h) = (image.size(0).width.0 as f32, image.size(0).height.0 as f32);
        let factor = ((f32::from(self.area.size.width) - 96.) / w).min((f32::from(self.area.size.height) - 120.) / h);
        let overlay = div().id("lightbox").absolute().size_full().occlude().bg(rgba(0x000000dd)).track_focus(focus)
            .flex().flex_col().items_center().justify_center().gap(px(12.)).text_color(rgb(0xffffff))
            .child(img(image.clone()).w(px(w * factor)).h(px(h * factor))).child(alt.clone())
            .child(div().absolute().right(px(24.)).top(px(18.)).child("Close  ×").cursor_pointer())
            .on_key_down(cx.listener(|canvas, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" { canvas.close_image(window, cx); }
            }))
            .on_click(cx.listener(|canvas, _, window, cx| canvas.close_image(window, cx)));
        Some(gpui::deferred(overlay).into_any_element())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hole::ids, text::markdown};

    #[test]
    fn pictures_keep_their_alt_text_for_anchors() {
        let doc = markdown::parse("A ![cat](asset:cat.png) and ![dog](https://example.org/dog.webp)");
        assert_eq!(doc.text, "A cat and dog");
        assert_eq!(doc.blocks.iter().filter(|block| matches!(block.kind, Kind::Image { .. })).count(), 2);
    }

    #[test]
    fn only_images_of_this_hole_and_image_data_are_decoded() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let data = format!("data:image/png;base64,{}", BASE64.encode(bytes.get_ref()));
        store.put_asset("doc", "cat.png", bytes.get_ref()).unwrap();
        let read = |source| load(&store, "doc", None, source);
        for source in ["asset:cat.png", &data] {
            let frame = read(source).unwrap();
            assert_eq!(frame.as_bytes(0).unwrap(), [3, 2, 1, 255, 3, 2, 1, 255]);
        }
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><image href="{}" width="2" height="1"/></svg>"#, store.asset("doc", "cat.png").unwrap().display());
        store.put_asset("doc", "vector.svg", svg.as_bytes()).unwrap();
        assert!(read("asset:vector.svg").unwrap().as_bytes(0).unwrap().iter().all(|v| *v == 0));
        for source in ["asset:../cat.png", "file:///cat.png", "asset:x.pdf", "data:text/html;base64,QQ=="] {
            assert!(read(source).is_err());
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
