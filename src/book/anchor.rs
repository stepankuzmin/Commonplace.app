//! Where in a document a question was asked, and the address that relative links start from.

use serde_json::{Map, Value, json};
use url::Url;

/// A JSON number, written without a fraction when it has none.
pub fn number(value: f64) -> Value {
    if value.fract() == 0. && value.abs() < 9e15 { json!(value as i64) } else { json!(value) }
}

/// Checks and cleans an anchor. Returns none when it points nowhere.
pub fn normalize(anchor: &Value) -> Option<Value> {
    let raw = anchor.as_object()?;
    if let Some(block) = raw.get("block") {
        return normalize_block(block).map(|block| json!({ "block": block }));
    }
    let offset = |name: &str| raw.get(name).and_then(Value::as_f64).unwrap_or(0.);
    let start = offset("offset_start").max(0.);
    let end = if offset("offset_end") == 0. { start } else { offset("offset_end").max(start) };
    let mut out = Map::new();
    out.insert("offset_start".into(), number(start));
    out.insert("offset_end".into(), number(end));
    if let Some(pdf) = raw.get("pdf").and_then(normalize_pdf) {
        out.insert("pdf".into(), pdf);
    }
    Some(out.into())
}

fn normalize_block(block: &Value) -> Option<Value> {
    let id = block["block_id"].as_str()?.trim();
    let text: String = block["selected_text"].as_str()?.trim().chars().take(2000).collect();
    let is_id = (1..=80).contains(&id.len()) && id.as_bytes()[0].is_ascii_alphanumeric() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    (is_id && !text.is_empty()).then(|| json!({ "block_id": id, "selected_text": text }))
}

/// Places in a PDF: for each page, the corners of the marked areas in points of the page.
pub fn normalize_pdf(pdf: &Value) -> Option<Value> {
    let raw = pdf.as_object()?;
    let kind = raw.get("kind")?.as_str().filter(|kind| ["text", "region"].contains(kind))?;
    let hash = raw.get("source_sha256")?.as_str()?.to_lowercase();
    let fragments = raw.get("fragments")?.as_array()?;
    let is_hash = hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit());
    if raw.get("version")?.as_f64()? != 2. || !is_hash || !(1..=100).contains(&fragments.len()) {
        return None;
    }
    let mut count = 0;
    let fragments = fragments.iter().map(|fragment| {
        let page = fragment["page"].as_f64()?.floor();
        let quads = fragment["quads"].as_array().filter(|quads| page > 0. && !quads.is_empty())?;
        let quads = quads.iter().map(|quad| {
            count += 1;
            let corners = quad.as_array().filter(|corners| corners.len() == 4 && count <= 5000)?;
            let corners: Vec<[f64; 2]> = corners.iter().map(corner).collect::<Option<_>>()?;
            let area: f64 = (0..4).map(|i| (corners[i], corners[(i + 1) % 4])).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.;
            (area.abs() >= 1e-8).then(|| Value::from(corners.iter().map(|[x, y]| json!([number(*x), number(*y)])).collect::<Vec<_>>()))
        });
        Some(json!({ "page": number(page), "quads": quads.collect::<Option<Vec<_>>>()? }))
    });
    Some(json!({ "version": 2, "source_sha256": hash, "kind": kind, "fragments": fragments.collect::<Option<Vec<_>>>()? }))
}

fn corner(point: &Value) -> Option<[f64; 2]> {
    let [x, y] = point.as_array()?.as_slice() else { return None };
    let round = |value: &Value| value.as_f64().filter(|value| value.abs() <= 1e7).map(|value| (value * 10000. + 0.5).floor() / 10000.);
    Some([round(x)?, round(y)?])
}

/// An http address without a name and password, or none.
pub fn web_address(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    let is_plain = url.username().is_empty() && url.password().is_none();
    (matches!(url.scheme(), "http" | "https") && is_plain).then(|| url.to_string())
}

/// The address a document gives for itself between `---` lines at its start.
pub fn address_in_frontmatter(markdown: &str) -> Option<String> {
    let mut lines = markdown.trim_start_matches('\u{feff}').lines();
    let is_fence = |line: &str| line.strip_prefix("---").is_some_and(|rest| rest.trim_matches([' ', '\t']).is_empty());
    if !is_fence(lines.next()?) {
        return None;
    }
    let mut entries: Vec<(String, String)> = vec![];
    let mut is_closed = false;
    for line in lines {
        if is_fence(line) {
            is_closed = true;
            break;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let key = key.trim_end_matches([' ', '\t']).to_ascii_lowercase();
        let is_key = key.bytes().next().is_some_and(|b| b.is_ascii_lowercase() || b == b'_') && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if is_key && !entries.iter().any(|(known, _)| *known == key) {
            entries.push((key, unquote(value.trim())));
        }
    }
    let known = ["base_url", "canonical", "canonical_url", "source_url", "url", "source"];
    let addresses = known.iter().filter_map(|key| entries.iter().find(|(name, _)| name == key)).filter_map(|(_, value)| web_address(value));
    if is_closed { addresses.into_iter().next() } else { None }
}

fn unquote(value: &str) -> String {
    let inside = |mark: char| value.strip_prefix(mark).and_then(|rest| rest.strip_suffix(mark));
    let plain = match (inside('"'), inside('\'')) {
        (Some(text), _) => serde_json::from_str(value).unwrap_or_else(|_| text.to_string()),
        (_, Some(text)) => text.replace("''", "'"),
        _ => value.to_string(),
    };
    let plain = plain.trim();
    plain.strip_prefix('<').and_then(|rest| rest.strip_suffix('>')).unwrap_or(plain).trim().to_string()
}

/// The full address of a link or an image in a document.
pub fn resolve(address: &str, base: Option<&str>, is_image: bool) -> String {
    let has_scheme = address.split_once(':').is_some_and(|(scheme, _)| {
        scheme.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()) && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    });
    let base = base.filter(|_| !has_scheme && !address.starts_with('#')).and_then(|base| Url::parse(base).ok());
    let full = base.and_then(|base| base.join(address).ok()).map_or(address.to_string(), |url| url.to_string());
    if is_image { github_file(&full).unwrap_or(full) } else { full }
}

/// GitHub shows a page around an image, so this finds the image itself.
fn github_file(address: &str) -> Option<String> {
    let url = Url::parse(address).ok().filter(|url| url.scheme() == "https" && url.host_str() == Some("github.com"))?;
    let parts: Vec<&str> = url.path().split('/').filter(|part| !part.is_empty()).collect();
    let [owner, repository, "blob" | "raw", branch, path @ ..] = parts.as_slice() else { return None };
    (!path.is_empty()).then(|| format!("https://raw.githubusercontent.com/{owner}/{repository}/{branch}/{}", path.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_can_name_its_own_address() {
        let text = "---\ntitle: x\nurl: \"https://a.b/c d\"\ncanonical: 'ftp://no'\n---\ntext";
        assert_eq!(address_in_frontmatter(text).as_deref(), Some("https://a.b/c%20d"));
        assert_eq!(address_in_frontmatter("---\nurl: https://a.b\ntext"), None, "the block is never closed");
        assert_eq!(web_address("https://user:pass@a.b"), None);
    }

    #[test]
    fn relative_links_start_from_the_documents_address() {
        let base = Some("https://github.com/o/r/blob/main/docs/a.md");
        assert_eq!(resolve("b.md", base, false), "https://github.com/o/r/blob/main/docs/b.md");
        assert_eq!(resolve("../x.png", base, true), "https://raw.githubusercontent.com/o/r/main/x.png");
        assert_eq!((resolve("#part", base, false), resolve("mailto:a@b", base, false)), ("#part".into(), "mailto:a@b".into()));
    }
}
