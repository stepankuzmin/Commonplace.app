//! PDFs: the text and the source that a document keeps, the places on its pages, and pictures of them.

pub mod convert;
pub mod draw;
pub mod page;
pub mod script;
pub mod select;
pub mod view;

use crate::{
    book::{Canvas, Document, assets, portable},
    store::Store,
};
use anyhow::{Result, ensure};
use page::Page;
use script::Script;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const MAX_BYTES: usize = 100 * 1024 * 1024;

/// The PDF that a document was made from.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub asset: String,
    pub sha256: String,
    pub pages: Vec<Page>,
    /// Whether the PDF has no text of its own, because its pages are pictures.
    pub is_scan: bool,
}

impl Source {
    /// The PDF that a document shows. A document whose text was made by the model shows that text.
    pub fn shown(document: &Document) -> Option<Source> {
        let pdf = document.extension("pdf");
        if pdf["converted"] == true || pdf["converting"] == true { None } else { Source::of(document).filter(|source| !source.pages.is_empty()) }
    }

    /// Reads and checks what a file says about the PDF. With an error in it, the document is only text.
    pub fn of(document: &Document) -> Option<Source> {
        let pdf = document.extension("pdf");
        let (pages, lines) = (pdf["pages"].as_array()?, pdf["lines"].as_array()?);
        if pdf["version"].as_f64()? != 2. || pages.len() > 100 || lines.len() > 25_000 || pdf["page_count"].as_f64()? < pages.len() as f64 {
            return None;
        }
        let source = &pdf["source"];
        let (asset, sha256) = (source["asset"].as_str()?, source["sha256"].as_str()?);
        let is_hash = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        let has_size = source["byte_length"].as_f64().is_some_and(|size| size > 0. && size <= MAX_BYTES as f64);
        if !asset.ends_with(".pdf") || assets::check_name(asset, "").is_err() || !is_hash || !has_size {
            return None;
        }
        let length = document.markdown.encode_utf16().count() as f64;
        let mut last = 0.;
        for line in lines {
            let (_, start, end) = (line["p"].as_f64()?, line["s"].as_f64()?, line["e"].as_f64()?);
            if start < last || end < start || end > length {
                return None;
            }
            last = end;
        }
        Some(Source { asset: asset.into(), sha256: sha256.into(), pages: pages.iter().map(Page::read).collect::<Option<_>>()?, is_scan: lines.is_empty() })
    }
}

/// What a new document is called.
#[derive(Default)]
pub struct Name<'a> {
    /// Wins over the title that the PDF gives itself.
    pub title: &'a str,
    /// For a PDF without a title.
    pub fallback: &'a str,
    /// The file in messages.
    pub label: &'a str,
    /// The id of the new document, if it has to have a certain one.
    pub id: Option<String>,
}

/// Saves a PDF as a new document with its text. `progress` hears how many of the pages are ready.
pub fn import_pdf(store: &Store, bytes: Vec<u8>, name: Name, base_url: Option<&str>, progress: impl Fn(usize, usize)) -> Result<Canvas> {
    let Name { title, fallback, label, id } = name;
    ensure!(bytes.len() <= MAX_BYTES, "PDF file exceeds the 100 MB limit: {label}");
    ensure!(bytes.starts_with(b"%PDF"), "{label} is not a PDF: expected a %PDF header.");
    let sha256: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    let asset = format!("pdf-{sha256}.pdf");
    let source = json!({ "asset": asset, "sha256": sha256, "byte_length": bytes.len() });
    let (script, _) = Script::open(bytes.clone(), label)?;
    let count = script.run("startImport", &[])?.as_u64().unwrap_or(0) as usize;
    for page in 0..count {
        script.run("importPage", &[script::number(page)])?;
        progress(page + 1, count);
    }
    let mut imported = script.run("finishImport", &[script::text(title), script::text(fallback), script::text(&source.to_string())])?;
    let text = |name: &str| imported[name].as_str().unwrap_or_default();
    let mut canvas = Canvas::new(text("title"), text("markdown"), base_url);
    let root = canvas.root_id.clone();
    canvas.set_extension(&root, "pdf", imported["extension"].take());
    canvas.id = id.unwrap_or(canvas.id);
    portable::avoid_id(&mut canvas, |id| store.exists(id));
    let saved = store.put_asset(&canvas.id, &asset, &bytes).and_then(|_| store.save_new(&mut canvas));
    if let Err(error) = saved {
        let _ = store.delete(&canvas.id);
        return Err(error);
    }
    Ok(canvas)
}

/// The place on a page that a question is about.
pub struct Area {
    asset: String,
    page: Page,
    bounds: [f64; 4],
}

impl Area {
    /// A question without a place of its own is about the place of the answer that it goes on from.
    pub fn of(canvas: &Canvas, document: &Document) -> Option<Area> {
        let mut above = canvas.document(document.parent_id.as_deref()?);
        let anchor = [Some(document), above].into_iter().flatten().map(|document| &document.origin["anchor"]["pdf"]).find(|anchor| anchor.is_object())?;
        let number = anchor["fragments"][0]["page"].as_u64()?;
        let source = loop {
            let document = above?;
            if let Some(source) = Source::of(document) {
                break source;
            }
            above = document.parent_id.as_deref().and_then(|parent| canvas.document(parent));
        };
        let page = source.pages.into_iter().find(|page| page.number == number)?;
        Some(Area { bounds: bounds_of(anchor, number)?, asset: source.asset, page })
    }

    /// The place as another process gets it, which draws the picture.
    pub fn write(&self) -> Value {
        json!({ "asset": self.asset, "page": self.page.write(), "bounds": self.bounds })
    }

    pub fn read(place: &Value) -> Option<Area> {
        let bounds: Vec<f64> = place["bounds"].as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        Some(Area { asset: place["asset"].as_str()?.to_string(), page: Page::read(&place["page"])?, bounds: bounds.try_into().ok()? })
    }

    pub fn page(&self) -> u64 {
        self.page.number
    }

    /// A PNG picture of the place with a little space around it. It is slow, so it belongs on another thread.
    pub fn picture(&self, store: &Store, canvas: &str) -> Result<Vec<u8>> {
        draw::PdfFile::open(&store.asset(canvas, &self.asset)?)?.crop(&self.page, self.bounds, draw::SPACE, draw::LONGEST)
    }
}

/// The smallest box around the marked areas on a page, in points of the page.
pub fn bounds_of(anchor: &Value, page: u64) -> Option<[f64; 4]> {
    let fragment = anchor["fragments"].as_array()?.iter().find(|fragment| fragment["page"].as_f64() == Some(page as f64))?;
    let points = fragment["quads"].as_array()?.iter().filter_map(Value::as_array).flatten();
    let points = points.filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]));
    let bounds = page::around(points)?;
    (bounds[2] > bounds[0] && bounds[3] > bounds[1]).then_some(bounds)
}

#[cfg(test)]
mod tests;
