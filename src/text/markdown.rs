//! Turns Markdown into styled blocks of text. It knows nothing about the screen.
//!
//! `Document::text` holds the same characters as the page of the original,
//! because saved highlights are positions in that text.

use super::{
    figure::{self, Figure, Web},
    math::{self, Formula},
};
use crate::book::{
    assets, blocks,
    loads::{Loads, waits_for_click},
};
use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde_json::Value;
use std::ops::Range;
use url::Url;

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
    /// Why something cannot be shown.
    Warning,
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
    /// The text stands for a formula, which is drawn in its place.
    pub is_hidden: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Marker {
    /// The bullet of a list in as many lists as this, with itself.
    Bullet(usize),
    Number(String),
    Task(bool),
}

#[derive(Clone, PartialEq, Debug)]
pub enum Kind {
    Text,
    /// Lines that never wrap, in a box.
    Code { language: String },
    /// A formula, a diagram or a page of HTML on lines of its own.
    Figure,
    /// A question with one right option.
    Check { id: Option<String>, check: blocks::Check, state: Value },
    /// A block that cannot be shown, and why. Its source is shown instead.
    Broken { source: String, reason: &'static str },
    /// The end of the block has not arrived yet.
    Pending,
    /// A line across the page.
    Rule,
    Cell { table: u32, row: u32, column: u32, columns: u32, is_head: bool },
}

#[derive(Clone, PartialEq, Debug)]
pub struct Block {
    pub range: Range<usize>,
    /// The figures in the text, as indexes into `Document::figures`.
    pub figures: Range<usize>,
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
    /// How far its bar goes on below its text.
    pub below: f32,
}

/// A link or an image, as an index into `Document::links` or `Document::figures`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Titled {
    Link(u32),
    Image(usize),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Document {
    pub text: String,
    pub runs: Vec<(Range<usize>, Style)>,
    pub blocks: Vec<Block>,
    pub quotes: Vec<Quote>,
    pub links: Vec<String>,
    /// What the pointer gets to read over a link or an image.
    pub titles: Vec<(Titled, String)>,
    pub figures: Vec<Figure>,
    /// Places in the text where a line ends without a character, and how many figures come before each.
    pub breaks: Vec<(usize, usize)>,
    /// Line breaks that places in files do not count, because the original loses them between two pieces of marked text.
    pub uncounted: Vec<usize>,
    /// Code has no colors and formulas have no text of their own, because the text was read on the main thread.
    pub is_rough: bool,
}

impl Document {
    /// The pictures from the web that wait for a click.
    pub fn blocked(&self) -> impl Iterator<Item = String> {
        self.figures.iter().filter(|figure| figure.web == Web::Blocked).filter_map(Figure::remote)
    }

    pub fn title_of(&self, titled: Titled) -> Option<&str> {
        self.titles.iter().find(|(own, _)| *own == titled).map(|(_, title)| title.as_str())
    }

    /// A place in the text as files count it: in UTF-16 units.
    pub fn place_in_file(&self, at: usize) -> usize {
        self.text[..at].encode_utf16().count() - self.uncounted.partition_point(|line_break| *line_break < at)
    }

    pub fn passage_from_file(&self, range: Range<usize>) -> Range<usize> {
        let (mut units, mut start) = (0, None);
        for (at, c) in self.text.char_indices() {
            if units >= range.end {
                return start.unwrap_or(at)..at;
            }
            if self.uncounted.binary_search(&at).is_ok() {
                continue;
            }
            if units >= range.start && start.is_none() {
                start = Some(at);
            }
            units += c.len_utf16();
        }
        start.unwrap_or(self.text.len())..self.text.len()
    }

    /// Finds the line breaks between two pieces of marked text, such as `**a**` and `*b*` on two lines.
    fn find_uncounted(&mut self, line_breaks: &[usize]) {
        let style = |at: usize| self.runs.get(self.runs.partition_point(|(run, _)| run.end <= at)).filter(|(run, _)| run.contains(&at)).map(|(_, style)| style);
        let has_image = |at: usize| self.figures.iter().any(|figure| figure.range == (at..at));
        let is_between = |at: &&usize| {
            let own = style(**at);
            let is_marked = |place: Option<usize>| place.is_some_and(|place| style(place) != own);
            (has_image(**at) || is_marked(at.checked_sub(1))) && (has_image(*at + 1) || is_marked(Some(*at + 1)))
        };
        let found: Vec<usize> = line_breaks.iter().filter(is_between).copied().collect();
        self.uncounted.extend(found);
        self.uncounted.sort_unstable();
    }

    /// A part of the text as a person would write it: formulas in TeX, and not the letters they are made of.
    pub fn words(&self, range: &Range<usize>) -> String {
        let (mut words, mut at) = (String::new(), range.start);
        for figure in self.figures.iter().filter(|figure| !figure.range.is_empty() && figure.range.start < range.end && figure.range.end > range.start) {
            words += &self.text[at..figure.range.start.max(at)];
            let mark = if figure.kind == (figure::Kind::Math { is_display: true }) { "$$" } else { "$" };
            words += &format!("{mark}{}{mark}", figure.source);
            at = figure.range.end;
        }
        words += &self.text[at.min(range.end)..range.end];
        words
    }
}

/// Stretches a passage over the formulas it starts or ends in.
pub fn whole(document: &Document, range: Range<usize>) -> Range<usize> {
    let around = |at: usize| document.figures.iter().map(|figure| &figure.range).find(|figure| figure.start < at && at < figure.end);
    if range.is_empty() {
        return range;
    }
    around(range.start).map_or(range.start, |figure| figure.start)..around(range.end).map_or(range.end, |figure| figure.end)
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
    is_hidden: false,
};
const BODY_LINE: f32 = 1.72;
/// The height of a line in a paragraph that is no document, such as a question on its card.
pub const PLAIN_LINE: f32 = 1.55;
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
    context: Context<'a>,
    formulas: Vec<Formula>,
    /// Inside an image, whose text is not shown.
    is_hidden: bool,
    /// The line breaks inside paragraphs.
    line_breaks: Vec<usize>,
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
    is_in_paragraph: bool,
    quotes: Vec<usize>,
    table: Option<(u32, u32, u32, u32, bool)>,
    tables: u32,
    /// Whether each open `~` pair is a real deletion.
    strikes: Vec<bool>,
}

/// What a document says beside its text.
#[derive(Clone, Copy, Default)]
pub struct Context<'a> {
    /// The answers to its quizzes, by the id of the block.
    pub learn: Option<&'a Value>,
    /// The address that relative links and images start from.
    pub base: Option<&'a str>,
    /// The saved picture of the place in a PDF that it is about.
    pub region: Option<&'a str>,
    pub web: Allowed<'a>,
}

/// The pictures from the web that a text may load.
#[derive(Clone, Copy, Default)]
pub enum Allowed<'a> {
    #[default]
    Nothing,
    /// Those the person clicked "Load" for.
    Chosen(&'a Loads),
    All,
}

impl<'a> Context<'a> {
    pub fn of(node: &'a crate::book::Node) -> Context<'a> {
        // Only older versions of the original saved such a picture.
        let region = node.origin["crop_asset"].as_str().filter(|name| !node.is_note() && crate::book::assets::is_image(name));
        let web = if waits_for_click(node) { Allowed::Chosen(&node.loads) } else { Allowed::All };
        Context { learn: Some(node.extension("learn")), base: node.base_url.as_deref(), region, web }
    }
}

/// The parts of Markdown that the original knows.
pub(super) const OPTIONS: Options = Options::ENABLE_TABLES.union(Options::ENABLE_STRIKETHROUGH).union(Options::ENABLE_TASKLISTS);

pub fn parse(source: &str) -> Document {
    parse_in(source, Context::default())
}

pub fn parse_node(node: &crate::book::Node) -> Document {
    parse_in(&node.markdown, Context::of(node))
}

pub fn parse_in(source: &str, context: Context) -> Document {
    let lifted = math::lift(source, OPTIONS);
    let has_formulas = lifted.is_some();
    let (source, formulas) = lifted.unwrap_or_else(|| (source.to_string(), vec![]));
    let mut builder = Builder {
        source: &source,
        context,
        formulas,
        is_hidden: false,
        line_breaks: vec![],
        block_id: None,
        document: Document::default(),
        styles: vec![BODY],
        lists: vec![],
        left: 0.,
        margin: 0.,
        padding: 0.,
        marker: None,
        is_open: false,
        is_in_paragraph: false,
        quotes: vec![],
        table: None,
        tables: 0,
        strikes: vec![],
    };
    if let Some(region) = context.region {
        builder.region(region);
    }
    for (event, range) in Parser::new_ext(&source, OPTIONS).into_offset_iter() {
        builder.event(event, range);
    }
    builder.close();
    let (mut document, line_breaks) = (builder.document, builder.line_breaks);
    if let Some(first) = document.blocks.get_mut(1).filter(|_| context.region.is_some()) {
        // The text begins as if nothing stood above it.
        first.above = 0.3;
    }
    add_bare_links(&mut document);
    document.find_uncounted(&line_breaks);
    for figure in &mut document.figures {
        let is_allowed = |picture: &str| match context.web {
            Allowed::Nothing => false,
            Allowed::Chosen(loads) => loads.allows(picture),
            Allowed::All => true,
        };
        figure.web = figure.remote().map_or(Web::None, |picture| if is_allowed(&picture) { Web::Open } else { Web::Blocked });
    }
    let has_code = document.blocks.iter().any(|block| matches!(&block.kind, Kind::Code { language } if !language.is_empty()));
    document.is_rough = !super::script::is_allowed() && (has_formulas || has_code);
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
        self.document.blocks.push(Block { range: start..start, figures: self.document.figures.len()..self.document.figures.len(), kind, above, left: self.left, line, marker, is_upper: false });
        (self.margin, self.padding) = (0., 0.);
        self.is_open = true;
    }

    fn close(&mut self) {
        if std::mem::take(&mut self.is_open) {
            let end = self.document.text.len();
            let block = self.document.blocks.last_mut().expect("a block is open");
            (block.range.end, block.figures.end) = (end, self.document.figures.len());
        }
    }

    /// Opens the block that text without a paragraph belongs to, such as the text of a list item.
    fn ensure_open(&mut self) {
        if !self.is_open {
            self.open(Kind::Text, BODY_LINE);
        }
    }

    fn figure(&mut self, kind: figure::Kind, source: &str, id: Option<String>, start: usize) {
        let style = self.style();
        let range = start..self.document.text.len();
        self.document.figures.push(Figure { range, kind, source: source.into(), id, size: style.size, ink: if style.link.is_some() { Ink::Link } else { style.ink }, web: Web::None });
    }

    /// The picture of the place that the text is about, in a block of its own.
    fn region(&mut self, name: &str) {
        self.open(Kind::Text, BODY_LINE);
        let kind = figure::Kind::Image { address: format!("asset:{name}"), alt: "Selected PDF region".into(), origin: figure::Origin::Region };
        self.figure(kind, "", None, 0);
        self.document.titles.push((Titled::Image(0), "Open selected PDF region".into()));
        self.close();
    }

    /// Adds text in which marks stand for formulas.
    fn write(&mut self, mut text: &str) {
        while let Some((mark, index)) = math::next_mark(text, self.formulas.len()) {
            if mark.start > 0 {
                self.push(&text[..mark.start]);
            }
            text = &text[mark.end..];
            let formula = self.formulas[index].clone();
            if formula.is_display { self.display(formula) } else { self.formula(&formula) }
        }
        // The line break after a formula on its own line ends that line only.
        if !text.is_empty() {
            self.push(text);
        }
    }

    fn formula(&mut self, formula: &Formula) {
        self.ensure_open();
        let Some(text) = math::text(formula) else { return self.code(&formula.tex) };
        let start = self.document.text.len();
        self.with(|style| style.is_hidden = true);
        self.push(&text);
        self.styles.pop();
        self.figure(figure::Kind::Math { is_display: formula.is_display }, &formula.tex, None, start);
    }

    /// Ends the paragraph around a formula of its own.
    fn display(&mut self, formula: Formula) {
        let text = &mut self.document.text;
        if self.is_open {
            let block = self.document.blocks.last().expect("a block is open");
            if text.len() > block.range.start && text.ends_with('\n') {
                text.pop();
                let end = text.len();
                let (run, _) = self.document.runs.last_mut().expect("the line break is in a run");
                run.end = end;
                if run.start == run.end {
                    self.document.runs.pop();
                }
            }
            let block = self.document.blocks.last_mut().expect("a block is open");
            if block.range.start == self.document.text.len() && block.figures.start == self.document.figures.len() {
                let block = self.document.blocks.pop().expect("a block is open");
                (self.is_open, self.marker) = (false, block.marker);
                self.margin(block.above);
            } else {
                self.close();
                self.margin(0.85);
            }
        }
        if formula.is_pending {
            self.pending("Typesetting math...");
        } else if math::text(&formula).is_some() {
            self.margin(0.65);
            self.open(Kind::Figure, BODY_LINE);
            self.formula(&formula);
            self.close();
            self.margin(1.);
        } else {
            self.open(Kind::Text, BODY_LINE);
            self.code(&formula.tex);
            self.close();
            self.margin(0.85);
        }
    }

    fn pending(&mut self, text: &str) {
        self.margin(0.55);
        self.open(Kind::Pending, BODY_LINE * 0.86);
        self.styles.push(Style { face: Face::Ui, size: 0.86, ink: Ink::Dim, ..BODY });
        self.push(text);
        self.styles.pop();
        self.close();
        self.margin(1.);
    }

    fn code(&mut self, text: &str) {
        self.with(|style| {
            style.face = Face::Mono;
            style.size *= CODE_SIZE;
            style.code = true;
            style.tracking = 0.;
        });
        self.push(text);
        self.styles.pop();
    }

    fn push(&mut self, text: &str) {
        if self.is_hidden {
            return;
        }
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
            Event::Text(text) if self.formulas.is_empty() || self.document.blocks.last().is_some_and(|block| self.is_open && matches!(block.kind, Kind::Code { .. })) => self.push(&text),
            Event::Text(text) => self.write(&text),
            Event::Code(text) => self.code(&text),
            Event::InlineHtml(html) => match html.to_ascii_lowercase().as_str() {
                "<sup>" => self.with(|style| (style.size, style.raise) = (style.size * 0.75, 0.5)),
                "<sub>" => self.with(|style| (style.size, style.raise) = (style.size * 0.75, -0.25)),
                "</sup>" | "</sub>" if self.style().raise != 0. => drop(self.styles.pop()),
                "</sup>" | "</sub>" => {}
                _ => self.push(&html),
            },
            // Other HTML is shown as it was written.
            Event::Html(html) => self.push(&html),
            // After a formula on its own line no line is open, and a paragraph starts anew.
            Event::SoftBreak if self.is_open || !self.is_in_paragraph => {
                self.line_breaks.push(self.document.text.len());
                self.push("\n");
            }
            Event::SoftBreak => {}
            Event::HardBreak => {
                self.ensure_open();
                self.document.breaks.push((self.document.text.len(), self.document.figures.len()));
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
                self.is_in_paragraph = true;
                self.open(Kind::Text, BODY_LINE);
                // The original keeps the spaces before a paragraph.
                let line = self.source[..range.start].rfind('\n').map_or(0, |at| at + 1);
                let before = &self.source[line..range.start];
                let is_formula = math::next_mark(&self.source[range.start..], self.formulas.len()).is_some_and(|(mark, index)| mark.start == 0 && self.formulas[index].is_display);
                if self.lists.is_empty() && self.quotes.is_empty() && !is_formula && before.bytes().all(|b| b == b' ') {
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
                self.document.quotes.push(Quote { blocks: first..first, left: self.left, below: 0. });
                self.quotes.push(self.document.quotes.len() - 1);
                self.left += QUOTE_INDENT;
                self.with(|style| (style.italic, style.ink) = (true, Ink::Dim));
            }
            Tag::CodeBlock(kind) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        let (kind, id) = blocks::info(&info);
                        self.block_id = id;
                        let is_block = blocks::KINDS.contains(&kind.as_str());
                        // On the page of the original, blocks have no space around them.
                        self.margin(if is_block { 0. } else { 0.4 });
                        if is_block && !is_closed(&self.source[range]) {
                            self.pending("Drawing…");
                            self.is_hidden = true;
                            return;
                        }
                        kind
                    },
                    CodeBlockKind::Indented => {
                        self.margin(0.4);
                        String::new()
                    }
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
                let depth = self.lists.len();
                let list = self.lists.last_mut().expect("an item is in a list");
                self.marker = Some(match &mut list.number {
                    Some(number) => {
                        *number += 1;
                        Marker::Number(format!("{}.", *number - 1))
                    }
                    None => Marker::Bullet(depth),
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
            Tag::Link { dest_url, link_type, title, .. } => {
                let address = if link_type == pulldown_cmark::LinkType::Email { format!("mailto:{dest_url}") } else { resolve(&dest_url, self.context.base) };
                let link = is_safe_link(&address).then(|| {
                    self.document.links.push(address);
                    self.document.links.len() as u32 - 1
                });
                self.document.titles.extend(link.filter(|_| !title.is_empty()).map(|link| (Titled::Link(link), title.to_string())));
                self.with(|style| style.link = link.or(style.link));
            }
            Tag::Image { dest_url, title, .. } => {
                let alt = label(&self.source[range]);
                match image_address(&dest_url, self.context.base) {
                    Some(address) => {
                        self.ensure_open();
                        let origin = if dest_url.starts_with("asset:paste-") { figure::Origin::Pasted } else { figure::Origin::Text };
                        self.figure(figure::Kind::Image { address, alt, origin }, "", None, self.document.text.len());
                        let image = self.document.figures.len() - 1;
                        self.document.titles.extend((!title.is_empty()).then(|| (Titled::Image(image), title.to_string())));
                    }
                    None => self.push(&alt),
                }
                self.is_hidden = true;
            }
            _ => {}
        }
    }

    /// Shows the code block that has just ended as a block of its kind.
    fn block(&mut self, kind: &str, range: Range<usize>) {
        let source = self.document.text[range.clone()].to_string();
        let Block { above, left, marker, .. } = self.document.blocks.pop().expect("the code is a block");
        self.document.text.truncate(range.start);
        // Only the code itself is written in the style of code.
        self.document.runs.retain(|(run, _)| run.start < range.start);
        (self.marker, self.margin) = (marker, above);
        let id = self.block_id.take();
        let kind = match kind {
            "check" => match blocks::Check::parse(&source) {
                Ok(check) => {
                    let state = id.as_ref().zip(self.context.learn).map(|(id, learn)| learn[id].clone()).unwrap_or_default();
                    Kind::Check { id, check, state }
                }
                Err(_) => {
                    self.margin(0.55);
                    Kind::Broken { source, reason: "Unable to render visual. Showing source." }
                }
            },
            kind => {
                self.open(Kind::Figure, BODY_LINE);
                self.document.blocks.last_mut().expect("a block is open").left = left;
                self.figure(if kind == "show" { figure::Kind::Show } else { figure::Kind::Mermaid }, &source, id, range.start);
                return self.close();
            }
        };
        self.open(kind, BODY_LINE);
        self.close();
    }

    fn end(&mut self, tag: TagEnd, range: Range<usize>) {
        match tag {
            TagEnd::Paragraph => {
                self.is_in_paragraph = false;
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
                self.padding += self.margin + 0.05;
                self.document.quotes[quote].blocks.end = self.document.blocks.len();
                self.document.quotes[quote].below = self.padding;
                self.margin = 1.;
            }
            TagEnd::CodeBlock if self.document.blocks.last().is_some_and(|block| matches!(block.kind, Kind::Pending)) => self.is_hidden = false,
            TagEnd::CodeBlock => {
                self.styles.pop();
                // The original leaves out the last line break and one empty line before it.
                let start = self.document.blocks.last().map_or(0, |block| block.range.start);
                let code = &self.document.text[start..];
                let end = start + code.strip_suffix('\n').map_or(code, |code| code.strip_suffix('\n').unwrap_or(code)).len();
                self.document.text.truncate(end);
                if let Some((run, _)) = self.document.runs.last_mut() {
                    run.end = run.end.min(end);
                }
                if self.document.runs.last().is_some_and(|(run, _)| run.start >= run.end) {
                    self.document.runs.pop();
                }
                self.close();
                let Some(Block { kind: Kind::Code { language }, range, .. }) = self.document.blocks.last() else { return };
                let (language, range) = (language.clone(), range.clone());
                if blocks::KINDS.contains(&language.as_str()) {
                    self.block(&language, range);
                    if !matches!(self.document.blocks.last(), Some(Block { kind: Kind::Broken { .. }, .. })) {
                        return;
                    }
                } else {
                    super::highlight::highlight(&mut self.document, &language, range);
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
            TagEnd::Image => self.is_hidden = false,
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Link => drop(self.styles.pop()),
            _ => {}
        }
    }
}

/// Whether a fenced block has its closing line. While an answer arrives, the last block may not.
fn is_closed(block: &str) -> bool {
    let fence = block.trim_start_matches([' ', '>']);
    let mark = fence.chars().next().unwrap_or('`');
    let width = fence.len() - fence.trim_start_matches(mark).len();
    let last = block.trim_end().lines().skip(1).last().unwrap_or_default().trim_matches([' ', '\t', '>']);
    // The original waits only for blocks between backticks.
    mark == '~' || (last.len() >= width && last.bytes().all(|b| b == b'`'))
}

/// The words of an image as they were written, from `![words](address)`.
fn label(image: &str) -> String {
    let (mut depth, mut is_escaped, mut words) = (0, false, String::new());
    for c in image.chars().skip(2) {
        match c {
            _ if std::mem::take(&mut is_escaped) => {
                if !c.is_ascii_punctuation() {
                    words.push('\\');
                }
            }
            '\\' => {
                is_escaped = true;
                continue;
            }
            '[' => depth += 1,
            ']' if depth == 0 => break,
            ']' => depth -= 1,
            _ => {}
        }
        words.push(c);
    }
    words
}

/// A relative address, as seen from the page the document came from.
fn resolve(address: &str, base: Option<&str>) -> String {
    let Some(base) = base.filter(|_| !address.starts_with('#')).and_then(|base| Url::parse(base).ok()) else { return address.to_string() };
    match Url::parse(address) {
        Err(url::ParseError::RelativeUrlWithoutBase) => base.join(address).map_or(address.to_string(), Into::into),
        _ => address.to_string(),
    }
}

/// Where an image comes from: `asset:name.png`, image data or the web. None for anything else.
fn image_address(address: &str, base: Option<&str>) -> Option<String> {
    if let Some(name) = address.get(..6).filter(|start| start.eq_ignore_ascii_case("asset:")).map(|_| &address[6..]) {
        return assets::is_image(name).then(|| format!("asset:{name}"));
    }
    let address = resolve(address, base);
    let probe = address.chars().filter(|c| *c > ' ').take(40).collect::<String>().to_lowercase();
    let is_data = || ["png", "jpg", "jpeg", "gif", "webp", "svg", "svg+xml"].iter().any(|kind| probe.starts_with(&format!("data:image/{kind};base64,")));
    let is_image = ["https://", "http://", "/", "./", "../"].iter().any(|start| probe.starts_with(start)) || is_data();
    is_image.then(|| raw_address(&address).unwrap_or(address))
}

/// GitHub shows a page for the address of a file. The file itself is somewhere else.
fn raw_address(address: &str) -> Option<String> {
    let url = Url::parse(address).ok().filter(|url| url.scheme() == "https" && url.host_str() == Some("github.com"))?;
    let parts: Vec<&str> = url.path_segments()?.filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [owner, repo, "blob" | "raw", reference, path @ ..] if !path.is_empty() => Some(format!("https://raw.githubusercontent.com/{owner}/{repo}/{reference}/{}", path.join("/"))),
        _ => None,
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
        let is_plain = style.link.is_none() && !style.code && !style.is_hidden && style.face != Face::Mono;
        let (mut start, mut at) = (run.start, run.start);
        while is_plain && at < run.end {
            // Nothing stands between two blocks in the text, so the search must stop at the end of each.
            let next = document.blocks.partition_point(|block| block.range.end <= at);
            let block = document.blocks.get(next).map_or(at..run.end, |block| if block.range.start <= at { block.range.clone() } else { at..block.range.start });
            let end = block.end.min(run.end);
            let Some((found, address)) = next_bare_link(&document.text[block.start..end], at - block.start) else {
                at = end;
                continue;
            };
            let found = block.start + found.start..block.start + found.end;
            if found.start > start {
                runs.push((start..found.start, style));
            }
            document.links.push(address);
            runs.push((found.clone(), Style { link: Some(document.links.len() as u32 - 1), ..style }));
            (start, at) = (found.end, found.end);
        }
        if start < run.end {
            runs.push((start..run.end, style));
        }
    }
    document.runs = runs;
}

/// The first address in `text` after `from`, and where it leads.
pub(super) fn next_bare_link(text: &str, from: usize) -> Option<(Range<usize>, String)> {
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
            let document = parse_in(markdown, Context { base: sample["base"].as_str(), ..Default::default() });
            let text: String = document.text.char_indices().filter(|(at, _)| !document.uncounted.contains(at)).map(|(_, c)| c).collect();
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
    fn places_in_a_file_count_utf16_units_and_leave_out_lost_line_breaks() {
        let document = Document { text: "a👩b漢c".into(), ..Default::default() };
        assert_eq!(&document.text[document.passage_from_file(3..5)], "b漢");
        assert_eq!((document.passage_from_file(5..99), document.passage_from_file(1..99)), (9..10, 1..10));
        assert_eq!((document.place_in_file(5), document.place_in_file(9)), (3, 5));
        let document = parse("**ab**\n*cd* e\nf");
        assert_eq!((document.text.as_str(), document.uncounted.as_slice()), ("ab\ncd e\nf", [2].as_slice()));
        assert_eq!((document.passage_from_file(0..2), document.passage_from_file(2..4)), (0..2, 3..5));
        assert_eq!((document.place_in_file(2), document.place_in_file(3), document.place_in_file(5)), (2, 2, 4));
    }

    #[test]
    fn copied_formulas_are_written_in_tex() {
        let document = parse("so $x^2$ is\n\n$$y$$");
        let from = document.text.find("is").unwrap();
        assert_eq!((document.words(&(0..from)), document.words(&(4..5)), document.words(&(from + 1..document.text.len()))), ("so $x^2$ ".into(), "$x^2$".into(), "s$$y$$".into()));
    }

    #[test]
    fn only_two_tildes_delete_text() {
        let document = parse("~one~ and ~~two~~");
        let struck: Vec<_> = document.runs.iter().filter(|(_, style)| style.strike).map(|(range, _)| &document.text[range.clone()]).collect();
        assert_eq!((document.text.as_str(), struck), ("~one~ and two", vec!["two"]));
    }

    #[test]
    fn links_and_images_keep_their_titles() {
        let document = parse("[a](https://a.example) [b](https://b.example \"More \\\"here\\\"\") ![c](https://c.example/c.png 'A picture')");
        assert_eq!(document.titles, [(Titled::Link(1), "More \"here\"".to_string()), (Titled::Image(0), "A picture".to_string())]);
        assert_eq!((document.title_of(Titled::Link(0)), document.title_of(Titled::Image(0))), (None, Some("A picture")));
    }

    #[test]
    fn bare_addresses_become_links_without_their_punctuation() {
        let document = parse("See https://example.com/a(b), or (www.example.org).");
        assert_eq!(document.links, ["https://example.com/a(b)", "http://www.example.org"]);
    }

    #[test]
    fn a_bare_address_ends_with_its_block() {
        let document = parse("see https://b.example\n\n1. three\n2. four\n\nwww.c.example");
        assert_eq!(document.links, ["https://b.example", "http://www.c.example"]);
        let linked: Vec<_> = document.runs.iter().filter(|(_, style)| style.link.is_some()).map(|(run, _)| &document.text[run.clone()]).collect();
        assert_eq!(linked, ["https://b.example", "www.c.example"]);
    }

    #[test]
    fn unsafe_addresses_are_only_text() {
        assert!(parse("[x](java\tscript:alert)").links.is_empty());
        assert!(!is_safe_link("java\tscript:alert(1)") && !is_safe_link("data:text/html,x") && is_safe_link("notes/a:b.md"));
    }

    #[test]
    fn blocks_have_no_space_of_their_own_around_them() {
        let quiz = "```check\n{\"question\":\"?\",\"options\":[\"a\",\"b\"],\"answer\":0}\n```";
        let document = parse(&format!("a\n\n```show\n<p>x</p>\n```\n\n{quiz}\n\nb\n\n```check\nbroken\n```\n\nc"));
        assert_eq!(document.blocks.iter().map(|block| block.above).collect::<Vec<_>>(), [0., 0.85, 0., 0., 0.85, 1.]);
    }

    #[test]
    fn bullets_know_how_deep_they_are_and_quotes_reach_below_their_text() {
        let markers: Vec<_> = parse("- a\n  - b\n    - c").blocks.into_iter().map(|block| block.marker).collect();
        assert_eq!(markers, [1, 2, 3].map(|depth| Some(Marker::Bullet(depth))));
        let document = parse("> a\n>\n> > b\n\nc");
        let below: Vec<f32> = document.quotes.iter().map(|quote| (quote.below * 100.).round() / 100.).collect();
        assert_eq!(below, [1.95, 0.9], "the outer bar goes on below the inner one");
        assert!((document.blocks[2].above - 2.95).abs() < 0.001);
    }

    #[test]
    fn every_item_of_a_list_has_one_marker() {
        let markers: Vec<_> = parse("3. a\n\n   b\n4. c\n   - [x] d\n5.").blocks.into_iter().map(|block| block.marker).collect();
        let number = |n: &str| Some(Marker::Number(n.into()));
        assert_eq!(markers, [number("3."), None, number("4."), Some(Marker::Task(true)), number("5.")]);
    }
}
