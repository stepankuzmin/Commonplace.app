//! Draws a line of text turned to the right, for the narrow tabs of the reader. GPUI turns pictures but not letters.

use gpui::{Hsla, RenderImage};
use objc2::{AnyThread, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{
    NSAffineTransformNSAppKitAdditions,
    NSBitmapFormat, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName, NSFontWeightMedium, NSForegroundColorAttributeName, NSGraphicsContext,
    NSLineBreakMode, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSStringDrawing, NSTextAlignment,
};
use objc2_foundation::{NSAffineTransform, NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::sync::Arc;

/// Draws `text` from top to bottom in `width` by `height` points. Text that is too long ends with dots.
pub fn draw(text: &str, size: f32, color: Hsla, width: f32, height: f32, scale: f32) -> Option<Arc<RenderImage>> {
    let (columns, rows) = ((width * scale).ceil() as usize, (height * scale).ceil() as usize);
    let rgb = color.to_rgb();
    // SAFETY: AppKit allocates the picture itself, because the first argument is null, and it is drawn and read on this thread only.
    unsafe {
        let picture = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bitmapFormat_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            columns as isize,
            rows as isize,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            NSBitmapFormat::empty(),
            columns as isize * 4,
            32,
        )?;
        let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&picture)?;
        NSGraphicsContext::saveGraphicsState_class();
        NSGraphicsContext::setCurrentContext(Some(&context));
        // AppKit counts from the bottom. After the turn, x goes down the picture.
        let turn = NSAffineTransform::transform();
        turn.scaleBy(scale.into());
        turn.translateXBy_yBy(0., height.into());
        turn.rotateByDegrees(-90.);
        turn.concat();
        let style = NSMutableParagraphStyle::new();
        style.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
        style.setAlignment(NSTextAlignment::Center);
        let font = NSFont::systemFontOfSize_weight(size.into(), NSFontWeightMedium);
        let ink = NSColor::colorWithDeviceRed_green_blue_alpha(rgb.r.into(), rgb.g.into(), rgb.b.into(), rgb.a.into());
        let values: [Retained<AnyObject>; 3] = [Retained::into_super(Retained::into_super(font)), Retained::into_super(Retained::into_super(ink)), Retained::into_super(Retained::into_super(Retained::into_super(style)))];
        let attributes = NSDictionary::from_retained_objects(&[NSFontAttributeName, NSForegroundColorAttributeName, NSParagraphStyleAttributeName], &values);
        let text = NSString::from_str(text);
        let line = text.sizeWithAttributes(Some(&attributes)).height;
        let area = NSRect::new(NSPoint::new(0., (f64::from(width) - line) / 2.), NSSize::new(height.into(), line));
        text.drawInRect_withAttributes(area, Some(&attributes));
        NSGraphicsContext::restoreGraphicsState_class();
        // GPUI takes blue first and mixes the color with the paper itself, so only the coverage counts here.
        let [red, green, blue] = [rgb.r, rgb.g, rgb.b].map(|part| (part * 255.).round() as u8);
        let bytes = std::slice::from_raw_parts(picture.bitmapData(), columns * rows * 4);
        let pixels = bytes.as_chunks::<4>().0.iter().flat_map(|[.., coverage]| [blue, green, red, *coverage]).collect();
        let image = image::RgbaImage::from_raw(columns as u32, rows as u32, pixels)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(image)])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_runs_down_the_picture() {
        let image = draw("Sideways", 12., gpui::black(), 40., 120., 2.).expect("the picture can be made");
        let inked: Vec<(usize, usize)> = image.as_bytes(0).expect("it has pixels").as_chunks::<4>().0.iter().enumerate().filter(|(_, pixel)| pixel[3] > 128).map(|(at, _)| (at % 80, at / 80)).collect();
        let (left, right) = (inked.iter().map(|at| at.0).min(), inked.iter().map(|at| at.0).max());
        let (top, bottom) = (inked.iter().map(|at| at.1).min(), inked.iter().map(|at| at.1).max());
        // About 52 points long and one line wide, in the middle.
        assert!(top > Some(50) && top < Some(80) && bottom > Some(160) && bottom < Some(190), "{top:?} {bottom:?}");
        assert!(left > Some(20) && right < Some(60), "{left:?} {right:?}");
    }
}
