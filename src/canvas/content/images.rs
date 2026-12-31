//! Reads images: files of the canvas, data in the text, and the web.

use crate::{drawing::edge, book::assets, ingest::link, store::Store};
use anyhow::{Context as _, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use gpui::RenderImage;
use image::{AnimationDecoder, DynamicImage, Frame, ImageDecoder, ImageFormat, ImageReader, Limits, codecs::{gif::GifDecoder, webp::WebPDecoder}};
use resvg::{tiny_skia, usvg::{self, filtra_types::Primitive}};
use std::{io::Cursor, sync::Arc};
use url::Url;

/// Larger images are made smaller, because the graphics processor cannot hold them.
const MOST: u32 = 4096;
/// An image that moves may take this much memory. A larger one shows its first picture.
const MOST_MOVING: usize = 192 * 1024 * 1024;
/// The pixels of one image may take this much memory. A small file can ask for far more.
const MOST_PIXELS: u64 = 256 * 1024 * 1024;
/// An SVG with more groups inside each other cannot be drawn on the threads of macOS.
const DEEPEST: usize = 100;
/// How much work the filters of an SVG may be, where a simple step over the whole image counts 10. Real logos reach 200, and
/// this much takes up to 2 seconds for an image 2000 pixels wide.
const MOST_WORK: f32 = 1000.;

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

pub fn load(store: &Store, canvas: &str, address: &str) -> Result<Image> {
    let limit = assets::size_limit("image.png");
    let bytes = if let Some(name) = address.strip_prefix("asset:") {
        ensure!(assets::is_image(name), "Not an image.");
        let path = store.asset(canvas, name)?;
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
    limits.max_alloc = Some(MOST_PIXELS);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    ensure!(decoder.total_bytes() <= MOST_PIXELS, "The image has too many pixels.");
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
        frame.buffer_mut().as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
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
    let fonts = usvg::FontdbResolver::system();
    let mut resolvers = usvg::Resolvers { font: &fonts, ..Default::default() };
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    // Reading goes as deep as the file, up to a limit of the library, and the threads of macOS have too little room for that.
    std::thread::scope(|scope| {
        let reading = std::thread::Builder::new().stack_size(8 * 1024 * 1024).spawn_scoped(scope, || {
            let tree = usvg::Tree::from_str(source, &usvg::Options::default(), &resolvers)?;
            let (depth, work) = measure(tree.root(), tree.size().width() * tree.size().height());
            ensure!(depth <= DEEPEST, "The image has too many groups inside each other.");
            ensure!(work <= MOST_WORK, "The image has too many filters.");
            Ok(tree)
        })?;
        reading.join().unwrap_or_else(|_| bail!("The image cannot be read."))
    })
}

/// How many groups are inside each other, and how much work their filters are. Both count masks, clips and patterns too.
fn measure(group: &usvg::Group, whole: f32) -> (usize, f32) {
    // A group without a place draws nothing.
    let share = group.abs_layer_bounding_box().map_or(0., |place| (place.width() * place.height() / whole).min(1.));
    let steps = group.filters().iter().flat_map(|filter| filter.nodes()).map(|step| cost(&step.primitive, group.abs_transform()));
    let (mut deepest, mut work) = (0, steps.sum::<f32>() * share);
    let mut add = |group: &usvg::Group| {
        let (depth, more) = measure(group, whole);
        (deepest, work) = (deepest.max(depth), work + more);
    };
    for node in group.children() {
        if let usvg::Node::Group(group) = node {
            add(group);
        }
        node.subroots(&mut add);
    }
    (deepest + 1, work)
}

/// Some steps look at many points for each point of the image. A value below zero does nothing, and must not make up for other steps.
fn cost<I>(step: &Primitive<I>, transform: usvg::Transform) -> f32 {
    match step {
        Primitive::Turbulence(noise) => 10. * noise.num_octaves.max(0) as f32,
        Primitive::ConvolveMatrix(matrix) => matrix.kernel.len() as f32,
        Primitive::Morphology(edge) => {
            // A point of the image has two pixels on a side.
            let (x, y) = transform.get_scale();
            (4. * edge.radius_x.max(0.) * x + 1.) * (4. * edge.radius_y.max(0.) * y + 1.)
        }
        _ => 10.,
    }
}

/// Draws an SVG at a size.
pub fn draw(tree: &usvg::Tree, scale: f32) -> Result<Arc<RenderImage>> {
    let size = tree.size();
    let scale = scale.min(8192. / size.width().max(size.height()));
    let (w, h) = ((size.width() * scale).round().max(1.) as u32, (size.height() * scale).round().max(1.) as u32);
    let mut map = tiny_skia::Pixmap::new(w, h).context("Invalid image dimensions.")?;
    resvg::render(tree, tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()), &mut map.as_mut());
    let mut pixels = map.take();
    for pixel in pixels.as_chunks_mut::<4>().0 {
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
    use crate::book::ids;

    #[test]
    fn only_images_of_this_canvas_and_image_data_are_decoded() {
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
        for (name, inside, shown) in [("data.svg", data.clone(), true), ("file.svg", store.asset("doc", "cat.png").unwrap().display().to_string(), false)] {
            let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1"><image href="{inside}" width="2" height="1"/></svg>"#);
            store.put_asset("doc", name, svg.as_bytes()).unwrap();
            assert_eq!(read(&format!("asset:{name}")).unwrap().as_bytes(0).unwrap().iter().any(|v| *v != 0), shown);
        }
        for source in ["asset:../cat.png", "file:///cat.png", "asset:x.pdf", "data:text/html;base64,QQ==", "/cat.png"] {
            assert!(read(source).is_err());
        }
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    /// Reads and draws an SVG with as little room as the threads of macOS have.
    fn draws(source: String) -> bool {
        let work = move || decode(source.as_bytes()).is_ok_and(|image| matches!(image, Image::Vector(tree) if draw(&tree, 1.).is_ok()));
        std::thread::Builder::new().stack_size(512 * 1024).spawn(work).unwrap().join().unwrap()
    }

    #[test]
    fn an_svg_with_groups_inside_groups_does_not_end_the_app() {
        let nested = |count: usize| format!("<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>{}<rect width='9' height='9'/>{}</svg>", "<g opacity='0.9'>".repeat(count), "</g>".repeat(count));
        let patterns = |count: usize| {
            let pattern = |index: usize| format!("<pattern id='p{index}' width='9' height='9' patternUnits='userSpaceOnUse'><rect width='9' height='9' fill='url(#p{})'/></pattern>", index + 1);
            format!("<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'>{}<pattern id='p{count}' width='9' height='9' patternUnits='userSpaceOnUse'><rect width='9' height='9'/></pattern><rect width='9' height='9' fill='url(#p0)'/></svg>", (0..count).map(pattern).collect::<String>())
        };
        assert!(draws(nested(95)) && draws(patterns(95)));
        assert!(!draws(nested(1000)) && !draws(nested(5000)) && !draws(patterns(400)));
    }

    #[test]
    fn an_svg_whose_filters_would_take_minutes_is_refused() {
        let filtered = |steps: &str| decode(format!("<svg xmlns='http://www.w3.org/2000/svg' width='99' height='99'><filter id='f'>{steps}</filter><rect width='99' height='99' filter='url(#f)'/></svg>").as_bytes()).is_ok();
        let grain = "<feTurbulence type='fractalNoise' baseFrequency='0.65' numOctaves='3'/><feColorMatrix type='saturate' values='0'/><feDropShadow dx='1' dy='1' stdDeviation='2'/>";
        assert!(filtered(grain));
        let below_zero = "<feTurbulence numOctaves='-1000000000' baseFrequency='0.9'/><feMorphology radius='-9000 9000'/>";
        for steps in [grain.repeat(50), grain.repeat(50) + below_zero, "<feTurbulence numOctaves='1000000000' baseFrequency='0.9'/>".into(), "<feMorphology operator='dilate' radius='40'/>".into()] {
            assert!(!filtered(&steps));
        }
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
    fn a_small_file_cannot_ask_for_all_the_memory() {
        let gif = |side: u16| [b"GIF89a", &side.to_le_bytes()[..], &side.to_le_bytes(), &[0x80, 0, 0, 0, 0, 0, 255, 255, 255, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x3b]].concat();
        assert!(decode(&gif(100)).is_ok() && decode(&gif(16000)).is_err());
    }

    #[test]
    fn a_huge_image_keeps_its_size_on_the_page() {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::new(9000, 90).write_to(&mut bytes, ImageFormat::Png).unwrap();
        let Image::Pixels(image, size) = decode(bytes.get_ref()).unwrap() else { panic!("a PNG has pixels") };
        assert_eq!((edge::size_without(&image).0, size), (4096., (9000., 90.)));
    }
}
