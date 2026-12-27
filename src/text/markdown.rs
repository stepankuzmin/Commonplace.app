//! Turns Markdown into styled blocks of text. It knows nothing about the screen.
//!
//! `Document::text` holds the same characters as the page of the original Rabbithole,
//! because saved highlights are positions in that text.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    /// The reading font.
    Doc,
    /// The system font.
    Ui,
    Mono,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Weight {
    Regular,
    Semibold,
    Bold,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Ord, PartialOrd)]
pub enum Ink {
    Text,
    Heading,
    Dim,
    Faint,
    Link,
    Syntax(u32, u32),
}

/// How a stretch of text looks. Sizes are relative to the size of the document's text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Style {
    pub face: Face,
    pub size: f32,
    pub weight: Weight,
    pub italic: bool,
    pub strike: bool,
    /// Inline code has a shaded background.
    pub code: bool,
    pub ink: Ink,
    /// Extra space after each letter, relative to the letter size.
    pub tracking: f32,
    /// How far the letters are raised, relative to the letter size. Negative is lower.
    pub raise: f32,
    /// An index into `Document::links`.
    pub link: Option<u32>,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Marker {
    Bullet,
    Number(String),
    Task(bool),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text,
    /// Lines that never wrap, in a box.
    Code { language: String },
    Image { source: std::sync::Arc<str>, picture: Option<std::sync::Arc<gpui::RenderImage>> },
    Choice { id: String, option: Option<usize>, answer: usize, enabled: bool, result: Option<bool> },
    /// A line across the page.
    Rule,
    Cell { table: u32, row: u32, column: u32, columns: u32, is_head: bool },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub range: Range<usize>,
    pub kind: Kind,
    /// Empty space above, relative to the size of the document's text.
    pub above: f32,
    /// Distance from the left edge, relative to the size of the document's text.
    pub left: f32,
    /// The height of a line, relative to the size of the document's text.
    pub line: f32,
    pub marker: Option<Marker>,
    /// Small headings are shown in capitals.
    pub is_upper: bool,
}

/// The bar beside quoted blocks.
#[derive(Clone, PartialEq, Debug)]
pub struct Quote {
    pub blocks: Range<usize>,
    pub left: f32,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Document {
    pub text: String,
    pub runs: Vec<(Range<usize>, Style)>,
    pub blocks: Vec<Block>,
    pub quotes: Vec<Quote>,
    pub links: Vec<String>,
    /// Places in the text where a line ends without a character.
    pub breaks: Vec<usize>,
}

pub const BODY: Style = Style {
    face: Face::Doc,
    size: 1.,
    weight: Weight::Regular,
    italic: false,
    strike: false,
    code: false,
    ink: Ink::Text,
    tracking: 0.,
    raise: 0.,
    link: None,
};
const BODY_LINE: f32 = 1.72;
const CODE_SIZE: f32 = 0.82;
const LIST_INDENT: f32 = 1.35;
const QUOTE_INDENT: f32 = 1.14;

/// The colors, sizes and spaces of one kind of heading: size, tracking, space above and space below.
fn heading(level: HeadingLevel) -> (f32, f32, f32, f32) {
    match level {
        HeadingLevel::H1 => (1.45, -0.018, 1.5, 0.55),
        HeadingLevel::H2 => (1.22, -0.012, 1.6, 0.5),
        HeadingLevel::H3 => (1.05, -0.008, 1.4, 0.4),
        _ => (CODE_SIZE, 0.06, 1.6, 0.5),
    }
}

struct List {
    /// The next number, or none for bullets.
    number: Option<u64>,
}

struct Builder<'a> {
    source: &'a str,
    learn: &'a serde_json::Value,
    block_id: Option<String>,
    document: Document,
    styles: Vec<Style>,
    lists: Vec<List>,
    left: f32,
    /// The largest margin since the last block. Neighbouring margins overlap, as in CSS.
    margin: f32,
    /// Padding of quotes, which does not overlap with margins.
    padding: f32,
    marker: Option<Marker>,
    is_open: bool,
    quotes: Vec<usize>,
    table: Option<(u32, u32, u32, u32, bool)>,
    tables: u32,
    /// Whether each open `~` pair is a real deletion.
    strikes: Vec<bool>,
}

pub fn parse(source: &str) -> Document {
    parse_with_state(source, &serde_json::Value::Null)
}

pub fn parse_with_state(source: &str, learn: &serde_json::Value) -> Document {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut builder = Builder {
        source, learn, block_id: None,
        document: Document::default(),
        styles: vec![BODY],
        lists: vec![],
        left: 0.,
        margin: 0.,
        padding: 0.,
        marker: None,
        is_open: false,
        quotes: vec![],
        table: None,
        tables: 0,
        strikes: vec![],
    };
    for (event, range) in Parser::new_ext(source, options).into_offset_iter() {
        builder.event(event, range);
    }
    builder.close();
    let mut document = builder.document;
    add_bare_links(&mut document);
    document
}

impl Builder<'_> {
    fn style(&self) -> Style {
        *self.styles.last().expect("the body style is never removed")
    }

    fn with(&mut self, change: impl FnOnce(&mut Style)) {
        let mut style = self.style();
        change(&mut style);
        self.styles.push(style);
    }

    fn open(&mut self, kind: Kind, line: f32) {
        self.close();
        let start = self.document.text.len();
        // A heading that starts the document has no space above it, and every other block has nothing to keep away from.
        let above = if self.document.blocks.is_empty() { self.padding } else { self.margin + self.padding };
        let marker = self.marker.take();
        self.document.blocks.push(Block { range: start..start, kind, above, left: self.left, line, marker, is_upper: false });
        (self.margin, self.padding) = (0., 0.);
        self.is_open = true;
    }

    fn close(&mut self) {
        if std::mem::take(&mut self.is_open) {
            let end = self.document.text.len();
            self.document.blocks.last_mut().expect("a block is open").range.end = end;
        }
    }

    /// Opens the block that text without a paragraph belongs to, such as the text of a list item.
    fn ensure_open(&mut self) {
        if !self.is_open {
            self.open(Kind::Text, BODY_LINE);
        }
    }

    fn push(&mut self, text: &str) {
        self.ensure_open();
        let start = self.document.text.len();
        self.document.text.push_str(text);
        let (range, style) = (start..self.document.text.len(), self.style());
        match self.document.runs.last_mut() {
            Some((last, look)) if *look == style && last.end == start => last.end = range.end,
            _ if range.is_empty() => {}
            _ => self.document.runs.push((range, style)),
        }
    }

    fn margin(&mut self, em: f32) {
        self.margin = self.margin.max(em);
    }

    fn event(&mut self, event: Event, range: Range<usize>) {
        match event {
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag, range),
            Event::Text(text) => self.push(&text),
            Event::Code(text) => {
                self.with(|style| {
                    style.face = Face::Mono;
                    style.size *= CODE_SIZE;
                    style.code = true;
                    style.tracking = 0.;
                });
                self.push(&text);
                self.styles.pop();
            }
            Event::InlineHtml(html) => match html.to_ascii_lowercase().as_str() {
                "<sup>" => self.with(|style| (style.size, style.raise) = (style.size * 0.75, 0.5)),
                "<sub>" => self.with(|style| (style.size, style.raise) = (style.size * 0.75, -0.25)),
                "</sup>" | "</sub>" if self.style().raise != 0. => drop(self.styles.pop()),
                "</sup>" | "</sub>" => {}
                _ => self.push(&html),
            },
            // Other HTML is shown as it was written.
            Event::Html(html) => self.push(&html),
            Event::SoftBreak => self.push("\n"),
            Event::HardBreak => {
                self.ensure_open();
                self.document.breaks.push(self.document.text.len());
            }
            Event::Rule => {
                self.margin(1.8);
                self.open(Kind::Rule, 0.);
                self.close();
                self.margin = 1.8;
            }
            Event::TaskListMarker(is_done) => {
                // The marker comes after the start of a paragraph in a loose list.
                match self.document.blocks.last_mut().filter(|_| self.is_open) {
                    Some(block) => block.marker = Some(Marker::Task(is_done)),
                    None => self.marker = Some(Marker::Task(is_done)),
                }
                self.push(" ");
            }
            Event::FootnoteReference(_) | Event::InlineMath(_) | Event::DisplayMath(_) => {}
        }
    }

    fn start(&mut self, tag: Tag, range: Range<usize>) {
        match tag {
            Tag::Paragraph => {
                self.open(Kind::Text, BODY_LINE);
                // The original keeps the spaces before a paragraph.
                let line = self.source[..range.start].rfind('\n').map_or(0, |at| at + 1);
                let before = &self.source[line..range.start];
                if self.lists.is_empty() && self.quotes.is_empty() && before.bytes().all(|b| b == b' ') {
                    self.push(before);
                }
            }
            Tag::HtmlBlock => self.open(Kind::Text, BODY_LINE),
            Tag::Heading { level, .. } => {
                let (size, tracking, above, _) = heading(level);
                self.margin(above * size);
                self.open(Kind::Text, 1.3 * size);
                let is_small = level > HeadingLevel::H3;
                self.document.blocks.last_mut().expect("a block is open").is_upper = is_small;
                self.with(|style| {
                    (style.face, style.size, style.tracking, style.weight) = (Face::Ui, size, tracking, Weight::Semibold);
                    style.ink = if is_small { Ink::Dim } else { Ink::Heading };
                });
            }
            Tag::BlockQuote(_) => {
                self.close();
                self.margin(0.2);
                self.padding += self.margin + 0.05;
                self.margin = 0.;
                let first = self.document.blocks.len();
                self.document.quotes.push(Quote { blocks: first..first, left: self.left });
                self.quotes.push(self.document.quotes.len() - 1);
                self.left += QUOTE_INDENT;
                self.with(|style| (style.italic, style.ink) = (true, Ink::Dim));
            }
            Tag::CodeBlock(kind) => {
                self.margin(0.4);
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let (kind, id) = crate::hole::blocks::info(&info);
                        self.block_id = id;
                        kind
                    },
                    CodeBlockKind::Indented => String::new(),
                };
                self.open(Kind::Code { language }, 1.24);
                self.styles.push(Style { face: Face::Mono, size: 0.8, ..BODY });
            }
            Tag::List(number) => {
                self.close();
                self.margin(if self.lists.is_empty() { 0.1 } else { 0.3 });
                self.lists.push(List { number });
                self.left += LIST_INDENT;
            }
            Tag::Item => {
                self.close();
                let list = self.lists.last_mut().expect("an item is in a list");
                self.marker = Some(match &mut list.number {
                    Some(number) => {
                        *number += 1;
                        Marker::Number(format!("{}.", *number - 1))
                    }
                    None => Marker::Bullet,
                });
            }
            Tag::Table(columns) => {
                self.margin(0.4);
                self.table = Some((self.tables, 0, 0, columns.len() as u32, true));
                self.tables += 1;
                self.with(|style| (style.face, style.size) = (Face::Ui, CODE_SIZE));
            }
            Tag::TableHead => self.with(|style| (style.size, style.weight, style.ink, style.tracking) = (CODE_SIZE * 0.92, Weight::Semibold, Ink::Dim, 0.02)),
            Tag::TableRow => {}
            Tag::TableCell => {
                let (table, row, column, columns, is_head) = self.table.expect("a cell is in a table");
                self.open(Kind::Cell { table, row, column, columns, is_head }, 1.5 * CODE_SIZE);
            }
            Tag::Emphasis => self.with(|style| style.italic = true),
            Tag::Strong => self.with(|style| style.weight = Weight::Bold),
            Tag::Strikethrough => {
                let is_real = self.source[range].starts_with("~~");
                self.strikes.push(is_real);
                if !is_real {
                    self.push("~");
                }
                self.with(|style| style.strike |= is_real);
            }
            Tag::Link { dest_url, link_type, .. } => {
                let address = if link_type == pulldown_cmark::LinkType::Email { format!("mailto:{dest_url}") } else { dest_url.to_string() };
                let link = is_safe_link(&address).then(|| {
                    self.document.links.push(address);
                    self.document.links.len() as u32 - 1
                });
                self.with(|style| style.link = link.or(style.link));
            }
            Tag::Image { dest_url, .. } => {
                if self.table.is_none() {
                    if self.is_open && self.document.blocks.last().is_some_and(|b| b.range.start == self.document.text.len()) {
                        self.document.blocks.last_mut().unwrap().kind = Kind::Image { source: dest_url.as_ref().into(), picture: None };
                    } else {
                        self.open(Kind::Image { source: dest_url.as_ref().into(), picture: None }, BODY_LINE);
                    }
                }
                self.with(|_| {});
            }
            _ => {}
        }
    }

    fn quiz(&mut self, id: String, check: crate::hole::blocks::Check) {
        let block = self.document.blocks.pop().unwrap();
        self.document.text.truncate(block.range.start);
        if let Some((run, _)) = self.document.runs.last_mut() {
            run.end = run.end.min(block.range.start);
            if run.start >= run.end { self.document.runs.pop(); }
        }
        let state = &self.learn[&id];
        let revealed = state["revealed"] == true;
        let mut row = |kind, text: &str, bold, space| {
            self.margin(space);
            self.open(kind, 1.4);
            self.with(|style| {
                style.face = Face::Ui;
                style.size = 0.9;
                if bold { style.weight = Weight::Semibold; }
            });
            self.push(text);
            self.styles.pop();
            self.close();
        };
        row(Kind::Text, &check.question, true, block.above);
        for (i, label) in check.options.iter().enumerate() {
            let selected = state["last"]["option"].as_u64() == Some(i as u64);
            let result = (revealed && (i == check.answer || selected)).then_some(i == check.answer);
            let button = Kind::Choice { id: id.clone(), option: Some(i), answer: check.answer, enabled: !revealed, result };
            row(button, label, false, 0.4);
        }
        if revealed {
            if let Some(reason) = check.explanation.filter(|text| !text.is_empty()) {
                row(Kind::Text, &reason, false, 0.7);
            }
            row(Kind::Choice { id, option: None, answer: check.answer, enabled: true, result: None }, "Try again", true, 0.5);
        }
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph => {
                // The original keeps the spaces after a paragraph.
                let last = self.source[range].trim_end_matches('\n');
                let spaces = last.len() - last.trim_end_matches(' ').len();
                if spaces != 0 { self.push(&" ".repeat(spaces)); }
                self.close();
                self.margin(0.85);
            }
            TagEnd::HtmlBlock => {
                let after = &self.source[range.end..];
                let blank = after.len() - after.trim_start_matches('\n').len();
                self.push(&"\n".repeat(if after.len() == blank { 0 } else { blank }));
                self.close();
            }
            TagEnd::Heading(level) => {
                self.styles.pop();
                self.close();
                let (size, _, _, below) = heading(level);
                self.margin(below * size);
            }
            TagEnd::BlockQuote(_) => {
                self.close();
                self.styles.pop();
                self.left -= QUOTE_INDENT;
                let quote = self.quotes.pop().expect("a quote was started");
                self.document.quotes[quote].blocks.end = self.document.blocks.len();
                self.padding = self.margin + 0.05;
                self.margin = 1.;
            }
            TagEnd::CodeBlock => {
                self.styles.pop();
                if self.document.text.ends_with('\n') && self.document.blocks.last().is_some_and(|b| b.range.start < self.document.text.len()) {
                    self.document.text.pop();
                    let end = self.document.text.len();
                    if let Some((run, _)) = self.document.runs.last_mut() {
                        run.end = run.end.min(end);
                    }
                    if self.document.runs.last().is_some_and(|(run, _)| run.is_empty()) {
                        self.document.runs.pop();
                    }
                }
                self.close();
                let block = self.document.blocks.last().unwrap();
                if let Kind::Code { language } = &block.kind {
                    let (language, range) = (language.clone(), block.range.clone());
                    if language == "check"
                        && let Some(id) = self.block_id.take()
                        && let Ok(check) = crate::hole::blocks::Check::parse(&self.document.text[range.clone()])
                    {
                        self.quiz(id, check);
                    } else {
                        super::highlight::highlight(&mut self.document, &language, range);
                    }
                }
                self.margin(1.);
            }
            TagEnd::Item => {
                if self.marker.is_some() {
                    self.open(Kind::Text, BODY_LINE); // An item without text still shows its bullet.
                }
                self.close();
                self.margin(0.3);
            }
            TagEnd::List(_) => {
                self.close();
                self.lists.pop();
                self.left -= LIST_INDENT;
                self.margin = if self.lists.is_empty() { 0.95 } else { self.margin.max(0.35) };
            }
            TagEnd::Table => {
                self.styles.pop();
                self.table = None;
                self.margin(1.);
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if tag == TagEnd::TableHead {
                    self.styles.pop();
                }
                let (_, row, column, _, is_head) = self.table.as_mut().expect("a row is in a table");
                (*row, *column, *is_head) = (*row + 1, 0, false);
            }
            TagEnd::TableCell => {
                self.close();
                self.table.as_mut().expect("a cell is in a table").2 += 1;
            }
            TagEnd::Strikethrough => {
                self.styles.pop();
                if self.strikes.pop() == Some(false) {
                    self.push("~");
                }
            }
            TagEnd::Image => {
                self.styles.pop();
                if self.table.is_none() { self.close(); }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link => drop(self.styles.pop()),
            _ => {}
        }
    }
}

/// Addresses that a click may open. Anything else, such as `javascript:`, is only text.
pub fn is_safe_link(address: &str) -> bool {
    let address: String = address.chars().filter(|c| *c > ' ').collect::<String>().to_lowercase();
    let scheme = address.split(['/', '?', '#']).next().and_then(|start| start.split_once(':'));
    scheme.is_none_or(|(scheme, _)| ["http", "https", "mailto", "tel"].contains(&scheme))
}

/// Turns addresses that were written without any markup into links.
fn add_bare_links(document: &mut Document) {
    let mut runs = Vec::with_capacity(document.runs.len());
    for (run, style) in std::mem::take(&mut document.runs) {
        let is_plain = style.link.is_none() && !style.code && style.face != Face::Mono;
        let mut start = run.start;
        while is_plain && let Some((found, address)) = next_bare_link(&document.text[..run.end], start) {
            if found.start > start {
                runs.push((start..found.start, style));
            }
            document.links.push(address);
            runs.push((found.clone(), Style { link: Some(document.links.len() as u32 - 1), ..style }));
            start = found.end;
        }
        if start < run.end {
            runs.push((start..run.end, style));
        }
    }
    document.runs = runs;
}

/// The first address in `text` after `from`, and where it leads.
fn next_bare_link(text: &str, from: usize) -> Option<(Range<usize>, String)> {
    let mut at = from;
    loop {
        let rest = &text[at..];
        let (offset, prefix) = ["https://", "http://", "www."].iter().filter_map(|prefix| Some((rest.find(prefix)?, *prefix))).min()?;
        let start = at + offset;
        let is_word_start = text[..start].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let mut end = start + text[start..].find(|c: char| c.is_whitespace() || c == '<').unwrap_or(text.len() - start);
        loop {
            let link = &text[start..end];
            let last = link.chars().next_back()?;
            let has_extra_bracket = last == ')' && link.matches(')').count() > link.matches('(').count();
            if !matches!(last, '?' | '!' | '.' | ',' | ':' | '*' | '_' | '~' | '\'' | '"' | ';') && !has_extra_bracket {
                break;
            }
            end -= last.len_utf8();
            if end <= start + prefix.len() {
                break;
            }
        }
        if is_word_start && end > start + prefix.len() {
            let link = &text[start..end];
            return Some((start..end, if prefix == "www." { format!("http://{link}") } else { link.to_string() }));
        }
        at = start + prefix.len();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_the_page_of_the_original() {
        let samples: Vec<serde_json::Value> = serde_json::from_str(include_str!("../../tests/fixtures/plain-text.json")).unwrap();
        let mut wrong = vec![];
        for sample in &samples {
            let (markdown, expected) = (sample["markdown"].as_str().unwrap(), sample["text"].as_str().unwrap());
            let text = parse(markdown).text;
            if text.trim_end_matches('\n') != expected.trim_end_matches('\n') {
                let at = text.bytes().zip(expected.bytes()).take_while(|(a, b)| a == b).count();
                let near = |s: &str| s.char_indices().filter(|(i, _)| *i + 30 > at && *i < at + 40).map(|(_, c)| c).collect::<String>();
                wrong.push(format!("{:?}\n  ours     {:?}\n  original {:?}", markdown.chars().take(80).collect::<String>(), near(&text), near(expected)));
            }
        }
        assert!(wrong.is_empty(), "{} of {} differ\n{}", wrong.len(), samples.len(), wrong.join("\n"));
    }

    #[test]
    fn code_colors_keep_original_unicode_and_plain_fences() {
        let doc = parse("before\n\n```js\nconst x = '🎵'; // é\n```\n\n```unknown\nabc\n```");
        assert_eq!(doc.text, "beforeconst x = '🎵'; // éabc");
        let run = |text| doc.runs.iter().find(|(range, _)| &doc.text[range.clone()] == text).unwrap().1.ink;
        assert_ne!(run("const"), run("'🎵'"));
        assert_ne!(run("// é"), Ink::Text);
        assert_eq!(run("abc"), Ink::Text);
    }

    #[test]
    fn only_two_tildes_delete_text() {
        let document = parse("~one~ and ~~two~~");
        let struck: Vec<_> = document.runs.iter().filter(|(_, style)| style.strike).map(|(range, _)| &document.text[range.clone()]).collect();
        assert_eq!((document.text.as_str(), struck), ("~one~ and two", vec!["two"]));
    }

    #[test]
    fn bare_addresses_become_links_without_their_punctuation() {
        let document = parse("See https://example.com/a(b), or (www.example.org).");
        assert_eq!(document.links, ["https://example.com/a(b)", "http://www.example.org"]);
    }

    #[test]
    fn unsafe_addresses_are_only_text() {
        assert!(parse("[x](java\tscript:alert)").links.is_empty());
        assert!(!is_safe_link("java\tscript:alert(1)") && !is_safe_link("data:text/html,x") && is_safe_link("notes/a:b.md"));
    }

    #[test]
    fn every_item_of_a_list_has_one_marker() {
        let markers: Vec<_> = parse("3. a\n\n   b\n4. c\n   - [x] d\n5.").blocks.into_iter().map(|block| block.marker).collect();
        let number = |n: &str| Some(Marker::Number(n.into()));
        assert_eq!(markers, [number("3."), None, number("4."), Some(Marker::Task(true)), number("5.")]);
    }
}
