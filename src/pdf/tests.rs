//! The PDFs in `tests/fixtures/pdfs`.

use super::{draw::PdfFile, page::around, script::Script, *};
use crate::{
    ai::tests::{STREAM, event, serve, server},
    book::ids,
    ingest,
};
use std::{io::Write, path::PathBuf, sync::mpsc};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pdfs").join(name)
}

fn import(name: &str) -> (Store, Canvas) {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let canvas = ingest::open(&store, &fixture(name), &|_| {}).unwrap();
    (store, canvas)
}

#[test]
fn an_imported_pdf_has_its_text_its_pages_and_its_file() {
    let (store, canvas) = import("mixed.pdf");
    let document = canvas.document(&canvas.root_id).unwrap();
    let source = Source::shown(document).unwrap();
    assert_eq!((canvas.title.as_str(), document.title.as_str()), ("Mixed pages of a test", "Mixed pages of a test"));
    assert_eq!(source.pages.iter().map(|page| (page.number, page.turn)).collect::<Vec<_>>(), [(1, 0), (2, 90), (3, 0), (4, 0)]);
    assert_eq!(source.pages[2].view, [50., 100., 450., 480.], "the visible part of the page");
    let pdf = document.extension("pdf");
    let units: Vec<u16> = document.markdown.encode_utf16().collect();
    let text = |line: &Value| String::from_utf16(&units[line["s"].as_u64().unwrap() as usize..line["e"].as_u64().unwrap() as usize]).unwrap();
    let lines: Vec<String> = pdf["lines"].as_array().unwrap().iter().map(text).collect();
    assert_eq!(lines[..3], ["Two columns & a # title", "Left column line 1 of the text", "Left column line 2 of the text"]);
    assert_eq!(lines[13], "Right column line 1 goes on", "one column comes after the other");
    assert!(document.markdown.contains("*(page 4: no extractable text)*"));
    assert_eq!(std::fs::read(store.asset(&canvas.id, &source.asset).unwrap()).unwrap(), std::fs::read(fixture("mixed.pdf")).unwrap());
    let mut broken = document.clone();
    broken.markdown.truncate(40);
    assert_eq!(Source::of(&broken), None, "lines outside the text mean that the text is not from the PDF");
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_long_pdf_is_read_up_to_a_limit_and_named_after_its_file() {
    let (store, canvas) = import("my_long-list.pdf");
    let document = canvas.document(&canvas.root_id).unwrap();
    assert_eq!(canvas.title, "my long list");
    assert_eq!(document.extension("pdf")["pages"].as_array().unwrap().len(), 40);
    assert!(document.markdown.trim_end().ends_with("Processed the first 40 of 42 pages by default; pass pages: \"1-42\" to ingest all pages."));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_file_that_is_no_pdf_leaves_nothing_behind() {
    let store = Store::at(std::env::temp_dir().join(ids::uuid()));
    let import = |bytes: &[u8]| import_pdf(&store, bytes.to_vec(), Name { label: "a.pdf", ..Default::default() }, None, |_, _| {}).unwrap_err().to_string();
    assert_eq!(import(b"hello"), "a.pdf is not a PDF: expected a %PDF header.");
    assert!(import(b"%PDF-1.4 broken").starts_with("PDF could not be opened by pdf.js: a.pdf. Check that the file is not corrupt."));
    assert!(store.list().is_empty());
}

#[test]
fn asian_text_finds_its_character_map() {
    let (script, _) = Script::open(std::fs::read(fixture("japanese.pdf")).unwrap(), "").unwrap();
    let pieces = script.run("pageTexts", &[script::number(1)]).unwrap();
    assert_eq!(pieces[0]["str"], "日本語の文書");
}

#[test]
fn selected_text_has_the_corners_of_its_letters() {
    let (script, _) = Script::open(std::fs::read(fixture("mixed.pdf")).unwrap(), "").unwrap();
    let pieces = select::read(&script.run("pageTexts", &[script::number(1)]).unwrap());
    let page = Page { number: 1, view: [0., 0., 612., 792.], turn: 0, unit: 1. };
    // Over the word "columns" in the title.
    let spot = select::spot_on(&pieces, &page, 0, [130., 725.]).unwrap();
    let (from, to) = select::unit(&pieces, spot, true).unwrap();
    assert_eq!(select::text(&pieces, 0, from, to), "columns");
    let [left, bottom, right, top] = around(select::quads(&pieces, 0, from, to)[0]).unwrap();
    // Helvetica: "Two " is 43.34 wide at a size of 20, and "columns" 74.46.
    assert!((left - 115.34).abs() < 0.02 && (right - 189.8).abs() < 0.02, "{left} {right}");
    assert!(bottom < 720. && top > 730.);
    assert_eq!(select::spot_on(&pieces, &page, 0, [600., 20.]), None);
    let end = select::spot_near(&pieces, &page, 0, [250., 664.]).unwrap();
    assert_eq!(select::text(&pieces, 0, from, end), "columns & a # title\nLeft column line 1 of the text\nLeft column line 2 of the text");
    let area = page.quad(60., 90., 320., 130.);
    assert_eq!(select::text_inside(&pieces, &area), "Left column line 1 of the text Left column line 2 of the text");
}

#[test]
fn pictures_of_pages_are_turned_and_cut_as_the_page_is_seen() {
    let (store, canvas) = import("mixed.pdf");
    let source = Source::shown(canvas.document(&canvas.root_id).unwrap()).unwrap();
    let pdf_file = PdfFile::open(&store.asset(&canvas.id, &source.asset).unwrap()).unwrap();
    let crop = |page: usize, bounds, longest| image::load_from_memory(&pdf_file.crop(&source.pages[page], bounds, 0., longest).unwrap()).unwrap().to_rgb8();
    let is_close = |pixel: &image::Rgb<u8>, color: [u8; 3]| pixel.0.iter().zip(color).all(|(a, b)| a.abs_diff(b) < 12);
    // The red box of the first page, and the white space above it.
    let red = crop(0, [190., 200., 420., 350.], 460.);
    assert_eq!(red.dimensions(), (460, 300));
    assert!(is_close(red.get_pixel(230, 150), [204, 26, 26]) && is_close(red.get_pixel(5, 150), [255; 3]) && is_close(red.get_pixel(230, 5), [255; 3]));
    // Blue squares go up to the right in the PDF. On the page turned to the right, they go down to the right.
    let turned = crop(1, [20., 30., 48., 58.], 3072.);
    assert_eq!(turned.dimensions(), (117, 117), "300 pixels per inch");
    assert!(is_close(turned.get_pixel(16, 16), [0, 0, 255]) && is_close(turned.get_pixel(100, 100), [0, 0, 255]) && is_close(turned.get_pixel(100, 16), [255; 3]));
    // Letters at the lower left of a page of which only a part is visible.
    let cut = crop(2, [79., 420., 200., 452.], 3072.);
    assert!(cut.pixels().any(|pixel| pixel.0[0] < 60), "the text is where its place says");
    let whole = crop(3, source.pages[3].share([0., 0., 1., 1.]), 2400.);
    assert_eq!(whole.dimensions(), (1250, 834));
    assert!(is_close(whole.get_pixel(2, 2), [255; 3]) && is_close(whole.get_pixel(600, 400), [51, 128, 230]));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_question_brings_the_place_on_the_page_that_it_is_about() {
    let (store, mut canvas) = import("mixed.pdf");
    let sha256 = Source::of(canvas.document(&canvas.root_id).unwrap()).unwrap().sha256;
    let ask = |canvas: &mut Canvas, id: &str, parent: &str, anchor: Value| {
        canvas.ask(crate::book::Ask { document_id: id.into(), parent_id: Some(parent.into()), question: "What?".into(), anchor, ..Default::default() }, "now").unwrap();
    };
    let quad = [[200., 340.], [420., 340.], [420., 200.], [200., 200.]];
    let anchor = json!({ "offset_start": 0, "offset_end": 0, "pdf": { "version": 2, "source_sha256": sha256, "kind": "region", "fragments": [{ "page": 1, "quads": [quad] }] } });
    let root = canvas.root_id.clone();
    ask(&mut canvas, "a", &root, anchor);
    ask(&mut canvas, "b", "a", Value::Null);
    ask(&mut canvas, "c", "b", Value::Null);
    ask(&mut canvas, "d", &root, Value::Null);
    let area = |id: &str| Area::of(&canvas, canvas.document(id).unwrap());
    // With 12 points around it, at 300 pixels per inch.
    let picture = image::load_from_memory(&area("a").unwrap().picture(&store, &canvas.id).unwrap()).unwrap();
    assert_eq!((area("a").unwrap().page(), picture.width(), picture.height()), (1, 1017, 684));
    assert!(area("b").is_some(), "the next question is about the same place");
    assert!(area("c").is_none() && area("d").is_none());
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_thread_reads_the_text_and_the_links_of_pages() {
    let (sender, read) = std::sync::mpsc::channel();
    let pages = script::read_pages(fixture("links.pdf"), move |page, items, links| drop(sender.send((page, select::read(&items).len(), links))));
    pages.send(1).unwrap();
    let (page, pieces, links) = read.recv().unwrap();
    assert_eq!((page, pieces), (1, 2));
    let web = script::Target::Web("https://example.org/a".into());
    assert_eq!(links, [script::Link { area: [20., 140., 100., 160.], to: web }, script::Link { area: [20., 100., 100., 120.], to: script::Target::Page { number: 2, top: Some(90.) } }]);
}

/// Writes the text of the first six pages of the long PDF and returns every step, and the page numbers and the end of the text in each request.
fn write_text(store: &Store, canvas: &mut Canvas, reply: impl Fn(&[u64]) -> Option<String> + Send + 'static) -> (Vec<convert::Step>, Vec<(Vec<u64>, String)>) {
    let (sender, requests) = mpsc::channel();
    let address = serve(move |_, body, stream| {
        let body: Value = serde_json::from_str(body).unwrap();
        let texts: Vec<&str> = body["messages"][0]["content"].as_array().unwrap().iter().filter_map(|part| part["text"].as_str()).collect();
        let pages: Vec<u64> = texts.iter().filter_map(|text| text.strip_prefix("Source page ")?.parse().ok()).collect();
        let tail = texts[0].split_once("<tail>\n").map_or("", |(_, tail)| tail.split_once("\n</tail>").unwrap().0);
        match reply(&pages) {
            Some(text) => write!(stream, "{STREAM}{}data: [DONE]\n\n", event(&text)),
            None => write!(stream, "HTTP/1.1 413 Too Large\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
        }
        .unwrap();
        sender.send((pages, tail.to_string())).unwrap();
    });
    let root = canvas.root_id.clone();
    let mut source = Source::of(canvas.document(&root).unwrap()).unwrap();
    canvas.begin_transcription(&root, false);
    source.pages.truncate(6);
    let (sender, steps) = mpsc::channel();
    convert::start(store.clone(), canvas.id.clone(), source, move || Ok(server(&address)), move |step| drop(sender.send(step)));
    (steps.into_iter().collect(), requests.try_iter().collect())
}

#[test]
fn a_model_writes_the_text_of_a_pdf_with_its_figures() {
    let (store, mut canvas) = import("my_long-list.pdf");
    let root = canvas.root_id.clone();
    let (steps, requests) = write_text(&store, &mut canvas, |pages| match pages {
        [1, 2, 3, 4, 5] => None,
        [1, 2, 3] => Some("One ![Rows](figure:page-2:0,0,0.5,0.5)".into()),
        [4, 5] => Some("two ![](figure:page-99:0,0,1,1) ![Bad](figure:page-4:0,0,1)".into()),
        pages => Some(format!("three {pages:?} ![Last](figure:page-6:0.5,0.5,1,1)")),
    });
    let first = "One ![Rows](asset:fig-p002-1.png)\n\ntwo *Figure* *Bad*";
    let whole = format!("{first}\n\nthree [6] ![Last](asset:fig-p006-21.png)");
    assert!(matches!(&steps[..], [convert::Step::Text { text: a, page: 5 }, convert::Step::Text { text: b, page: 6 }, convert::Step::End(Ok(()))] if a == first && *b == whole), "{steps:?}");
    let pages: Vec<&[u64]> = requests.iter().map(|(pages, _)| &pages[..]).collect();
    assert_eq!(pages, [&[1, 2, 3, 4, 5][..], &[1, 2, 3], &[4, 5], &[6]], "half of the pages after a refusal of all of them");
    assert_eq!((requests[1].1.as_str(), requests[2].1.as_str()), ("", "One ![Rows](figure:page-2:0,0,0.5,0.5)"));
    assert!(requests[3].1.ends_with("![Bad](figure:page-4:0,0,1)"));
    let figure = image::open(store.asset(&canvas.id, "fig-p002-1.png").unwrap()).unwrap();
    assert_eq!((figure.width(), figure.height()), (625, 417));

    let pdf = canvas.document(&root).unwrap().extension("pdf").clone();
    assert!(pdf["converting"] == true && Source::shown(canvas.document(&root).unwrap()).is_none());
    canvas.progress(&root, &whole, None);
    canvas.end_transcription(&root, true);
    let document = canvas.document(&root).unwrap();
    assert_eq!((document.markdown.as_str(), &document.extension("pdf")["converted"], &document.extension("pdf")["converting"]), (whole.as_str(), &json!(true), &Value::Null));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_pdf_gets_its_own_text_back_when_the_model_fails() {
    let (store, mut canvas) = import("my_long-list.pdf");
    let (root, before) = (canvas.root_id.clone(), canvas.document(&canvas.root_id).unwrap().clone());
    let (steps, _) = write_text(&store, &mut canvas, |pages| (pages == [1, 2, 3, 4, 5]).then(|| "Some".into()));
    assert!(matches!(&steps[..], [convert::Step::Text { .. }, convert::Step::End(Err(failure))] if failure.message == "Provider returned HTTP 413"), "{steps:?}");
    canvas.progress(&root, "Some", None);
    // The app may also end at this moment.
    assert!(canvas.document(&root).unwrap().is_transcribing());
    let canvas = crate::book::state::Saved::of(&canvas, &canvas.updated_at).open().unwrap();
    let after = canvas.document(&root).unwrap();
    assert_eq!((after.markdown.as_str(), Source::shown(after)), (before.markdown.as_str(), Source::shown(&before)));
    std::fs::remove_dir_all(store.folder()).unwrap();
}

#[test]
fn a_page_that_never_ends_stops_the_import() {
    // Two kilobytes that are a gigabyte of text without any words.
    let bytes = include_bytes!("../../tests/fixtures/endless.pdf").to_vec();
    let start = std::time::Instant::now();
    let (script, _) = Script::open_within(std::time::Duration::from_secs(1), bytes, "").unwrap();
    script.run("startImport", &[]).unwrap();
    assert_eq!(script.run("importPage", &[script::number(0)]).unwrap_err().to_string(), "One page takes too long to read.");
    assert!(start.elapsed().as_secs() < 5);
}
