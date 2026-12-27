//! Native PDF import and the portable source and text provenance.

use anyhow::{Context, Result, ensure};
use objc2::AnyThread;
use objc2_foundation::{NSData, NSString};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument, PDFDocumentTitleAttribute};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    hole::{Hole, blocks, portable},
    store::Store,
};

pub const MAX_BYTES: usize = 100 * 1024 * 1024;

pub fn import_pdf(store: &Store, bytes: Vec<u8>, fallback_title: &str, base_url: Option<&str>) -> Result<Hole> {
    ensure!(bytes.len() <= MAX_BYTES, "PDF file exceeds the 100 MB limit.");
    ensure!(bytes.starts_with(b"%PDF"), "This file does not start with a PDF header.");
    let sha256 = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let asset = format!("pdf-{sha256}.pdf");
    let data = NSData::with_bytes(&bytes);
    // Each document and its pages stay on this thread. PDFKit owns the retained data.
    let mut hole = unsafe {
        let pdf = PDFDocument::initWithData(PDFDocument::alloc(), &data).context("PDFKit could not open this file.")?;
        ensure!(!pdf.isLocked(), "The PDF is password-protected. Provide a decrypted copy.");
        let page_count = pdf.pageCount();
        ensure!(page_count != 0, "The PDF has no pages.");
        let title = pdf
            .documentAttributes()
            .and_then(|attributes| attributes.objectForKey(PDFDocumentTitleAttribute))
            .and_then(|title| title.downcast::<NSString>().ok())
            .map(|title| title.to_string().split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| {
                if fallback_title.trim().is_empty() {
                    "PDF Document".into()
                } else {
                    fallback_title.trim().to_owned()
                }
            });
        let heading = title.trim_start_matches('#').split_whitespace().collect::<Vec<_>>().join(" ");
        let mut markdown = format!("# {}\n\n", if heading.is_empty() { "PDF Document" } else { &heading });
        let mut pages = Vec::new();
        let mut provenance = Vec::new();
        let mut notes = Vec::new();
        let mut ordinals = Vec::new();
        let mut line_number = 2;
        for index in 0..page_count.min(100) {
            let number = index + 1;
            let Some(page) = pdf.pageAtIndex(index) else { continue };
            let bounds = page.boundsForBox(PDFDisplayBox::CropBox);
            let rotation = page.rotation().rem_euclid(360);
            let (x, y, w, h) = (bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height);
            ensure!(
                [x, y, w, h].iter().all(|n| n.is_finite()) && w > 0. && h > 0. && rotation % 90 == 0,
                "Invalid PDF page box on page {number}."
            );
            pages.push(json!({"n":number, "view":[x,y,x+w,y+h], "rotate":rotation, "user_unit":1}));
            let text = page.string().map(|text| text.to_string()).unwrap_or_default();
            if text.trim().is_empty() {
                markdown.push_str(&format!("*(page {number}: no extractable text)*\n"));
                line_number += 1;
            }
            for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
                ordinals.push((line_number, number));
                line_number += 1;
                markdown.push_str(line);
                markdown.push('\n');
                if ordinals.len() == 25_000 {
                    break;
                }
            }
            if ordinals.len() == 25_000 {
                notes.push("PDF text was limited to 25,000 lines.".to_owned());
                break;
            }
        }
        if page_count > 100 {
            notes.push(format!("Prepared the first 100 of {page_count} pages."));
        }
        for note in &notes {
            markdown.push_str(note);
            markdown.push('\n');
        }
        let markdown = blocks::with_ids(&markdown);
        let mut start = 0;
        let mut page = ordinals.into_iter().peekable();
        for (index, line) in markdown.lines().enumerate() {
            let end = start + line.encode_utf16().count();
            if let Some(&(_, number)) = page.next_if(|(ordinal, _)| *ordinal == index).as_ref() {
                provenance.push(json!({"p":number, "s":start, "e":end}));
            }
            start = end + 1;
        }
        let mut hole = Hole::new(&title, &markdown, base_url);
        let root = hole.root_id.clone();
        hole.set_extension(
            &root,
            "pdf",
            json!({
                "version":2, "source":{"asset":asset, "sha256":sha256, "byte_length":bytes.len()},
                "page_count":page_count, "pages":pages, "lines":provenance, "notes":notes,
                "converting":false, "converted":false, "original_markdown":null
            }),
        );
        hole
    };
    portable::avoid_id(&mut hole, |id| store.exists(id));
    store.put_asset(&hole.id, &asset, &bytes)?;
    if let Err(error) = store.save(&hole, &hole.updated_at) {
        let _ = store.delete(&hole.id);
        return Err(error);
    }
    Ok(hole)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{hole::ids, ingest};

    #[test]
    fn imports_native_pdf_text_and_round_trips_source_and_provenance() {
        let stream = "BT /F1 14 Tf 20 100 Td (PDF source text) Tj ET";
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 150] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".to_owned(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
            format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = String::from("xref\n0 6\n0000000000 65535 f \n");
        for (index, object) in objects.iter().enumerate() {
            xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let offset = pdf.len();
        pdf.push_str(&format!("{xref}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"));
        let store = Store::at(std::env::temp_dir().join(ids::uuid()));
        std::fs::create_dir(store.folder()).unwrap();
        let path = store.folder().join("Sample.pdf");
        std::fs::write(&path, &pdf).unwrap();
        let hole = ingest::open(&store, &path).unwrap();
        let node = hole.node(&hole.root_id).unwrap();
        let extension = node.extension("pdf");
        let line = &extension["lines"][0];
        let (start, end) = (line["s"].as_u64().unwrap() as usize, line["e"].as_u64().unwrap() as usize);
        assert_eq!(&node.markdown[start..end], "PDF source text");
        assert_eq!(extension["pages"][0]["view"], json!([0., 0., 200., 150.]));
        let exported = store.export(&hole.id).unwrap();
        let (restored, files) = portable::import(&exported).unwrap();
        assert_eq!(restored.node(&restored.root_id).unwrap().extension("pdf"), extension);
        assert_eq!(files[extension["source"]["asset"].as_str().unwrap()], pdf.into_bytes());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }
}
