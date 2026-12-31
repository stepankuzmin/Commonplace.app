//! Lets a text show its pictures without the web, for a page that somebody else opens.

use super::{markdown::{OPTIONS, image_address}, remote};
use crate::book::blocks;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::ops::Range;

/// A picture that was downloaded.
pub struct Picture {
    /// The name of its file in the canvas.
    pub name: String,
    /// The same picture as an address with its data, for a block that knows no files.
    pub data: String,
}

/// Puts the pictures that `find` knows into the text, by their addresses. The words and their places stay the same.
pub fn embed<'a>(markdown: &str, base: Option<&str>, find: impl Fn(&str) -> Option<&'a Picture>) -> String {
    let mut changes: Vec<(Range<usize>, String)> = vec![];
    let mut image = None;
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { dest_url, title, .. }) if image.is_none() => image = Some((dest_url, title, String::new(), range)),
            Event::Text(words) | Event::Code(words) => image.iter_mut().for_each(|(_, _, alt, _)| *alt += &words),
            Event::End(TagEnd::Image) if image.as_ref().is_some_and(|(.., whole)| *whole == range) => {
                let (address, title, alt, _) = image.take().expect("it has begun");
                let Some(picture) = image_address(&address, base).and_then(|address| find(&address)) else { continue };
                let alt = alt.replace(['[', ']', '\\', '\n'], " ");
                let title = if title.is_empty() { String::new() } else { format!(" \"{}\"", title.replace(['"', '\\', '\n'], " ")) };
                changes.push((range, format!("![{alt}](asset:{}{title})", picture.name)));
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let source = &markdown[range.clone()];
                let addresses = match blocks::info(&info).0.as_str() {
                    "show" => remote::in_page(source),
                    "mermaid" => remote::in_diagram(source),
                    _ => continue,
                };
                let text = addresses.iter().fold(source.to_string(), |text, address| match find(address) {
                    Some(picture) => replace(&replace(&text, address, &picture.data), &address.replace('&', "&amp;"), &picture.data),
                    None => text,
                });
                changes.push((range, text));
            }
            _ => {}
        }
    }
    let mut out = String::with_capacity(markdown.len());
    let mut from = 0;
    for (range, text) in changes {
        out += &markdown[from..range.start];
        out += &text;
        from = range.end;
    }
    out + &markdown[from..]
}

/// Replaces an address, but not where it only begins a longer one.
fn replace(text: &str, address: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(address) {
        let after = &rest[at + address.len()..];
        let is_whole = after.chars().next().is_none_or(|next| next.is_whitespace() || matches!(next, '"' | '\'' | ')' | ',' | '}' | '>'));
        out += &rest[..at];
        out += if is_whole { new } else { address };
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn embedded(markdown: &str) -> String {
        let cat = Picture { name: "web-cat.png".into(), data: "data:image/png;base64,AAAA".into() };
        embed(markdown, Some("https://e.org/news/"), |address| ["https://e.org/cat.png", "https://e.org/news/cat.png", "https://e.org/cat.png?a=1&b=2", "//e.org/cat.png"].contains(&address).then_some(&cat))
    }

    #[test]
    fn known_images_become_files_and_all_others_stay() {
        for (before, after) in [
            ("One ![a cat](https://e.org/cat.png \"My cat\") two.", "One ![a cat](asset:web-cat.png \"My cat\") two."),
            ("![a *big* cat][cat]\n\n[cat]: https://e.org/cat.png", "![a big cat](asset:web-cat.png)\n\n[cat]: https://e.org/cat.png"),
            ("![](cat.png)", "![](asset:web-cat.png)"),
            ("![a dog](https://e.org/dog.png) ![](http://e.org/x.png)", "![a dog](https://e.org/dog.png) ![](http://e.org/x.png)"),
            ("[![a cat](https://e.org/cat.png)](https://e.org)", "[![a cat](asset:web-cat.png)](https://e.org)"),
            ("![own](asset:own.png) ![](data:image/png;base64,AAAA)", "![own](asset:own.png) ![](data:image/png;base64,AAAA)"),
            ("`![a cat](https://e.org/cat.png)`", "`![a cat](https://e.org/cat.png)`"),
        ] {
            assert_eq!(embedded(before), after);
        }
    }

    #[test]
    fn pictures_in_blocks_become_data() {
        let show = |inside: &str| format!("Before\n\n```show id=page\n{inside}\n```\n\nAfter");
        let data = "data:image/png;base64,AAAA";
        assert_eq!(embedded(&show("<img src=\"https://e.org/cat.png\"><img src=\"https://e.org/cat.png2\">")), show(&format!("<img src=\"{data}\"><img src=\"https://e.org/cat.png2\">")));
        assert_eq!(embedded(&show("<img src='https://e.org/cat.png?a=1&amp;b=2'>")), show(&format!("<img src='{data}'>")));
        assert_eq!(embedded(&show("<p style=\"background:url(//e.org/cat.png)\">")), show(&format!("<p style=\"background:url({data})\">")));
        assert_eq!(embedded("```mermaid id=dia1\nflowchart TD\nA@{ img: \"https://e.org/cat.png\" }\n```"), format!("```mermaid id=dia1\nflowchart TD\nA@{{ img: \"{data}\" }}\n```"));
        let code = "```html\n<img src=\"https://e.org/cat.png\">\n```";
        assert_eq!(embedded(code), code);
    }
}
