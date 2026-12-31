//! Lets a text show its pictures without the web, for a page that somebody else opens.

use super::{markdown::{OPTIONS, image_address}, remote};
use crate::book::blocks;
use pulldown_cmark::{CodeBlockKind, Event, Parser, Tag, TagEnd};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range};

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
    // The image around the events: its address, its title, its place, and where its description ends.
    let mut image = None;
    for (event, range) in Parser::new_ext(markdown, OPTIONS).into_offset_iter() {
        match event {
            Event::Start(Tag::Image { dest_url, title, .. }) if image.is_none() => image = Some((dest_url, title, range.clone(), range.start + "![".len())),
            Event::End(TagEnd::Image) if image.as_ref().is_some_and(|(_, _, whole, _)| *whole == range) => {
                let (address, title, _, end) = image.take().expect("it has begun");
                let Some(picture) = image_address(&address, base).and_then(|address| find(&address)) else { continue };
                // Without its backslashes, a description or a title could end a cell of a table or begin code, and take the words after it along.
                let description = &markdown[range.start + "![".len()..end];
                let title = title.replace('\\', r"\\").replace('"', "\\\"").replace('|', r"\|").replace('\n', " ");
                let title = if title.is_empty() { title } else { format!(" \"{title}\"") };
                changes.push((range, format!("![{description}](asset:{}{title})", picture.name)));
            }
            Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(info))) => {
                let (look, is_diagram): (fn(&str) -> Vec<String>, bool) = match blocks::info(&info).0.as_str() {
                    "show" => (remote::in_page, false),
                    "mermaid" => (remote::in_diagram, true),
                    _ => continue,
                };
                let source = &markdown[range.clone()];
                let mut places = BTreeMap::new();
                for address in look(source).into_iter().collect::<BTreeSet<_>>() {
                    let Some(picture) = find(&address) else { continue };
                    places.extend(pictures_at(source, &address, look).map(|place| (range.start + place.start, (range.start + place.end, picture))));
                }
                // Without quotes, the comma in the data would end the address in a diagram.
                let is_bare = |start: usize| is_diagram && !markdown[..start].ends_with(['"', '\'']);
                changes.extend(places.into_iter().map(|(start, (end, picture))| (start..end, if is_bare(start) { format!("\"{}\"", picture.data) } else { picture.data.clone() })));
            }
            _ => image.iter_mut().for_each(|(.., end)| *end = range.end),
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

/// Where a block shows the picture with this address. The same address can also be a link, words, or the start of a longer one, so another
/// address takes its place in turn, and `look` tells whether that one is a picture.
fn pictures_at(source: &str, address: &str, look: fn(&str) -> Vec<String>) -> impl Iterator<Item = Range<usize>> {
    const OTHER: &str = "https://other.invalid/";
    let spellings = BTreeSet::from([address.to_string(), address.replace('&', "&amp;")]);
    let places = spellings.into_iter().flat_map(|address| source.match_indices(&address).map(|(at, _)| at..at + address.len()).collect::<Vec<_>>());
    places.filter(move |place| look(&[&source[..place.start], OTHER, &source[place.end..]].concat()).iter().any(|found| found == OTHER))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::markdown;

    fn embedded(markdown: &str) -> String {
        let cat = Picture { name: "web-cat.png".into(), data: "data:image/png;base64,AAAA".into() };
        embed(markdown, Some("https://e.org/news/"), |address| ["https://e.org/cat.png", "https://e.org/news/cat.png", "https://e.org/cat.png?a=1&b=2", "//e.org/cat.png"].contains(&address).then_some(&cat))
    }

    #[test]
    fn known_images_become_files_and_all_others_stay() {
        for (before, after) in [
            ("One ![a cat](https://e.org/cat.png \"My cat\") two.", "One ![a cat](asset:web-cat.png \"My cat\") two."),
            ("![a *big* cat][cat]\n\n[cat]: https://e.org/cat.png", "![a *big* cat](asset:web-cat.png)\n\n[cat]: https://e.org/cat.png"),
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
    fn the_words_beside_an_image_stay_whatever_its_description_and_title_say() {
        for (before, after, words) in [
            ("| Picture | Note |\n| --- | --- |\n| ![before \\| after](https://e.org/cat.png \"x \\| y\") | Keep this |", "| Picture | Note |\n| --- | --- |\n| ![before \\| after](asset:web-cat.png \"x \\| y\") | Keep this |", "PictureNoteKeep this"),
            ("![the \\` key](https://e.org/cat.png) and `code`", "![the \\` key](asset:web-cat.png) and `code`", " and code"),
            ("> ![a\n> cat](https://e.org/cat.png 'say \"hi\" \\\\') too", "> ![a\n> cat](asset:web-cat.png \"say \\\"hi\\\" \\\\\") too", " too"),
            ("![one \\] *two* [three]](https://e.org/cat.png) here", "![one \\] *two* [three]](asset:web-cat.png) here", " here"),
        ] {
            assert_eq!(embedded(before), after);
            let [before, after] = [before, after].map(markdown::parse);
            assert_eq!((before.text.as_str(), after.text.as_str(), after.figures.len()), (words, words, 1));
            assert_eq!(before.titles, after.titles);
        }
    }

    #[test]
    fn an_address_that_is_no_picture_stays_as_it_is() {
        let show = |inside: &str| format!("```show id=page\n{inside}\n```");
        let data = "data:image/png;base64,AAAA";
        for (before, after) in [
            ("<a href=\"https://e.org/cat.png\"><img src=\"https://e.org/cat.png\"></a>", format!("<a href=\"https://e.org/cat.png\"><img src=\"{data}\"></a>")),
            ("<p>From (https://e.org/cat.png) <img src=https://e.org/cat.png> </p>", format!("<p>From (https://e.org/cat.png) <img src={data}> </p>")),
            ("<img src='//e.org/cat.png'><img src='https://e.org/cat.png'>", format!("<img src='{data}'><img src='{data}'>")),
            ("<img srcset='https://e.org/cat.png 1x, https://e.org/cat.png 2x' alt='https://e.org/cat.png'>", format!("<img srcset='{data} 1x, {data} 2x' alt='https://e.org/cat.png'>")),
            ("<style>p{background:URL( 'https://e.org/cat.png' )} /* https://e.org/cat.png */</style>", format!("<style>p{{background:URL( '{data}' )}} /* https://e.org/cat.png */</style>")),
        ] {
            assert_eq!(embedded(&show(before)), show(&after));
        }
        let diagram = |image: &str| format!("```mermaid id=dia1\nflowchart TD\nA@{{ img: \"{image}\", label: \"https://e.org/cat.png\" }}\nclick A \"https://e.org/cat.png\"\n```");
        assert_eq!(embedded(&diagram("https://e.org/cat.png")), diagram(data));
        // Without quotes, the comma in the data would end the address.
        let bare = "```mermaid id=dia1\nflowchart TD\nA@{ img: https://e.org/cat.png, label: x }\n```";
        assert_eq!(embedded(bare), bare.replace("https://e.org/cat.png", &format!("\"{data}\"")));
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
