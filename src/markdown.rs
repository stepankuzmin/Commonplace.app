//! Turns Markdown into styled paragraphs. It knows nothing about the screen.

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    /// The reading font.
    Body,
    /// The system font.
    Ui,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tint {
    Ink,
    Stone,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    pub face: Face,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    /// Code has a shaded background.
    pub code: bool,
    pub tint: Tint,
    pub link: Option<String>,
}

impl Look {
    pub const fn plain(face: Face, size: f32) -> Self {
        Self { face, size, bold: false, italic: false, strike: false, code: false, tint: Tint::Ink, link: None }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cell {
    /// Tells tables that follow each other apart.
    pub table: usize,
    pub row: usize,
    pub column: usize,
    pub columns: usize,
}

#[derive(Clone, Debug)]
pub struct Paragraph {
    /// Without the line break that ends it.
    pub range: Range<usize>,
    pub first_indent: f32,
    pub indent: f32,
    pub before: f32,
    pub after: f32,
    pub leading: f32,
    pub cell: Option<Cell>,
}

#[derive(Clone, Debug, Default)]
pub struct Rich {
    pub text: String,
    pub runs: Vec<(Range<usize>, Look)>,
    pub paragraphs: Vec<Paragraph>,
}

impl Rich {
    /// Text in one style, as it is.
    pub fn plain(text: &str, look: Look, leading: f32) -> Self {
        let mut paragraphs = vec![];
        let mut start = 0;
        for line in text.split('\n') {
            let range = start..start + line.len();
            start = range.end + 1;
            paragraphs.push(Paragraph { range, first_indent: 0., indent: 0., before: 0., after: 0., leading, cell: None });
        }
        Self { text: text.into(), runs: vec![(0..text.len(), look)], paragraphs }
    }

    fn push(&mut self, text: &str, look: Look) {
        let start = self.text.len();
        self.text.push_str(text);
        match self.runs.last_mut() {
            Some((range, last)) if *last == look => range.end = self.text.len(),
            _ => self.runs.push((start..self.text.len(), look)),
        }
    }
}

/// The first line of a text without the marks of a heading.
pub fn title(text: &str) -> String {
    match text.split('\n').find(|line| !line.is_empty()) {
        Some(line) => line.trim_matches(['#', ' ']).to_string(),
        None => "Untitled".into(),
    }
}

struct Builder {
    rich: Rich,
    /// The paragraph being written.
    open: Option<Paragraph>,
    /// For each list around the current item: the next number, or none for bullets.
    lists: Vec<Option<u64>>,
    /// Goes in front of the first paragraph of a list item.
    marker: Option<String>,
    quotes: usize,
    look: Look,
    bold: usize,
    italic: usize,
    strike: usize,
    link: Option<String>,
    cell: Option<Cell>,
}

impl Builder {
    fn look(&self) -> Look {
        let mut look = self.look.clone();
        look.bold |= self.bold > 0;
        look.italic |= self.italic > 0;
        look.strike |= self.strike > 0;
        look.link = self.link.clone();
        if self.quotes > 0 {
            look.tint = Tint::Stone;
        }
        look
    }

    fn begin(&mut self, look: Look, before: f32, after: f32, leading: f32) {
        self.end();
        if !self.rich.paragraphs.is_empty() {
            let last = self.rich.runs.last().map(|r| r.1.clone()).unwrap_or_else(|| look.clone());
            self.rich.push("\n", last);
        }
        self.look = look;
        let quote = if self.quotes > 0 { 14. } else { 0. };
        let depth = self.lists.len() as f32;
        let mut paragraph = Paragraph {
            range: self.rich.text.len()..self.rich.text.len(),
            first_indent: quote + 21. * depth,
            indent: quote + 21. * depth,
            before,
            after: if self.lists.is_empty() { after } else { 7. },
            leading,
            cell: self.cell,
        };
        if let Some(marker) = self.marker.take() {
            paragraph.first_indent -= 21.;
            let look = self.look();
            self.rich.push(&marker, look);
        }
        self.open = Some(paragraph);
    }

    fn text(&mut self, text: &str, change: impl FnOnce(&mut Look)) {
        if self.open.is_none() {
            // The items of a tight list hold text without a paragraph.
            self.begin(Look::plain(Face::Body, 16.), 0., 13., 5.);
        }
        let mut look = self.look();
        change(&mut look);
        self.rich.push(text, look);
    }

    fn end(&mut self) {
        if let Some(mut paragraph) = self.open.take() {
            paragraph.range.end = self.rich.text.len();
            self.rich.paragraphs.push(paragraph);
        }
    }
}

pub fn render(source: &str) -> Rich {
    let body = Look::plain(Face::Body, 16.);
    let mut b = Builder {
        rich: Rich::default(),
        open: None,
        lists: vec![],
        marker: None,
        quotes: 0,
        look: body.clone(),
        bold: 0,
        italic: 0,
        strike: 0,
        link: None,
        cell: None,
    };
    let (mut tables, mut columns, mut row, mut column) = (0, 0, 0, 0);
    let mut code_block: Option<String> = None;
    for event in Parser::new_ext(source, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => b.begin(body.clone(), 0., 13., 5.),
                Tag::Heading { level, .. } => {
                    let size = match level {
                        HeadingLevel::H1 => 23.,
                        HeadingLevel::H2 => 19.,
                        _ => 16.,
                    };
                    b.begin(Look { bold: true, ..Look::plain(Face::Ui, size) }, 9., 13., 2.);
                }
                Tag::BlockQuote(_) => {
                    b.end();
                    b.quotes += 1;
                }
                Tag::CodeBlock(_) => code_block = Some(String::new()),
                Tag::List(start) => {
                    b.end();
                    b.lists.push(start);
                }
                Tag::Item => {
                    b.end();
                    if let Some(list) = b.lists.last_mut() {
                        b.marker = Some(match list {
                            Some(n) => {
                                *n += 1;
                                format!("{}.  ", *n - 1)
                            }
                            None => "•   ".into(),
                        });
                    }
                }
                Tag::Table(alignments) => {
                    b.end();
                    (tables, columns, row) = (tables + 1, alignments.len(), 0);
                }
                Tag::TableHead | Tag::TableRow => column = 0,
                Tag::TableCell => {
                    b.cell = Some(Cell { table: tables, row, column, columns });
                    let mut look = Look::plain(Face::Ui, 13.);
                    if row == 0 {
                        (look.bold, look.tint) = (true, Tint::Stone);
                    }
                    b.begin(look, 0., 0., 2.);
                    column += 1;
                }
                Tag::Emphasis => b.italic += 1,
                Tag::Strong => b.bold += 1,
                Tag::Strikethrough => b.strike += 1,
                Tag::Link { dest_url, .. } => {
                    let web = dest_url.to_lowercase();
                    b.link = (web.starts_with("http://") || web.starts_with("https://")).then(|| dest_url.to_string());
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Paragraph | TagEnd::Heading(_) => b.end(),
                TagEnd::BlockQuote(_) => {
                    b.end();
                    b.quotes -= 1;
                }
                TagEnd::CodeBlock => {
                    let code = code_block.take().unwrap_or_default();
                    let look = Look { code: true, ..Look::plain(Face::Mono, 13.) };
                    let lines: Vec<&str> = code.trim_end_matches('\n').split('\n').collect();
                    for (i, line) in lines.iter().enumerate() {
                        b.begin(look.clone(), 0., 13., 3.);
                        let look = b.look();
                        b.rich.push(line, look);
                        if let Some(open) = b.open.as_mut()
                            && i + 1 < lines.len()
                        {
                            open.after = 0.;
                        }
                    }
                    b.end();
                }
                TagEnd::List(_) => {
                    b.end();
                    b.lists.pop();
                }
                TagEnd::Item => {
                    if b.marker.is_some() {
                        b.begin(body.clone(), 0., 13., 5.); // An empty item still shows its marker.
                    }
                    b.end();
                }
                TagEnd::TableHead | TagEnd::TableRow => {
                    b.end();
                    row += 1;
                }
                TagEnd::TableCell => {
                    b.end();
                    b.cell = None;
                }
                TagEnd::Table => {
                    if let Some(last) = b.rich.paragraphs.last_mut() {
                        last.after = 13.;
                    }
                }
                TagEnd::Emphasis => b.italic -= 1,
                TagEnd::Strong => b.bold -= 1,
                TagEnd::Strikethrough => b.strike -= 1,
                TagEnd::Link => b.link = None,
                _ => {}
            },
            Event::Text(text) => {
                if let Some(code) = code_block.as_mut() {
                    code.push_str(&text);
                } else {
                    b.text(&text, |_| {});
                }
            }
            Event::Code(text) => {
                b.text(&text, |look| (look.face, look.size, look.code) = (Face::Mono, 13., true));
            }
            Event::Html(text) | Event::InlineHtml(text) => {
                b.text(text.trim_end_matches('\n'), |_| {});
            }
            Event::SoftBreak => {
                b.text(" ", |_| {});
            }
            Event::HardBreak => {
                let look = b.look.clone();
                if let Some(open) = b.open.as_mut() {
                    let (after, leading, indent) = (open.after, open.leading, open.indent);
                    open.after = 0.;
                    b.begin(look, 0., after, leading);
                    if let Some(open) = b.open.as_mut() {
                        (open.after, open.indent, open.first_indent) = (after, indent, indent);
                    }
                }
            }
            Event::Rule => {
                b.begin(Look { tint: Tint::Stone, ..body.clone() }, 0., 13., 5.);
                let look = b.look();
                b.rich.push("⸻", look);
                b.end();
            }
            _ => {}
        }
    }
    b.end();
    b.rich
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look_of<'a>(rich: &'a Rich, text: &str) -> &'a Look {
        let at = rich.text.find(text).unwrap();
        &rich.runs.iter().find(|r| r.0.contains(&at)).unwrap().1
    }

    #[test]
    fn blocks_become_paragraphs() {
        let rich = render("# Title\n\nOne *two* **three** `four`\nfive.\n\n- a\n- b\n  1. c\n\n> quote\n\n```\nx = 1\n\ny\n```\n");
        assert_eq!(rich.text, "Title\nOne two three four five.\n•   a\n•   b\n1.  c\nquote\nx = 1\n\ny");
        assert!(look_of(&rich, "two").italic && look_of(&rich, "three").bold && look_of(&rich, "four").code);
        assert!(!look_of(&rich, "five").code);
        assert_eq!(look_of(&rich, "quote").tint, Tint::Stone);
        assert_eq!(look_of(&rich, "x = 1").face, Face::Mono);
        let lines: Vec<&str> = rich.paragraphs.iter().map(|p| &rich.text[p.range.clone()]).collect();
        assert_eq!(lines.join("\n"), rich.text, "the paragraphs cover the text");
        assert_eq!(rich.paragraphs[4].indent, 42.);
    }

    #[test]
    fn a_tight_list_does_not_look_like_the_heading_above_it() {
        let rich = render("## H\n\n- one\n- two");
        assert!(!look_of(&rich, "one").bold && look_of(&rich, "one").face == Face::Body);
    }

    #[test]
    fn tables_know_their_cells() {
        let rich = render("| A | B |\n|---|---|\n| 1 | |\n\nafter");
        let cells: Vec<_> = rich.paragraphs.iter().filter_map(|p| p.cell).map(|c| (c.row, c.column, c.columns)).collect();
        assert_eq!(cells, [(0, 0, 2), (0, 1, 2), (1, 0, 2), (1, 1, 2)]);
        assert_eq!(rich.text, "A\nB\n1\n\nafter");
    }

    #[test]
    fn only_web_links_are_links() {
        let rich = render("[a](https://x.y) [b](file:///etc/passwd) [c](javascript:1)");
        assert_eq!(look_of(&rich, "a").link.as_deref(), Some("https://x.y"));
        assert!(look_of(&rich, "b").link.is_none() && look_of(&rich, "c").link.is_none());
    }

    #[test]
    fn titles_lose_heading_marks() {
        assert_eq!(title("## A # b \nrest"), "A # b");
        assert_eq!(title(""), "Untitled");
    }

    #[test]
    fn odd_input_does_not_break() {
        for source in ["", "- ", "- - a", "> - x\n>   > y", "|a|\n|-|", "*", "```", "<div>\nhi\n</div>", "a  \nb", "---"] {
            let rich = render(source);
            for p in &rich.paragraphs {
                assert!(rich.text.get(p.range.clone()).is_some(), "{source:?}");
            }
            let covered: usize = rich.runs.iter().map(|r| r.0.len()).sum();
            assert_eq!(covered, rich.text.len(), "{source:?}");
        }
    }
}
