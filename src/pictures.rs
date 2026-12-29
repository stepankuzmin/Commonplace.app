//! Pictures that a person puts into a note or a question. They are made small enough for a model, as in the original.

use crate::{ai::prompts, book::{assets, ids}, pdf::Region, store::Store};
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use gpui::{ClipboardEntry, ClipboardItem, ImageFormat, RenderImage};
use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use std::{borrow::Cow, io::Cursor, path::{Path, PathBuf}, sync::Arc};

const LONGEST_EDGE: u32 = 2048;
/// A larger PNG becomes a JPEG.
const LARGEST_PNG: usize = 3 * 1024 * 1024;
const LARGEST: usize = 3584 * 1024;
pub const TOO_LARGE: &str = "That image is too large.";
pub const TOO_MANY: &str = "Up to 4 images per question or note.";

/// A picture that is ready to be saved.
#[derive(Clone)]
pub struct Picture {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
    pub preview: Arc<RenderImage>,
}

/// A picture as it came from the clipboard or from a file.
pub enum Raw {
    Bytes(Vec<u8>, bool),
    File(PathBuf),
}

/// The pictures in the clipboard.
pub fn in_clipboard(item: &ClipboardItem) -> Vec<Raw> {
    let mut found = vec![];
    for entry in item.entries() {
        match entry {
            ClipboardEntry::Image(image) => found.push(Raw::Bytes(image.bytes.clone(), image.format == ImageFormat::Jpeg)),
            ClipboardEntry::ExternalPaths(paths) => found.extend(in_files(paths.paths())),
            ClipboardEntry::String(_) => {}
        }
    }
    found
}

pub fn in_files(paths: &[PathBuf]) -> Vec<Raw> {
    const KINDS: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "tiff", "tif", "heic"];
    let is_picture = |path: &&PathBuf| path.extension().is_some_and(|kind| KINDS.iter().any(|known| kind.eq_ignore_ascii_case(known)));
    paths.iter().filter(is_picture).cloned().map(Raw::File).collect()
}

/// Makes a picture ready. It is slow, so it belongs on a background thread.
pub fn prepare(raw: &Raw) -> Result<Picture> {
    let (bytes, is_jpeg) = match raw {
        Raw::Bytes(bytes, is_jpeg) => (Cow::Borrowed(bytes), *is_jpeg),
        Raw::File(path) => {
            if path.metadata()?.len() as usize > 10 * assets::size_limit("a.png") {
                bail!(TOO_LARGE);
            }
            (Cow::Owned(std::fs::read(path)?), path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("jpg") || kind.eq_ignore_ascii_case("jpeg")))
        }
    };
    let decoded = image::load_from_memory(&bytes).or_else(|_| image::load_from_memory(&png_from(&bytes).unwrap_or_default()))?;
    encode(decoded, is_jpeg)
}

/// Other kinds of pictures, such as TIFF, are read by macOS.
fn png_from(bytes: &[u8]) -> Option<Vec<u8>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_foundation::{NSData, NSDictionary};
    let picture = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(bytes))?;
    // SAFETY: an empty dictionary holds no value of a wrong type.
    unsafe { picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.map(|data| data.to_vec())
}

fn encode(picture: DynamicImage, is_jpeg: bool) -> Result<Picture> {
    let picture = if picture.width().max(picture.height()) > LONGEST_EDGE { picture.resize(LONGEST_EDGE, LONGEST_EDGE, FilterType::Triangle) } else { picture };
    let mut bytes = vec![];
    if !is_jpeg {
        picture.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)?;
    }
    let is_jpeg = is_jpeg || bytes.len() > LARGEST_PNG;
    if is_jpeg {
        bytes.clear();
        picture.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 90))?;
    }
    if bytes.len() > LARGEST {
        bail!(TOO_LARGE);
    }
    let preview = shown(picture.thumbnail(232, 200));
    Ok(Picture { name: format!("paste-{}.{}", ids::short(), if is_jpeg { "jpg" } else { "png" }), bytes: Arc::new(bytes), preview })
}

fn shown(picture: DynamicImage) -> Arc<RenderImage> {
    let mut pixels = picture.to_rgba8();
    // GPUI takes blue first.
    pixels.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
    Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
}

/// A small picture of a file that fills this space. What does not fit is cut.
pub fn thumbnail(path: &Path, (w, h): (f32, f32)) -> Result<Arc<RenderImage>> {
    Ok(shown(image::load_from_memory(&std::fs::read(path)?)?.resize_to_fill(w as u32 * 3, h as u32 * 3, FilterType::Triangle)))
}

/// The pictures of a question, as models take them. Missing files are left out.
pub fn for_model(store: &Store, book: &str, names: &[String], region: Option<Region>) -> Vec<prompts::Image> {
    if let Some(region) = region {
        let picture = region.picture(store, book).ok();
        return picture.map(|bytes| prompts::Image { address: format!("data:image/png;base64,{}", BASE64.encode(bytes)), page: Some(region.page()) }).into_iter().collect();
    }
    let read = |name: &String| {
        let bytes = std::fs::read(store.asset(book, name).ok()?).ok()?;
        Some(prompts::Image { address: format!("data:{};base64,{}", assets::content_type(name), BASE64.encode(bytes)), page: None })
    };
    names.iter().filter_map(read).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(picture: &DynamicImage) -> Raw {
        let mut bytes = vec![];
        picture.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
        Raw::Bytes(bytes, false)
    }

    #[test]
    fn a_large_picture_becomes_smaller_and_keeps_its_shape() {
        let picture = prepare(&png(&DynamicImage::new_rgba8(4096, 1024))).unwrap();
        let read = image::load_from_memory(&picture.bytes).unwrap();
        assert_eq!((read.width(), read.height()), (2048, 512));
        assert!(picture.name.starts_with("paste-") && picture.name.ends_with(".png") && assets::is_image(&picture.name));
    }

    #[test]
    fn a_png_that_stays_large_becomes_a_jpeg() {
        let mut noise = 1u32;
        let picture = image::RgbImage::from_fn(1100, 1000, |_, _| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(noise >> 24) as u8, (noise >> 16) as u8, (noise >> 8) as u8])
        });
        let picture = encode(picture.into(), false).unwrap();
        assert!(picture.name.ends_with(".jpg") && picture.bytes.len() < LARGEST);
    }

    #[test]
    fn a_model_gets_the_pictures_that_are_there() {
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        store.put_asset("book-a-1", "paste-1.png", b"abc").unwrap();
        let images = for_model(&store, "book-a-1", &["paste-1.png".into(), "paste-2.png".into()], None);
        assert_eq!(images.iter().map(|image| image.address.as_str()).collect::<Vec<_>>(), ["data:image/png;base64,YWJj"]);
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
