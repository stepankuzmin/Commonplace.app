//! Downloads public documents. The address comes from a person, but every redirect goes through the same checks again.
use super::{Canvas, Store, save};
use anyhow::{Context, Result, anyhow, bail, ensure};
use html5ever::{ParseOpts, driver, tendril::TendrilSink};
use scraper::{ElementRef, Html, HtmlTreeSink, Selector};
use std::{
    io::Read,
    net::{IpAddr, SocketAddr},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use url::Url;

const ELSE: &str = "Try another link or open a file instead.";
/// The whole way, with every redirect, may take this long.
const PATIENCE: Duration = Duration::from_secs(300);
const ARTICLE: usize = 25 * 1024 * 1024;
const UNREADABLE: &str = "Couldn't read the article at that address.";
/// How much of a page is read before the next look at it.
const PART: usize = 8 * 1024;
/// Browsers do not go deeper than this either.
const DEEPEST: usize = 512;

fn address(input: &str) -> Result<Url> {
    let input = input.trim();
    ensure!(!input.is_empty(), "Paste a link first.");
    let url = if input.contains("://") { Url::parse(input) } else { Url::parse(&format!("https://{input}")) }.map_err(|_| anyhow!("That is not a web address."))?;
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

/// Documents may come over both. Images load by themselves, so they come only over https.
const PAGES: &[&str] = &["http", "https"];
const IMAGES: &[&str] = &["https"];

fn target(url: &Url, schemes: &[&str], is_allowed: fn(IpAddr) -> bool) -> Result<SocketAddr> {
    ensure!(schemes.contains(&url.scheme()), "Only {} URLs can be opened.", schemes.join(" and "));
    ensure!(url.username().is_empty() && url.password().is_none(), "An address with a password in it cannot be opened.");
    let addresses = url.socket_addrs(|| None).map_err(|_| anyhow!("That site could not be found."))?;
    ensure!(addresses.iter().all(|address| is_allowed(address.ip())), "Addresses in the local network cannot be opened.");
    addresses.into_iter().min_by_key(|address| address.is_ipv6()).context("That site could not be found.")
}

struct Page {
    url: Url,
    kind: String,
    bytes: Vec<u8>,
}

fn download(url: Url, limit: usize, schemes: &[&str], is_allowed: fn(IpAddr) -> bool) -> Result<Page> {
    download_until(Instant::now() + PATIENCE, url, limit, schemes, is_allowed)
}

fn download_until(deadline: Instant, mut url: Url, limit: usize, schemes: &[&str], is_allowed: fn(IpAddr) -> bool) -> Result<Page> {
    for _ in 0..=5 {
        let endpoint = target(&url, schemes, is_allowed)?;
        let remaining = deadline.saturating_duration_since(Instant::now()).as_secs();
        ensure!(remaining > 0, "The site took too long to answer.");
        // curl connects to the address that was checked, and still asks for the name. It takes no settings, proxies, cookies or passwords from the Mac.
        let mut child = Command::new("/usr/bin/curl")
            .env_clear()
            .args(["--disable", "--silent", "--globoff", "--noproxy", "*", "--proto", "=http,https", "--connect-timeout", "15", "--speed-limit", "1", "--speed-time", "30"])
            .args(["--user-agent", "Mozilla/5.0 (compatible; Commonplace)"])
            .args(["--header", "Accept: text/html,application/pdf;q=0.9,text/plain;q=0.5,*/*;q=0.1"])
            .args(["--connect-to", &format!("::{endpoint}"), "--max-time", &remaining.to_string(), "--max-filesize", &limit.to_string()])
            .args(["--write-out", "\n%{json}", "--url", url.as_str()])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()?;
        // A server may send more than it said, so reading stops at the limit too. The rest is the line that curl adds.
        let mut bytes = vec![];
        let output = child.stdout.take().expect("it was asked for");
        let is_read = output.take(limit as u64 + 64 * 1024).read_to_end(&mut bytes);
        let is_whole = bytes.len() < limit + 64 * 1024;
        if !is_whole || is_read.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        ensure!(is_whole && status.code() != Some(63), "The file is larger than {} MB.", limit / 1024 / 1024);
        ensure!(status.success(), "{}", problem(status.code()));
        let split = bytes.iter().rposition(|byte| *byte == b'\n').context("The site didn't respond.")?;
        let info: serde_json::Value = serde_json::from_slice(&bytes[split + 1..])?;
        bytes.truncate(split);
        let status = info["http_code"].as_u64().unwrap_or_default();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            url = Url::parse(info["redirect_url"].as_str().context("The site sent an invalid redirect.")?)?;
            continue;
        }
        ensure!((200..300).contains(&status), "That page couldn't be fetched right now (HTTP {status}).");
        return Ok(Page { url, kind: info["content_type"].as_str().unwrap_or_default().to_ascii_lowercase(), bytes });
    }
    bail!("That page redirects too many times.")
}

/// What the number means with which curl ended.
fn problem(code: Option<i32>) -> String {
    match code {
        Some(6 | 7) => "The site could not be reached. Check your connection.".into(),
        Some(28) => "The site took too long to answer.".into(),
        Some(35 | 51 | 58 | 60) => "The site has no valid certificate, so it was not opened.".into(),
        code => format!("That page couldn't be fetched right now (curl {}).", code.unwrap_or(-1)),
    }
}

pub(crate) fn fetch_image(url: &Url) -> Result<Vec<u8>> {
    fetch_image_until(Instant::now() + PATIENCE, url)
}

pub(crate) fn fetch_image_until(deadline: Instant, url: &Url) -> Result<Vec<u8>> {
    Ok(download_until(deadline, url.clone(), 20 * 1024 * 1024, IMAGES, public)?.bytes)
}

pub fn open(store: &Store, input: &str, say: &dyn Fn(String)) -> Result<Canvas> {
    fetch(store, input, say).map_err(|error| if input.trim().is_empty() { error } else { anyhow!("{error:#} {ELSE}") })
}

/// Reads a page as Markdown without keeping it: its title and its text.
pub fn read(input: &str) -> Result<(String, String)> {
    let Page { url, kind, bytes } = download(address(input)?, ARTICLE, PAGES, public)?;
    ensure!(!kind.starts_with("application/pdf") && !bytes.starts_with(b"%PDF"), "This is a PDF. The person can open it as a canvas.");
    let canvas = article(&String::from_utf8_lossy(&bytes), &url)?;
    let text = canvas.document(&canvas.root_id).map(|document| document.markdown.clone()).unwrap_or_default();
    Ok((canvas.title, text))
}

fn fetch(store: &Store, input: &str, say: &dyn Fn(String)) -> Result<Canvas> {
    let Page { url, kind, bytes } = download(address(input)?, crate::pdf::MAX_BYTES, PAGES, public)?;
    if kind.starts_with("application/pdf") || url.path().to_ascii_lowercase().ends_with(".pdf") || bytes.starts_with(b"%PDF") {
        return crate::pdf::import_pdf(store, bytes, crate::pdf::Name { title: &name(&url), fallback: "", label: "downloaded PDF", id: None }, Some(url.as_str()), |page, pages| say(format!("Preparing page {page} of {pages}…")));
    }
    ensure!(bytes.len() <= ARTICLE, "The page is larger than {} MB.", ARTICLE / 1024 / 1024);
    save(store, article(&String::from_utf8_lossy(&bytes), &url)?)
}

/// What no reader wants to see in the text.
fn is_furniture(tag: &str) -> bool {
    matches!(tag, "script" | "style" | "noscript" | "template" | "nav" | "header" | "footer" | "form" | "iframe" | "svg")
}

/// The words in an element, without markup.
fn words(node: ElementRef<'_>) -> String {
    fn collect(node: ElementRef<'_>, depth: usize, out: &mut String) {
        for child in node.children() {
            if let Some(text) = child.value().as_text() {
                out.push_str(text);
            } else if let Some(element) = ElementRef::wrap(child).filter(|element| depth < 128 && !is_furniture(element.value().name())) {
                collect(element, depth + 1, out);
            }
        }
    }
    let mut out = String::new();
    collect(node, 0, &mut out);
    clean(&out)
}

/// The last part of the address, in words.
fn name(url: &Url) -> String {
    let last = url.path().trim_end_matches('/').rsplit('/').next().filter(|part| !part.is_empty()).and_then(super::decode);
    let last = last.or_else(|| url.host_str().map(str::to_string)).unwrap_or_else(|| "Web Document".into());
    clean(&last.replace(['-', '_'], " "))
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
                tag if is_furniture(tag) => (),
                "br" => out.push('\n'),
                "img" => out.push_str(&image(el, base).unwrap_or_default()),
                "a" => {
                    let text = words(el);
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
                let text = words(child);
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
            "article" | "main" | "section" | "div" | "body" | "ul" | "ol" | "figure" => {
                blocks(child, base, depth + 1, out);
                // Without an empty line, the paragraph after a list would belong to its last point.
                if out.ends_with('\n') && !out.ends_with("\n\n") {
                    out.push('\n');
                }
            }
            _ => (),
        }
    }
}

/// Reads a page a part at a time, because the work for each element grows with the number of elements around it.
fn parse(mut html: &str) -> Result<Html> {
    let mut parser = driver::parse_document(HtmlTreeSink::new(Html::new_document()), ParseOpts::default());
    while !html.is_empty() {
        let (part, rest) = html.split_at(html.floor_char_boundary(PART));
        parser.process(part.into());
        let around = parser.tokenizer.sink.sink.0.borrow().tree.nodes().next_back().map_or(0, |last| last.ancestors().count());
        ensure!(around <= DEEPEST, UNREADABLE);
        html = rest;
    }
    Ok(parser.finish())
}

fn article(html: &str, base: &Url) -> Result<Canvas> {
    let document = parse(html)?;
    let first = |selector| document.select(&Selector::parse(selector).unwrap()).next();
    let title = first("meta[property='og:title']")
        .and_then(|el| el.attr("content"))
        .map(clean)
        .filter(|s| !s.is_empty())
        .or_else(|| ["h1", "title"].into_iter().filter_map(first).map(|el| clean(&el.text().collect::<String>())).find(|s| !s.is_empty()));
    let root = ["article", "main", ".ltx_document", "#content", "body"].into_iter().find_map(first).context(UNREADABLE)?;
    let mut markdown = title.as_ref().map(|title| format!("# {title}\n\n")).unwrap_or_default();
    blocks(root, base, 0, &mut markdown);
    let text = markdown.trim().replace(['#', '*', '_', '`', '>', '-', '[', ']', '(', ')'], "");
    ensure!(text.trim().encode_utf16().count() >= 80 || markdown.contains("!["), UNREADABLE);
    Ok(Canvas::new(&title.unwrap_or_else(|| name(base)), &format!("{}\n", markdown.trim()), Some(base.as_str())))
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restrict_every_hop_to_public_web_servers() {
        for raw in ["file:///etc/hosts", "http://127.1", "http://[::1]", "https://[::ffff:10.0.0.1]", "http://169.254.169.254", "http://user:pass@example.com"]
        {
            assert!(target(&Url::parse(raw).unwrap(), PAGES, public).is_err(), "{raw}");
        }
        assert_eq!(address("arxiv.org/pdf/2412.01234.pdf").unwrap().as_str(), "https://ar5iv.labs.arxiv.org/html/2412.01234");
    }

    /// Answers each request with the next text and returns what was asked.
    fn serve(answers: Vec<String>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let serving = std::thread::spawn(move || {
            let answer = |answer: String| {
                let (mut client, _) = server.accept().unwrap();
                let mut request = [0; 4096];
                let length = client.read(&mut request).unwrap();
                let _ = client.write_all(answer.as_bytes());
                String::from_utf8_lossy(&request[..length]).to_lowercase()
            };
            answers.into_iter().map(answer).collect()
        });
        (port, serving)
    }

    #[test]
    fn a_page_cannot_lead_into_the_local_network_or_get_a_cookie_back() {
        // The server of the test is in the local network itself, so only its own address is let through.
        let but_loopback = |ip: IpAddr| public(ip) || ip.is_loopback();
        let away = "HTTP/1.1 302 Found\r\nLocation: http://192.168.0.1/secret\r\nContent-Length: 0\r\n\r\n".to_string();
        let here = "HTTP/1.1 302 Found\r\nLocation: /two\r\nSet-Cookie: a=b\r\nContent-Length: 0\r\n\r\n".to_string();
        let page = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 5\r\n\r\nhello".to_string();
        let (port, serving) = serve(vec![here, page.clone(), away, page]);
        let start = Url::parse(&format!("http://127.0.0.1:{port}/one")).unwrap();
        let found = download(start.clone(), 100, PAGES, but_loopback).unwrap();
        assert_eq!((found.url.path(), found.kind.as_str(), found.bytes.as_slice()), ("/two", "text/html", b"hello".as_slice()));
        assert!(download(start.clone(), 100, PAGES, but_loopback).err().unwrap().to_string().contains("local network"));
        assert!(download(start.clone(), 4, PAGES, but_loopback).err().unwrap().to_string().contains("larger"));
        assert!(download(start.clone(), 100, PAGES, public).is_err());
        assert!(download(start, 100, IMAGES, but_loopback).err().unwrap().to_string().contains("Only https"));
        let requests = serving.join().unwrap();
        assert!(requests.iter().all(|request| !request.contains("cookie:") && !request.contains("authorization:")));
        assert!(requests.iter().all(|request| request.contains("\r\nuser-agent: mozilla/5.0 (compatible; commonplace)\r\n")), "{requests:?}");
    }

    #[test]
    fn a_site_that_says_nothing_is_left_at_the_deadline() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}/a.png", server.local_addr().unwrap())).unwrap();
        let start = Instant::now();
        let error = download_until(start + Duration::from_millis(2500), url, 100, PAGES, |_| true).err().unwrap();
        assert!(error.to_string().contains("too long") && start.elapsed() < Duration::from_secs(10), "{error} after {:?}", start.elapsed());
    }

    #[test]
    fn a_page_with_millions_of_elements_inside_each_other_is_refused_at_once() {
        let text = "Word ".repeat(30);
        let page = |count: usize| format!("{}<p>{text}</p>", "<div>".repeat(count));
        assert!(parse(&page(400)).is_ok());
        assert_eq!(parse(&page(5_000_000)).err().unwrap().to_string(), UNREADABLE);
        // Many elements beside each other are fine, even when nothing closes them.
        assert!(parse(&format!("<ul>{}</ul>", "<li>é".repeat(5000))).is_ok());
    }

    #[test]
    fn a_paragraph_after_a_list_stands_alone() {
        let body = format!("<article><ul><li>One</li><li>Two</li></ul><p>{}</p></article>", "Word ".repeat(30));
        let canvas = article(&body, &Url::parse("https://example.org/a_b-c").unwrap()).unwrap();
        assert!(canvas.document(&canvas.root_id).unwrap().markdown.starts_with("- One\n- Two\n\nWord"));
        assert_eq!(canvas.title, "a b c");
    }

    #[test]
    fn article_preserves_links_and_images_without_page_chrome_or_scripts() {
        let url = Url::parse("https://example.org/news/story").unwrap();
        let body = r#"<title>Page title</title><article><nav><p>Skip</p></nav><h1>Title</h1><p>A <script>no</script><a href='../item'>link</a></p><img data-src='pic.png' alt='Image'></article>"#;
        let canvas = article(body, &url).unwrap();
        assert_eq!(canvas.title, "Title");
        assert_eq!(
            canvas.document(&canvas.root_id).unwrap().markdown,
            "# Title\n\n# Title\n\nA [link](https://example.org/item)\n\n![Image](https://example.org/news/pic.png)\n"
        );
        assert!(article("<p>Short</p>", &url).is_err());
    }
}
