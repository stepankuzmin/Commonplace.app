//! Pictures share one large texture on the graphics processor, and a stretched picture mixes in the pixels beside it.
//! So every picture of a figure has an edge of one pixel that repeats its border and is never shown.

use gpui::{Corners, Pixels, RenderImage, Window, bounds, point, size};
use image::RgbaImage;
use std::sync::Arc;

pub fn add(image: &RgbaImage) -> RgbaImage {
    let (w, h) = image.dimensions();
    let mut wide = RgbaImage::new(w + 2, h + 2);
    let row = |y: u32| y.clamp(1, h) as usize - 1;
    let (from, to) = (w as usize * 4, (w as usize + 2) * 4);
    for (y, out) in wide.chunks_exact_mut(to).enumerate() {
        let line = &image.as_raw()[row(y as u32) * from..][..from];
        out[4..to - 4].copy_from_slice(line);
        out[..4].copy_from_slice(&line[..4]);
        out[to - 4..].copy_from_slice(&line[from - 4..]);
    }
    wide
}

/// The size of a picture without its edge.
pub fn size_without(image: &RenderImage) -> (f32, f32) {
    let size = image.size(0);
    ((size.width.0 - 2).max(1) as f32, (size.height.0 - 2).max(1) as f32)
}

/// Paints a picture without its edge.
pub fn paint(image: &Arc<RenderImage>, frame: usize, area: gpui::Bounds<Pixels>, radius: Pixels, window: &mut Window) {
    let (w, h) = size_without(image);
    let (x, y) = (area.size.width / w, area.size.height / h);
    let whole = bounds(area.origin - point(x, y), area.size + size(x * 2., y * 2.));
    // A picture that cannot be painted leaves a gap, as letters do.
    let _ = window.paint_image(area, whole, Corners::all(radius), image.clone(), frame, false);
}

#[test]
fn an_edge_repeats_the_border() {
    let image = RgbaImage::from_fn(2, 1, |x, _| image::Rgba([x as u8 + 1; 4]));
    let columns: Vec<u8> = add(&image).pixels().map(|pixel| pixel[0]).collect();
    assert_eq!(columns, [1, 1, 2, 2].repeat(3));
}
