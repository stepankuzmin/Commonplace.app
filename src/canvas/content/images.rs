//! Reads images: files of the document, data in the text, and the web.

use crate::{drawing::edge, hole::assets, ingest::link, store::Store};
use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use gpui::RenderImage;
use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::{gif::GifDecoder, webp::WebPDecoder}};
use resvg::{tiny_skia, usvg};
use std::{io::Cursor, sync::Arc};
use url::Url;

/// Larger images are made smaller, because the graphics processor cannot hold them.
const MOST: u32 = 4096;
/// An image that moves may take this much memory. A larger one shows its first picture.
const MOST_MOVING: usize = 192 * 1024 * 1024;

#[derive(Clone)]
pub enum Image {
    /// The pictures of an image and its size on the page.
    Pixels(Arc<RenderImage>, (f32, f32)),
    Vector(Arc<usvg::Tree>),
}

impl Image {
    pub fn size(&self) -> (f32, f32) {
        match self {
            Image::Pixels(_, size) => *size,
            Image::Vector(tree) => (tree.size().width(), tree.size().height()),
        }
    }
}

pub fn load(store: &Store, hole: &str, address: &str) -> Result<Image> {
    let limit = assets::size_limit("image.png");
    let bytes = if let Some(name) = address.strip_prefix("asset:") {
        ensure!(assets::is_image(name), "Not an image.");
        let path = store.asset(hole, name)?;
        ensure!(path.metadata()?.len() <= limit as u64, "Image exceeds 20 MB.");
        std::fs::read(path)?
    } else if address.get(..5).is_some_and(|start| start.eq_ignore_ascii_case("data:")) {
        let (_, content) = address.split_once(',').context("Missing image data.")?;
        ensure!(content.len() <= limit.div_ceil(3) * 4, "Image exceeds 20 MB.");
        BASE64.decode(content.split_ascii_whitespace().collect::<String>())?
    } else {
        // An address without a site has nowhere to lead in an app.
        link::fetch_image(&Url::parse(address)?)?
    };
    ensure!(bytes.len() <= limit, "Image exceeds 20 MB.");
    decode(&bytes)
}

pub fn decode(bytes: &[u8]) -> Result<Image> {
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let Some(format) = reader.format() else { return Ok(Image::Vector(Arc::new(svg(std::str::from_utf8(bytes)?)?))) };
    ensure!([ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::Gif, ImageFormat::WebP].contains(&format), "Unsupported image.");
    if let Some(frames) = moving(bytes, format) {
        let size = frames[0].buffer().dimensions();
        return Ok(pixels(frames, size));
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(1024 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let turned = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(turned);
    let size = (image.width(), image.height());
    if size.0.max(size.1) > MOST {
        image = image.resize(MOST, MOST, image::imageops::FilterType::Triangle);
    }
    Ok(pixels(vec![Frame::new(image.into_rgba8())], size))
}

fn pixels(mut frames: Vec<Frame>, (w, h): (u32, u32)) -> Image {
    // GPUI takes blue first.
    for frame in &mut frames {
        frame.buffer_mut().chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
        *frame = Frame::from_parts(edge::add(frame.buffer()), 0, 0, frame.delay());
    }
    Image::Pixels(Arc::new(RenderImage::new(frames)), (w as f32, h as f32))
}

/// The pictures of an image that moves.
fn moving(bytes: &[u8], format: ImageFormat) -> Option<Vec<Frame>> {
    let fits = |(width, height): (u32, u32)| width.max(height) <= MOST;
    let frames = match format {
        ImageFormat::Gif => GifDecoder::new(Cursor::new(bytes)).ok().filter(|decoder| fits(decoder.dimensions()))?.into_frames(),
        ImageFormat::WebP => WebPDecoder::new(Cursor::new(bytes)).ok().filter(|decoder| decoder.has_animation() && fits(decoder.dimensions()))?.into_frames(),
        _ => return None,
    };
    let (mut kept, mut size) = (vec![], 0);
    for frame in frames {
        let frame = frame.ok()?;
        size += frame.buffer().len();
        if size > MOST_MOVING {
            return None;
        }
        kept.push(frame);
    }
    (kept.len() > 1).then_some(kept)
}

fn svg(source: &str) -> Result<usvg::Tree> {
    // An image inside an SVG that a stranger wrote must never read a local file.
    let mut options = usvg::Options::default();
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    options.fontdb_mut().load_system_fonts();
    Ok(usvg::Tree::from_str(source, &options)?)
}

/// Draws an SVG at a size.
pub fn draw(tree: &usvg::Tree, scale: f32) -> Result<Arc<RenderImage>> {
    let size = tree.size();
    let scale = scale.min(8192. / size.width().max(size.height()));
    let (w, h) = ((size.width() * scale).round().max(1.) as u32, (size.height() * scale).round().max(1.) as u32);
    let mut map = tiny_skia::Pixmap::new(w, h).context("Invalid image dimensions.")?;
    resvg::render(tree, tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut map.as_mut());
    let mut pixels = map.take();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        let alpha = u32::from(pixel[3]);
        if alpha != 0 {
            pixel[..3].iter_mut().for_each(|part| *part = (u32::from(*part) * 255 / alpha).min(255) as u8);
        }
    }
    let Some(image) = image::RgbaImage::from_raw(w, h, pixels) else { bail!("Invalid SVG.") };
    Ok(Arc::new(RenderImage::new(vec![Frame::new(edge::add(&image))])))
}

/// A smaller copy, so that an image shown much smaller than it is does not flicker.
pub fn shrink(image: &RenderImage, scale: f32) -> Option<Arc<RenderImage>> {
    let size = image.size(0);
    let (w, h) = (size.width.0 as u32, size.height.0 as u32);
    let whole = image::RgbaImage::from_raw(w, h, image.as_bytes(0)?.to_vec())?;
    let whole = image::imageops::crop_imm(&whole, 1, 1, w - 2, h - 2).to_image();
    let small = image::imageops::thumbnail(&whole, ((w as f32 * scale).round() as u32).max(1), ((h as f32 * scale).round() as u32).max(1));
    Some(Arc::new(RenderImage::new(vec![Frame::new(edge::add(&small))])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hole::ids;

    #[test]
    fn only_images_of_this_hole_and_image_data_are_decoded() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 1, image::Rgba([1, 2, 3, 255])).write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let data = format!("data:image/png;base64,{}", BASE64.encode(bytes.get_ref()));
        store.put_asset("doc", "cat.png", bytes.get_ref()).unwrap();
        let read = |source: &str| {
            Ok::<_, anyhow::Error>(match load(&store, "doc", source)? {
                Image::Pixels(image, _) => image,
                Image::Vector(tree) => draw(&tree, 1.)?,
            })
        };
        for source in ["asset:cat.png", &data] {
            let frame = read(source).unwrap();
            assert_eq!(frame.as_bytes(0).unwrap(), [3, 2, 1, 255].repeat(12));
        }
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><image href="{}" width="2" height="1"/></svg>"#, store.asset("doc", "cat.png").unwrap().display());
        store.put_asset("doc", "vector.svg", svg.as_bytes()).unwrap();
        assert!(read("asset:vector.svg").unwrap().as_bytes(0).unwrap().iter().all(|v| *v == 0));
        for source in ["asset:../cat.png", "file:///cat.png", "asset:x.pdf", "data:text/html;base64,QQ==", "/cat.png"] {
            assert!(read(source).is_err());
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_moving_image_keeps_all_its_pictures() {
        let mut bytes = Vec::new();
        let frame = |shade| Frame::new(image::RgbaImage::from_pixel(3, 2, image::Rgba([shade, 0, 0, 255])));
        image::codecs::gif::GifEncoder::new(&mut bytes).encode_frames([frame(0), frame(255)]).unwrap();
        let Image::Pixels(image, size) = decode(&bytes).unwrap() else { panic!("a GIF has pixels") };
        assert_eq!((image.frame_count(), size), (2, (3., 2.)));
    }

    #[test]
    fn a_wide_animation_shows_a_smaller_first_picture() {
        let mut bytes = Vec::new();
        let frame = |shade| Frame::new(image::RgbaImage::from_pixel(MOST + 1, 2, image::Rgba([shade, 0, 0, 255])));
        image::codecs::gif::GifEncoder::new(&mut bytes).encode_frames([frame(0), frame(255)]).unwrap();
        let Image::Pixels(image, size) = decode(&bytes).unwrap() else { panic!("a GIF has pixels") };
        assert_eq!((image.frame_count(), edge::size_without(&image).0, size), (1, MOST as f32, ((MOST + 1) as f32, 2.)));
    }

    #[test]
    fn a_huge_image_keeps_its_size_on_the_page() {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(9000, 90).write_to(&mut bytes, ImageFormat::Png).unwrap();
        let Image::Pixels(image, size) = decode(bytes.get_ref()).unwrap() else { panic!("a PNG has pixels") };
        assert_eq!((edge::size_without(&image).0, size), (4096., (9000., 90.)));
    }
}
