//! Turns a part of a PDF page into pixels. Any thread may do it.

use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use objc2_core_foundation::{CFData, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGDataProvider, CGPDFDocument};
use std::sync::Arc;

/// The left edge, top, width and height of a part of a drawing, from its top left corner.
pub type Area = [f32; 4];

/// The most pixels of one picture on each side.
const MOST: f32 = 8192.;

/// Draws an area of the first page. `background` fills it first, and fills the pixels nothing is drawn on.
pub fn draw(pdf: &[u8], area: Area, scale: f32, background: gpui::Rgba, is_opaque: bool) -> Result<Arc<RenderImage>> {
    let [x, y, w, h] = area;
    let scale = scale.min(MOST / w.max(h).max(1.));
    let (columns, rows) = ((w * scale).round().max(1.) as usize, (h * scale).round().max(1.) as usize);
    let data = CFData::from_bytes(pdf);
    let document = CGDataProvider::with_cf_data(Some(&data)).and_then(|provider| CGPDFDocument::with_provider(Some(&provider))).context("The drawing cannot be read.")?;
    let page = CGPDFDocument::page(Some(&document), 1).context("The drawing is empty.")?;
    let height = objc2_core_graphics::CGPDFPage::box_rect(Some(&page), objc2_core_graphics::CGPDFBox::MediaBox).size.height;
    let mut pixels = vec![0u8; columns * rows * 4];
    {
        const PREMULTIPLIED_BLUE_FIRST: u32 = 2 | (2 << 12);
        let space = CGColorSpace::with_name(Some(unsafe { objc2_core_graphics::kCGColorSpaceSRGB })).context("There is no color space.")?;
        // SAFETY: `pixels` has the size that the context is told, and it lives longer than the context.
        let context = unsafe { CGBitmapContextCreate(pixels.as_mut_ptr().cast(), columns, rows, 8, columns * 4, Some(&space), PREMULTIPLIED_BLUE_FIRST) }.context("The picture is too large.")?;
        let context = Some(&*context);
        if is_opaque {
            CGContext::set_rgb_fill_color(context, background.r.into(), background.g.into(), background.b.into(), 1.);
            CGContext::fill_rect(context, CGRect { origin: CGPoint { x: 0., y: 0. }, size: CGSize { width: columns as f64, height: rows as f64 } });
        }
        CGContext::scale_ctm(context, columns as f64 / f64::from(w), rows as f64 / f64::from(h));
        // PDF counts from the bottom.
        CGContext::translate_ctm(context, -f64::from(x), f64::from(y) + f64::from(h) - height);
        CGContext::draw_pdf_page(context, Some(&page));
    }
    if !is_opaque {
        straighten(&mut pixels, background);
    }
    let image = image::RgbaImage::from_raw(columns as u32, rows as u32, pixels);
    ensure!(image.is_some(), "The picture has the wrong size.");
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(image.expect("it was checked"))])))
}

/// GPUI takes colors that are not multiplied by their opacity. Empty pixels get a color too, because a stretched picture mixes neighbours.
fn straighten(pixels: &mut [u8], empty: gpui::Rgba) {
    let empty = [empty.b, empty.g, empty.r].map(|part| (part * 255.).round() as u8);
    for pixel in pixels.chunks_exact_mut(4) {
        match u32::from(pixel[3]) {
            0 => pixel[..3].copy_from_slice(&empty),
            255 => {}
            alpha => pixel[..3].iter_mut().for_each(|part| *part = (u32::from(*part) * 255 / alpha).min(255) as u8),
        }
    }
}
