//! Turns PDFs and webpages into Markdown text, and the canvas into one HTML page.

use anyhow::{Context, Result, bail};
use objc2_foundation::{NSString, NSURL};
use objc2_pdf_kit::PDFDocument;
use scraper::{ElementRef, Html, Selector, node::Node};
use std::path::Path;

pub fn read(file: &Path) -> Result<String> {
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")) {
        return std::fs::read_to_string(file).context("Could not read this file as text.");
    }
    const LOCKED: &str = "Cannot read this PDF. Check that it is unlocked.";
    let path = file.to_str().context(LOCKED)?;
    // SAFETY: These are plain calls into PDFKit with valid objects, all on the thread that made them.
    unsafe {
        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
        let document = PDFDocument::initWithURL(objc2::AnyThread::alloc(), &url).context(LOCKED)?;
        if document.isLocked() {
            bail!(LOCKED);
        }
        let pages = (0..document.pageCount()).filter_map(|i| document.pageAtIndex(i)?.string()).map(|text| text.to_string());
        Ok(pages.collect::<Vec<_>>().join("\n\n"))
    }
}

/// Returns the address if it is a webpage without a name or password in it.
pub fn webpage_address(text: &str) -> Result<String> {
    const WRONG: &str = "Enter an HTTP or HTTPS webpage URL.";
    let address: ureq::http::Uri = text.trim().parse().ok().context(WRONG)?;
    let authority = address.authority().context(WRONG)?;
    if !matches!(address.scheme_str(), Some("http" | "https")) || authority.as_str().contains('@') || authority.host().is_empty() {
        bail!(WRONG);
    }
    Ok(address.to_string())
}

/// Downloads a webpage and returns its readable text, with a link to the source.
pub fn fetch(address: &str) -> Result<String> {
    const FAILED: &str = "Could not load a readable webpage.";
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(std::time::Duration::from_secs(60))).build().into();
    let mut response = agent.get(address).call().context(FAILED)?;
    let kind = response.body().mime_type().unwrap_or("").to_lowercase();
    if !["text/html", "application/xhtml+xml", "text/plain"].contains(&kind.as_str()) {
        bail!(FAILED);
    }
    use ureq::ResponseExt;
    let source = response.get_uri().to_string();
    let body = response.body_mut().with_config().limit(20 << 20).lossy_utf8(true).read_to_string().context(FAILED)?;
    let text = if kind == "text/plain" { body } else { page_text(&body) };
    if text.trim().is_empty() {
        bail!("No readable text on this webpage.");
    }
    Ok(format!("[Source]({source})\n\n{text}"))
}

fn page_text(html: &str) -> String {
    fn collect(element: ElementRef, text: &mut String) {
        for child in element.children() {
            match child.value() {
                Node::Text(part) => text.push_str(part),
                Node::Element(node) if !["script", "style", "noscript", "nav", "template"].contains(&node.name()) => {
                    if let Some(child) = ElementRef::wrap(child) {
                        collect(child, text);
                    }
                    if ["p", "div", "li", "br", "h1", "h2", "h3"].contains(&node.name()) {
                        text.push_str("\n\n");
                    }
                }
                _ => {}
            }
        }
    }
    let page = Html::parse_document(html);
    let find = |name| page.select(&Selector::parse(name).ok()?).next();
    let mut text = String::new();
    if let Some(body) = find("main").or_else(|| find("article")).or_else(|| find("body")) {
        collect(body, &mut text);
    }
    text
}

pub struct Page<'a> {
    pub id: &'a str,
    pub title: String,
    pub text: &'a str,
    /// Positions of the cards that follow from this one.
    pub children: Vec<usize>,
}

pub fn snapshot(title: &str, pages: &[Page]) -> String {
    let escape = |text: &str| text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut html = format!(
        r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width">
<title>{}</title>
<style>body{{max-width:48rem;margin:auto;padding:2rem;font:17px/1.6 system-ui;color:#262626}}
article{{border-top:1px solid #ccc;padding:1rem 0}}pre{{white-space:pre-wrap;overflow-wrap:anywhere;font:inherit}}
a{{color:#4054aa;margin-right:1em}}</style>
"#,
        escape(title)
    );
    for page in pages {
        html += &format!(r#"<article id="{}"><pre>{}</pre>"#, escape(page.id), escape(page.text));
        for &child in &page.children {
            html += &format!(r##"<a href="#{}">{}</a>"##, escape(pages[child].id), escape(&pages[child].title));
        }
        html += "</article>";
    }
    html
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_webpage_becomes_its_main_text() {
        let text = page_text("<body><nav>menu</nav><main><h1>Hi</h1><p>a &amp; <b>b</b></p><script>x()</script></main><p>no</p></body>");
        assert_eq!(text, "Hi\n\na & b\n\n");
    }

    #[test]
    fn a_pdf_becomes_the_text_of_its_pages() {
        let page = |n: usize| format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents {n} 0 R/Resources<</Font<</F 7 0 R>>>>>>");
        let text = |words: &str| {
            let draw = format!("BT /F 20 Tf 20 100 Td ({words}) Tj ET");
            format!("<</Length {}>>stream\n{draw}\nendstream", draw.len())
        };
        let pages = "<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>".to_string();
        let font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string();
        let objects = ["<</Type/Catalog/Pages 2 0 R>>".to_string(), pages, page(5), page(6), text("First page"), text("Second page"), font];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut table = String::from("0000000000 65535 f \n");
        for (i, object) in objects.iter().enumerate() {
            table += &format!("{:010} 00000 n \n", pdf.len());
            pdf += &format!("{} 0 obj{object}endobj\n", i + 1);
        }
        pdf += &format!("xref\n0 8\n{table}trailer<</Size 8/Root 1 0 R>>\nstartxref\n{}\n%%EOF", pdf.len());
        let file = std::env::temp_dir().join(crate::document::new_id() + ".pdf");
        std::fs::write(&file, pdf).unwrap();
        let text = read(&file).unwrap();
        std::fs::write(&file, "not a pdf").unwrap();
        assert!(read(&file).unwrap_err().to_string().contains("Cannot read this PDF"));
        std::fs::remove_file(file).unwrap();
        assert_eq!(text.split_whitespace().collect::<Vec<_>>().join(" "), "First page Second page");
    }

    #[test]
    fn only_plain_web_addresses_are_loaded() {
        assert_eq!(webpage_address(" https://example.com/a ").unwrap(), "https://example.com/a");
        for bad in ["", "file:///etc/passwd", "https://", "https://me:secret@example.com", "example.com"] {
            assert!(webpage_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_snapshot_escapes_text_and_links_children() {
        let page = |id, text, children| Page { id, title: "<t>".into(), text, children };
        let html = snapshot("a & b", &[page("1", "<script>", vec![1]), page("2", "end", vec![])]);
        assert!(html.contains("a &amp; b") && html.contains("&lt;script&gt;") && html.contains(r##"<a href="#2">&lt;t&gt;</a>"##));
        assert!(!html.contains("<script>"));
    }
}
