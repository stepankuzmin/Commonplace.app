//! Draws pages into pictures with PDFKit, away from the main thread.

use super::page::Page;
use anyhow::{Context, Result, ensure};
use gpui::RenderImage;
use objc2::{AnyThread, rc::{Retained, autoreleasepool}};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB};
use objc2_foundation::NSData;
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};
use std::{
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
};

/// The space around a selection in the picture that the model gets, in points.
pub const SPACE: f64 = 12.;
/// The longest side of that picture, in pixels.
pub const LONGEST: f64 = 3072.;

/// An open PDF. It stays on the thread that opened it.
pub struct Document(Retained<PDFDocument>);

impl Document {
    pub fn open(path: &Path) -> Result<Document> {
        let data = NSData::from_vec(std::fs::read(path)?);
        // SAFETY: the document is new, and only this thread uses it.
        unsafe { PDFDocument::initWithData(PDFDocument::alloc(), &data) }.map(Document).context("The PDF cannot be opened.")
    }

    /// Draws a part of a page. `area` is left, top, width and height in pixels of the whole page, as it is seen at this scale.
    /// The pixels have blue first. Notes and form fields that other apps wrote on the page are only in pictures for the model.
    fn draw(&self, page: &Page, scale: f64, [x, y, w, h]: [f64; 4], shows_annotations: bool) -> Result<image::RgbaImage> {
        let (columns, rows) = (w as usize, h as usize);
        ensure!(columns > 0 && rows > 0 && columns <= 16_384 && rows <= 16_384, "The picture has no size.");
        let mut pixels = vec![255_u8; columns * rows * 4];
        autoreleasepool(|_| {
            // SAFETY: `pixels` is as large as the context needs and outlives it.
            unsafe {
                let colors = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).context("There are no colors.")?;
                let layout = CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0;
                let context = CGBitmapContextCreate(pixels.as_mut_ptr().cast(), columns, rows, 8, columns * 4, Some(&colors), layout).context("The picture is too large.")?;
                let drawn = self.0.pageAtIndex(page.number as usize - 1).context("The PDF has no such page.")?;
                drawn.setDisplaysAnnotations(shows_annotations);
                CGContext::translate_ctm(Some(&context), -x, y + h - page.size().1 * scale);
                CGContext::scale_ctm(Some(&context), scale, scale);
                drawn.drawWithBox_toContext(PDFDisplayBox::CropBox, &context);
            }
            anyhow::Ok(())
        })?;
        Ok(image::RgbaImage::from_raw(columns as u32, rows as u32, pixels).expect("the size is right"))
    }

    /// A PNG picture of a part of a page, given in points of the page. At most 300 pixels per inch and `longest` pixels long.
    pub fn crop(&self, page: &Page, bounds: [f64; 4], space: f64, longest: f64) -> Result<Vec<u8>> {
        let bounds = page.seen_bounds(page.widen(bounds, space).context("PDF crop is outside the visible page box.")?);
        let [left, top, right, bottom] = bounds;
        let scale = page.unit * (300_f64 / 72.).min(longest / ((right - left).max(bottom - top) * page.unit).max(1.)).max(1.);
        let size = |length: f64| (length * scale - 1e-6).ceil().max(1.);
        let mut picture = self.draw(page, scale, [left * scale, top * scale, size(right - left), size(bottom - top)], true)?;
        picture.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
        let mut png = Cursor::new(vec![]);
        image::DynamicImage::ImageRgba8(picture).to_rgb8().write_to(&mut png, image::ImageFormat::Png)?;
        Ok(png.into_inner())
    }
}

/// A part of a page that has to be drawn, by its name and its place in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile<Name> {
    pub name: Name,
    pub page: Page,
    pub scale: f64,
    pub area: [f64; 4],
}

struct Wanted<Name> {
    tiles: Vec<Tile<Name>>,
    is_over: bool,
}

/// A thread that draws one PDF. It always draws the first part that is still wanted, so parts that went out of sight cost nothing.
pub struct Drawer<Name>(Arc<(Mutex<Wanted<Name>>, Condvar)>);

impl<Name: Clone + PartialEq + Send + 'static> Drawer<Name> {
    /// `done` gets each picture. Without a picture, the PDF cannot be opened, and nothing more comes.
    pub fn start(path: PathBuf, done: impl Fn(Option<(Name, Arc<RenderImage>)>) + Send + 'static) -> Self {
        let shared = Arc::new((Mutex::new(Wanted { tiles: vec![], is_over: false }), Condvar::new()));
        let own = shared.clone();
        std::thread::Builder::new().name("pdf".into()).spawn(move || {
            let Ok(document) = Document::open(&path) else { return done(None) };
            loop {
                let (lock, changed) = &*own;
                let waiting = lock.lock().expect("no thread panics with it");
                let wanted = changed.wait_while(waiting, |wanted| wanted.tiles.is_empty() && !wanted.is_over).expect("no thread panics with it");
                if wanted.is_over {
                    return;
                }
                let tile = wanted.tiles[0].clone();
                drop(wanted);
                // A page that cannot be drawn stays white, as in the original.
                let picture = document.draw(&tile.page, tile.scale, tile.area, false).unwrap_or_else(|_| image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4])));
                lock.lock().expect("no thread panics with it").tiles.retain(|other| other.name != tile.name);
                done(Some((tile.name, Arc::new(RenderImage::new(vec![image::Frame::new(picture)])))));
            }
        }).expect("a thread can start");
        Drawer(shared)
    }

    /// Replaces what is still to be drawn.
    pub fn want(&self, tiles: Vec<Tile<Name>>) {
        self.0.0.lock().expect("no thread panics with it").tiles = tiles;
        self.0.1.notify_one();
    }
}

impl<Name> Drop for Drawer<Name> {
    fn drop(&mut self) {
        if let Ok(mut wanted) = self.0.0.lock() {
            wanted.is_over = true;
        }
        self.0.1.notify_one();
    }
}
