//! Download public documents directly. Each redirect goes through the same address check.
use super::{Hole, Store, save};
use anyhow::{Context, Result, bail, ensure};
use scraper::{ElementRef, Html, Selector};
use std::{
    net::{IpAddr, SocketAddr},
    process::Command,
    time::{Duration, Instant},
};
use url::Url;

fn address(input: &str) -> Result<Url> {
    let input = input.trim();
    ensure!(!input.is_empty(), "Enter a URL first.");
    let url = if input.contains("://") { Url::parse(input)? } else { Url::parse(&format!("https://{input}"))? };
    if matches!(url.host_str(), Some("arxiv.org" | "www.arxiv.org")) {
        let path = url.path();
        if let Some(id) = path.strip_prefix("/abs/").or_else(|| path.strip_prefix("/pdf/")) {
            let id = id.trim_end_matches(".pdf");
            if !id.is_empty() && !id.contains('/') {
                return Ok(Url::parse(&format!("https://ar5iv.labs.arxiv.org/html/{id}"))?);
            }
        }
    }
    Ok(url)
}

fn public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            !v4.is_private()
                && !v4.is_loopback()
                && !v4.is_link_local()
                && !v4.is_documentation()
                && !matches!(v4.octets(), [0 | 224..=255, ..] | [100, 64..=127, ..] | [192, 0, 0, _] | [198, 18..=19, ..])
        }
        IpAddr::V6(v6) => matches!(v6.segments()[0], 0x2000..=0x3fff) && !matches!(v6.segments(), [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..]),
    }
}

fn target(url: &Url) -> Result<SocketAddr> {
    ensure!(
        matches!(url.scheme(), "http" | "https") && url.username().is_empty() && url.password().is_none(),
        "Use a public http or https address without credentials."
    );
    let addresses = url.socket_addrs(|| None)?;
    ensure!(addresses.iter().all(|a| public(a.ip())), "Local network addresses cannot be opened.");
    addresses.into_iter().min_by_key(|a| a.is_ipv6()).context("No address found for that site.")
}

fn download(mut url: Url, limit: usize) -> Result<(Url, String, Vec<u8>)> {
    let deadline = Instant::now() + Duration::from_secs(30);
    for _ in 0..=5 {
        let endpoint = target(&url)?;
        let remaining = deadline.saturating_duration_since(Instant::now()).as_secs();
        ensure!(remaining > 0, "The request timed out.");
        // Pin the checked IP, keeping the URL hostname for TLS. Do not inherit credentials, proxy or cookie settings.
        let output = Command::new("/usr/bin/curl")
            .env_clear()
            .args(["--disable", "--silent", "--globoff", "--noproxy", "*", "--proto", "=http,https", "--connect-to"])
            .arg(format!("::{endpoint}"))
            .arg("--max-time")
            .arg(remaining.to_string())
            .arg("--max-filesize")
            .arg(limit.to_string())
            .args(["--write-out", "\n%{json}", "--url", url.as_str()])
            .output()?;
        ensure!(output.status.success(), "The download failed (curl error {}).", output.status.code().unwrap_or(-1));
        let mut bytes = output.stdout;
        let split = bytes.iter().rposition(|b| *b == b'\n').context("Missing response status.")?;
        let info: serde_json::Value = serde_json::from_slice(&bytes[split + 1..])?;
        bytes.truncate(split);
        ensure!(bytes.len() <= limit, "The download exceeds the size limit.");
        let status = info["http_code"].as_u64().unwrap_or_default();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            url = Url::parse(info["redirect_url"].as_str().context("Missing redirect address.")?)?;
            continue;
        }
        ensure!((200..300).contains(&status), "The site returned HTTP {status}.");
        return Ok((url, info["content_type"].as_str().unwrap_or_default().to_ascii_lowercase(), bytes));
    }
    bail!("Too many redirects.")
}

pub(crate) fn fetch_image(url: &Url) -> Result<Vec<u8>> {
    let (_, _, bytes) = download(url.clone(), 20 * 1024 * 1024)?;
    Ok(bytes)
}

pub fn open(store: &Store, input: &str) -> Result<Hole> {
    let (url, kind, bytes) = download(address(input)?, crate::pdf::MAX_BYTES)?;
    if kind.starts_with("application/pdf") || url.path().to_ascii_lowercase().ends_with(".pdf") || bytes.starts_with(b"%PDF") {
        return crate::pdf::import_pdf(store, bytes, &name(&url), Some(url.as_str()));
    }
    ensure!(bytes.len() <= 25 * 1024 * 1024, "The article exceeds 25 MB.");
    save(store, article(&String::from_utf8_lossy(&bytes), &url)?)
}

fn name(url: &Url) -> String {
    url.path().trim_end_matches('/').rsplit('/').next().filter(|s| !s.is_empty()).or_else(|| url.host_str()).unwrap_or("Web Document").replace(['-', '_'], " ")
}

fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn link(value: Option<&str>, base: &Url) -> Option<Url> {
    base.join(value?).ok().filter(|url| matches!(url.scheme(), "http" | "https"))
}

fn image(node: ElementRef<'_>, base: &Url) -> Option<String> {
    let src = link(node.attr("src").or_else(|| node.attr("data-src")), base)?;
    Some(format!("![{}]({src})", clean(node.attr("alt").unwrap_or("image"))))
}

fn inline(node: ElementRef<'_>, base: &Url, depth: usize, out: &mut String) {
    if depth > 128 {
        return;
    }
    for child in node.children() {
        if let Some(text) = child.value().as_text() {
            out.push_str(text);
        } else if let Some(el) = ElementRef::wrap(child) {
            match el.value().name() {
                "script" | "style" | "noscript" | "template" | "nav" | "header" | "footer" | "form" | "iframe" | "svg" => (),
                "br" => out.push('\n'),
                "img" => out.push_str(&image(el, base).unwrap_or_default()),
                "a" => {
                    let text = clean(&el.text().collect::<String>());
                    if let Some(url) = link(el.attr("href"), base).filter(|_| !text.is_empty()) {
                        out.push_str(&format!("[{text}]({url})"));
                    } else {
                        out.push_str(&text);
                    }
                }
                _ => inline(el, base, depth + 1, out),
            }
        }
    }
}

fn blocks(node: ElementRef<'_>, base: &Url, depth: usize, out: &mut String) {
    if depth > 128 {
        return;
    }
    for child in node.child_elements() {
        let tag = child.value().name();
        match tag {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let text = clean(&child.text().collect::<String>());
                if !text.is_empty() {
                    out.push_str(&format!("{} {text}\n\n", "#".repeat(usize::from(tag.as_bytes()[1] - b'0'))));
                }
            }
            "img" => {
                if let Some(image) = image(child, base) {
                    out.push_str(&format!("{image}\n\n"));
                }
            }
            "li" | "p" | "blockquote" | "figcaption" | "pre" => {
                let mut text = String::new();
                inline(child, base, 0, &mut text);
                let text = clean(&text);
                if text.is_empty() {
                    continue;
                }
                match tag {
                    "li" => out.push_str(&format!("- {text}\n")),
                    "blockquote" => out.push_str(&format!("> {text}\n\n")),
                    _ => out.push_str(&format!("{text}\n\n")),
                }
            }
            "article" | "main" | "section" | "div" | "body" | "ul" | "ol" | "figure" => blocks(child, base, depth + 1, out),
            _ => (),
        }
    }
}

fn article(html: &str, base: &Url) -> Result<Hole> {
    let document = Html::parse_document(html);
    let first = |selector| document.select(&Selector::parse(selector).unwrap()).next();
    let title = first("meta[property='og:title']")
        .and_then(|el| el.attr("content"))
        .map(clean)
        .filter(|s| !s.is_empty())
        .or_else(|| ["h1", "title"].into_iter().filter_map(first).map(|el| clean(&el.text().collect::<String>())).find(|s| !s.is_empty()));
    let root = ["article", "main", ".ltx_document", "#content", "body"].into_iter().find_map(first).context("No article found.")?;
    let mut markdown = title.as_ref().map(|title| format!("# {title}\n\n")).unwrap_or_default();
    blocks(root, base, 0, &mut markdown);
    let text = markdown.trim().replace(['#', '*', '_', '`', '>', '-', '[', ']', '(', ')'], "");
    ensure!(text.trim().encode_utf16().count() >= 80 || markdown.contains("!["), "Could not extract readable article content from that URL.");
    Ok(Hole::new(&title.unwrap_or_else(|| name(base)), &format!("{}\n", markdown.trim()), Some(base.as_str())))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restrict_every_hop_to_public_web_servers() {
        for raw in ["file:///etc/hosts", "http://127.1", "http://[::1]", "https://[::ffff:10.0.0.1]", "http://169.254.169.254", "http://user:pass@example.com"]
        {
            assert!(target(&Url::parse(raw).unwrap()).is_err(), "{raw}");
        }
        assert_eq!(address("arxiv.org/pdf/2412.01234.pdf").unwrap().as_str(), "https://ar5iv.labs.arxiv.org/html/2412.01234");
    }

    #[test]
    fn article_preserves_links_and_images_without_page_chrome_or_scripts() {
        let url = Url::parse("https://example.org/news/story").unwrap();
        let body = r#"<title>Page title</title><article><nav><p>Skip</p></nav><h1>Title</h1><p>A <script>no</script><a href='../item'>link</a></p><img data-src='pic.png' alt='Image'></article>"#;
        let hole = article(body, &url).unwrap();
        assert_eq!(hole.title, "Title");
        assert_eq!(
            hole.node(&hole.root_id).unwrap().markdown,
            "# Title\n\n# Title\n\nA [link](https://example.org/item)\n\n![Image](https://example.org/news/pic.png)\n"
        );
        assert!(article("<p>Short</p>", &url).is_err());
    }
}
