//! Finds blocks that show pictures from the web. A block that hides one from this search only never loads it:
//! what is found decides whether there is a button, and without a click the web view refuses all addresses.

use scraper::Html;

/// Whether an address leads to the web. Pictures load over https only.
pub fn is_web(address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|url| url.scheme() == "https")
}

/// The site of a picture. `//site` means https too.
pub fn site(address: &str) -> Option<String> {
    let url = if address.starts_with("//") { url::Url::parse(&format!("https:{address}")) } else { url::Url::parse(address) };
    url.ok()?.host_str().map(str::to_string)
}

/// Names sites for the person, such as "a.example, b.example, c.example and 3 more".
pub fn names(sites: &[String]) -> String {
    const MOST: usize = 3;
    const LONGEST: usize = 40;
    // The end of a long name says whose site it is.
    let cut = |site: &String| match site.len().checked_sub(LONGEST) {
        Some(extra @ 1..) => format!("…{}", site[site.ceil_char_boundary(extra + 1)..].trim_start_matches('.')),
        _ => site.clone(),
    };
    let mut names: Vec<String> = sites.iter().take(MOST).map(cut).collect();
    if sites.len() > MOST {
        names.push(format!("{} more", sites.len() - MOST));
    }
    match names.pop() {
        None => "an unknown site".into(),
        Some(last) if names.is_empty() => last,
        Some(last) => format!("{} and {last}", names.join(", ")),
    }
}

/// The pictures from the web that HTML, CSS or SVG shows, by their addresses.
pub fn in_page(source: &str) -> Vec<String> {
    // Most pages have no address at all.
    if !source.contains("//") {
        return vec![];
    }
    let page = Html::parse_fragment(source);
    let pictures = page.root_element().descendent_elements().flat_map(|element| {
        let picture = match element.value().name().to_ascii_lowercase().as_str() {
            "img" | "source" | "input" => &["src", "srcset"][..],
            "image" | "feimage" => &["href"],
            "video" => &["poster"],
            _ => &[],
        };
        let in_attributes = element.value().attrs.iter().flat_map(|(name, value)| match &*name.local {
            "style" => in_styles(value),
            // A list of addresses. Data has commas and slashes of its own.
            "srcset" if picture.contains(&"srcset") => value.split_ascii_whitespace().filter(|part| !part.starts_with("data:")).flat_map(|part| part.split(',')).filter(|part| is_remote(part)).map(str::to_string).collect(),
            name if picture.contains(&name) && is_remote(value.trim()) => vec![value.trim().to_string()],
            _ => vec![],
        });
        let in_text = if element.value().name() == "style" { in_styles(&element.text().collect::<String>()) } else { vec![] };
        in_attributes.chain(in_text).collect::<Vec<_>>()
    });
    pictures.collect()
}

/// An address in a block. `//site` means https too.
fn is_remote(address: &str) -> bool {
    address.starts_with("//") || address.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("https://"))
}

/// The address that a value begins with, if it leads to the web.
fn first(value: &str) -> Option<String> {
    let value = value.trim_start_matches([' ', '"', '\'']);
    is_remote(value).then(|| value.split(['"', '\'', ')', ' ', ',', '}', '\n']).next().unwrap_or_default().to_string())
}

fn in_styles(css: &str) -> Vec<String> {
    let lower = css.to_ascii_lowercase();
    let rules = lower.split(['{', '}', ';']).filter(|rule| {
        let rule = rule.trim();
        // Fonts and other styles are not pictures, and the web view refuses them.
        !rule.starts_with("@import") && !rule.starts_with("src:")
    });
    let pictures = rules.flat_map(|rule| {
        // The address itself keeps its letters.
        let from = rule.as_ptr() as usize - lower.as_ptr() as usize;
        let own = &css[from..from + rule.len()];
        let single = rule.match_indices("url(").filter_map(|(at, start)| first(&own[at + start.len()..])).collect::<Vec<_>>();
        // A set has several, each between quotes.
        let sets = rule.match_indices("image-set(").flat_map(|(at, start)| own[at + start.len()..].split(['"', '\'']).filter_map(first));
        single.into_iter().chain(sets).collect::<Vec<_>>()
    });
    pictures.collect()
}

/// The pictures from the web that a diagram shows, as in `A@{ img: "https://…" }`, by their addresses.
pub fn in_diagram(source: &str) -> Vec<String> {
    source.match_indices("img").filter_map(|(at, name)| first(source[at + name.len()..].trim_start_matches(['"', ' ']).strip_prefix(':')?)).collect()
}

#[test]
fn pictures_from_the_web_are_found_in_blocks() {
    let pages = [
        "<img src='https://e.org/a.png'>",
        "<p><IMG SRC=//e.org/a.png>",
        "<img srcset='a.png 1x, https://e.org/a.png 2x'>",
        "<svg><image href='https://e.org/a.png'/></svg>",
        "<svg><image xlink:href='https://e.org/a.png'/></svg>",
        "<style>p:hover{color:red;background:URL( 'https://e.org/a.png' )}</style>",
        "<p style=\"background:image-set('https://e.org/a.png' 1x)\">x",
    ];
    for page in pages {
        assert_eq!(in_page(page).iter().filter_map(|address| site(address)).collect::<Vec<_>>(), ["e.org"], "{page}");
    }
    let without = ["<a href='https://e.org'>https://e.org/a.png</a>", "<img src='data:image/png;base64,//8='>", "<img src=x.png>", "<style>@import url(https://e.org/a.css);@font-face{src:url(https://e.org/f)}</style>", "<img src='http://e.org/a.png'>"];
    for page in without {
        assert!(in_page(page).is_empty(), "{page}");
    }
    assert_eq!(in_page("<style>P{BACKGROUND:URL(https://e.org/A.png)}</style>"), ["https://e.org/A.png"], "a site may tell large letters from small ones");
    assert_eq!(in_page("<p style=\"background:image-set('https://e.org/a.png' 1x, 'https://f.org/a.png' 2x)\">x"), ["https://e.org/a.png", "https://f.org/a.png"]);
    assert!(in_diagram("flowchart TD\nA@{ img: \"https://e.org/a.png\", label: \"x\" }") == ["https://e.org/a.png"] && in_diagram("graph LR\nA[\"img at https://e.org\"]").is_empty());
    assert!(is_web("https://e.org/a.png") && !is_web("http://e.org/a.png") && !is_web("asset:a.png") && !is_web("/a.png"));
}
