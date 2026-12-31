//! Images and PDFs that belong to a canvas. Text refers to them as `asset:name.png`.

use super::Document;
use anyhow::{Result, bail, ensure};
use image::ImageFormat;
use resvg::usvg::roxmltree::{self, ParsingOptions};
use serde_json::Value;
use std::collections::BTreeSet;

const IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];
const MB: usize = 1024 * 1024;
pub const MOST_ATTACHMENTS: usize = 4;

fn extension(name: &str) -> Option<&str> {
    let (stem, extension) = name.split_once('.')?;
    let is_letter = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let is_name = stem.bytes().next().is_some_and(is_letter) && stem.bytes().all(|b| is_letter(b) || b == b'_' || b == b'-');
    (is_name && (IMAGES.contains(&extension) || extension == "pdf")).then_some(extension)
}

pub fn check_name<'a>(name: &'a str, what: &str) -> Result<&'a str> {
    if extension(name).is_none() {
        bail!("{what} must be a lowercase filename with one extension from {}, pdf; got {}", IMAGES.join(", "), Value::from(name));
    }
    Ok(name)
}

pub fn is_image(name: &str) -> bool {
    extension(name).is_some_and(|extension| extension != "pdf")
}

pub fn content_type(name: &str) -> &'static str {
    match extension(name) {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// The most bytes a file may have. A source PDF may be larger than a picture.
pub fn size_limit(name: &str) -> usize {
    if extension(name) == Some("pdf") { 100 * MB } else { 20 * MB }
}

/// Whether a file is what its name says. An agent can read what it adds to a canvas, so another file must not get in under the name of a
/// picture. The error says nothing about what is in the file.
pub fn check_content(name: &str, bytes: &[u8]) -> Result<()> {
    let (kind, is_right) = match content_type(name) {
        "image/svg+xml" => ("SVG", is_svg(bytes)),
        "application/pdf" => ("PDF", bytes.starts_with(b"%PDF")),
        // A picture often has the ending of another kind. That gives nothing away.
        _ => ("picture", ending_of(bytes).is_some_and(|ending| ending != "svg")),
    };
    ensure!(is_right, "The file for {name} is no {kind}, so it was not added");
    Ok(())
}

/// The ending for a picture, from what is in it.
pub fn ending_of(bytes: &[u8]) -> Option<&'static str> {
    match image::guess_format(bytes) {
        Ok(ImageFormat::Png) => Some("png"),
        Ok(ImageFormat::Jpeg) => Some("jpg"),
        Ok(ImageFormat::Gif) => Some("gif"),
        Ok(ImageFormat::WebP) => Some("webp"),
        _ => is_svg(bytes).then_some("svg"),
    }
}

fn is_svg(bytes: &[u8]) -> bool {
    // Many programs write a DTD into an SVG.
    let options = ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(text) = std::str::from_utf8(bytes) else { return false };
    roxmltree::Document::parse_with_options(text, options).is_ok_and(|file| file.root_element().tag_name().name() == "svg")
}

/// The images attached to a question, without the invalid ones.
pub fn attachments(value: &Value) -> Vec<String> {
    let names = value.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|name| is_image(name));
    names.take(MOST_ATTACHMENTS).map(str::to_string).collect()
}

/// The images a text shows.
pub fn images_in(markdown: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let text = markdown.to_ascii_lowercase();
    for (at, _) in text.match_indices("asset:") {
        let is_word_start = !text[..at].bytes().next_back().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_');
        let rest = &text[at + "asset:".len()..];
        let stem = rest.bytes().take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-').count();
        if is_word_start && rest[stem..].starts_with('.') {
            let extension = rest[stem + 1..].bytes().take_while(u8::is_ascii_alphanumeric).count();
            let name = &rest[..stem + 1 + extension];
            if is_image(name) {
                names.insert(name.to_string());
            }
        }
    }
    names
}

/// Every file a card needs.
pub fn references(document: &Document) -> BTreeSet<String> {
    let mut names = images_in(&document.markdown);
    let pdf = &document.extensions.get("pdf").unwrap_or(&Value::Null);
    let pages = pdf["pages"].as_array().into_iter().flatten().map(|page| &page["asset"]);
    let named = pages.chain([&document.origin["crop_asset"], &pdf["source"]["asset"]]);
    names.extend(named.filter_map(Value::as_str).filter(|name| extension(name).is_some()).map(str::to_string));
    names.extend(attachments(&document.origin["attachment_assets"]));
    names
}
