//! Finds blocks that show pictures from the web. A block that hides one from this search only never loads it:
//! what is found decides whether there is a button, and without a click the web view refuses all addresses.

use scraper::Html;

/// Whether an address leads to the web. Pictures load over https only.
pub fn is_web(address: &str) -> bool {
    url::Url::parse(address).is_ok_and(|url| url.scheme() == "https")
}

/// Whether HTML, CSS or SVG shows a picture from the web.
pub fn in_page(source: &str) -> bool {
    // Most pages have no address at all.
    if !source.contains("//") {
        return false;
    }
    let page = Html::parse_fragment(source);
    page.root_element().descendent_elements().any(|element| {
        let picture = match element.value().name().to_ascii_lowercase().as_str() {
            "img" | "source" | "input" => &["src", "srcset"][..],
            "image" | "feimage" => &["href"],
            "video" => &["poster"],
            _ => &[],
        };
        let in_attributes = element.value().attrs.iter().any(|(name, value)| match &*name.local {
            "style" => in_styles(value),
            // A list of addresses. Data has commas and slashes of its own.
            "srcset" if picture.contains(&"srcset") => value.split_ascii_whitespace().filter(|part| !part.starts_with("data:")).flat_map(|part| part.split(',')).any(is_remote),
            name if picture.contains(&name) => is_remote(value.trim()),
            _ => false,
        });
        in_attributes || (element.value().name() == "style" && in_styles(&element.text().collect::<String>()))
    })
}

/// An address in a block. The page of the original has an address with https, so `//site` means that too.
fn is_remote(address: &str) -> bool {
    address.starts_with("//") || address.get(..8).is_some_and(|start| start.eq_ignore_ascii_case("https://"))
}

fn in_styles(css: &str) -> bool {
    let css = css.to_ascii_lowercase();
    css.split(['{', '}', ';']).filter(|rule| {
        let rule = rule.trim();
        // Fonts and other styles are not pictures, and the web view refuses them.
        !rule.starts_with("@import") && !rule.starts_with("src:")
    }).any(|rule| ["url(", "image-set("].iter().any(|start| rule.match_indices(start).any(|(at, _)| is_remote(rule[at + start.len()..].trim_start_matches([' ', '"', '\''])))))
}

/// Whether a diagram shows a picture from the web, as in `A@{ img: "https://…" }`.
pub fn in_diagram(source: &str) -> bool {
    source.match_indices("img").any(|(at, name)| {
        let value = source[at + name.len()..].trim_start_matches(['"', ' ']).strip_prefix(':');
        value.is_some_and(|value| is_remote(value.trim_start_matches([' ', '"', '\''])))
    })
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
        assert!(in_page(page), "{page}");
    }
    let without = ["<a href='https://e.org'>https://e.org/a.png</a>", "<img src='data:image/png;base64,//8='>", "<img src=x.png>", "<style>@import url(https://e.org/a.css);@font-face{src:url(https://e.org/f)}</style>", "<img src='http://e.org/a.png'>"];
    for page in without {
        assert!(!in_page(page), "{page}");
    }
    assert!(in_diagram("flowchart TD\nA@{ img: \"https://e.org/a.png\", label: \"x\" }") && !in_diagram("graph LR\nA[\"img at https://e.org\"]"));
    assert!(is_web("https://e.org/a.png") && !is_web("http://e.org/a.png") && !is_web("asset:a.png") && !is_web("/a.png"));
}
