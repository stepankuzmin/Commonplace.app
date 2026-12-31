//! Breaks a document into lines once, at 100% zoom. The canvas view paints the same lines at every zoom,
//! so a line never breaks differently while the canvas view zooms.

use super::{
    figure::{self, Figure, Key, Measure, Origin, Piece, Size, Sizes, Web},
    highlight,
    markdown::{BODY, Block, ParsedText, Face, Ink, Kind, Marker, Style, Weight},
    remote::names,
};
use crate::book::blocks::Check;
use gpui::{Font, FontId, FontStyle, FontWeight, GlyphId, Hsla, SharedString, TextRun, TextSystem, WindowTextSystem, font, px};
use serde_json::Value;
use std::{
    collections::HashMap,
    ops::Range,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

/// The space a document is laid out in, and what is known about the figures in it.
#[derive(Clone, Copy)]
pub struct Room<'a> {
    pub width: f32,
    /// The size of the document's text.
    pub em: f32,
    pub sizes: Option<&'a Sizes>,
    /// The widths that a person gave to images, by the index of the figure.
    pub resized: Option<&'a HashMap<usize, f32>>,
}

impl Room<'_> {
    /// Room for words without figures.
    pub fn plain(width: f32, em: f32) -> Room<'static> {
        Room { width, em, sizes: None, resized: None }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Glyph {
    /// Where its character starts in the text.
    pub index: u32,
    /// From the start of the line.
    pub x: f32,
    pub id: GlyphId,
}

/// Neighbouring glyphs of a line that look the same.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub glyphs: (u32, u32),
    pub font: FontId,
    pub size: f32,
    pub is_emoji: bool,
    pub ink: Ink,
    pub is_link: bool,
    pub is_struck: bool,
    /// Where the letters stand, from the top of the line.
    pub baseline: f32,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub range: Range<usize>,
    pub x: f32,
    pub y: f32,
    /// Without the spaces at its end.
    pub width: f32,
    pub height: f32,
    /// How far a tall figure pushes the letters down.
    pub raised: f32,
    pub glyphs: Range<usize>,
    pub spans: Range<usize>,
    /// The space this line belongs to, such as a table cell, or the whole width.
    pub column: Range<f32>,
    /// Which wide box the line scrolls sideways with.
    pub wide: Option<u32>,
}

/// A code block or a table. When its content is wider than the page, it scrolls sideways.
#[derive(Clone, Debug)]
pub struct Wide {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// How far the content reaches past the right edge.
    pub overflow: f32,
    pub code: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    CodeBox,
    /// The box around a diagram, a page, a quiz or the source of a broken block.
    Frame,
    /// The box of a block that is still arriving.
    Pending,
    /// The box behind an image in the dark theme.
    Matte,
    /// An option of a quiz: the index of its block, its own number, and whether it was right or wrong.
    Choice(usize, usize, Option<bool>),
    Explanation,
    /// The button that starts a quiz again, by the index of its block.
    Again(usize),
    /// The bar that asks for the web, and its buttons.
    Banner,
    Allow(Allow),
    InlineCode,
    /// Behind the name of a quick question.
    Pill,
    /// Behind added and removed code, in the light and the dark theme.
    Wash(u32, u32),
    QuoteBar,
    Rule,
    HeadRule,
}

/// What a button does that stands above a text and asks for the web.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Allow {
    /// Loads the pictures of this text.
    Images,
    AllImages,
    /// Lets the model use the web for this answer.
    Search,
    AllSearch,
    NoSearch,
}

impl Allow {
    const IMAGES: [Allow; 2] = [Allow::AllImages, Allow::Images];
    const SEARCH: [Allow; 3] = [Allow::NoSearch, Allow::AllSearch, Allow::Search];

    pub fn words(self) -> &'static str {
        match self {
            Allow::Images | Allow::Search => "Allow",
            Allow::AllImages | Allow::AllSearch => "Allow until I quit",
            Allow::NoSearch => "Don't allow",
        }
    }

    /// Whether it is the smallest step that lets the document go on. It has a frame, and the others are only words.
    pub fn is_main(self) -> bool {
        matches!(self, Allow::Images | Allow::Search)
    }
}

/// A filled shape behind the text.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub paint: Paint,
    pub wide: Option<u32>,
}

/// A bullet, a number or a check box, which is not part of the text.
/// A piece of a figure, or the whole of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// An index into `Document::figures`.
    pub figure: usize,
    pub piece: usize,
    pub key: Key,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub wide: Option<u32>,
    /// Whether its size is only a guess.
    pub is_unknown: bool,
}

/// Words that are not part of the document's text, such as those of a quiz.
#[derive(Clone, Debug)]
pub struct Inset {
    pub x: f32,
    pub y: f32,
    pub layout: Arc<TextLayout>,
    /// The first of its wide boxes in the layout around it.
    pub wide: usize,
}

#[derive(Clone, Debug)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub kind: MarkKind,
}

#[derive(Clone, Debug)]
pub enum MarkKind {
    Dot { radius: f32, depth: usize },
    /// Glyphs of the number in `TextLayout::glyphs`, and where they stand.
    Number { spans: Range<usize>, glyphs: Range<usize> },
    Box { is_checked: bool, size: f32 },
}

#[derive(Debug, Default)]
pub struct TextLayout {
    pub parsed: Arc<ParsedText>,
    pub lines: Vec<Line>,
    pub glyphs: Vec<Glyph>,
    pub spans: Vec<Span>,
    pub shapes: Vec<Shape>,
    pub marks: Vec<Mark>,
    pub wides: Vec<Wide>,
    pub figures: Vec<Placed>,
    pub insets: Vec<Inset>,
    pub height: f32,
}

/// A font that the person can choose.
pub struct ChosenFont {
    /// Its name in the preferences.
    pub setting: &'static str,
    /// The font until the person chooses one.
    pub usual: &'static str,
    chosen: RwLock<Option<SharedString>>,
}

pub static READING_FONT: ChosenFont = ChosenFont::new("reading-font", "Charter");
pub static WRITING_FONT: ChosenFont = ChosenFont::new("writing-font", "Menlo");

impl ChosenFont {
    const fn new(setting: &'static str, usual: &'static str) -> ChosenFont {
        ChosenFont { setting, usual, chosen: RwLock::new(None) }
    }

    pub fn name(&self) -> SharedString {
        self.chosen.read().expect("no thread panics with it").clone().unwrap_or(SharedString::new_static(self.usual))
    }

    /// A font that is not on this Mac gives way to the usual one.
    pub fn choose(&self, name: Option<String>, system: &TextSystem) {
        *self.chosen.write().expect("no thread panics with it") = name.filter(|name| is_usable(name, system)).map(SharedString::from);
    }
}

/// The fonts on this Mac that text can be shown in, by name. It loads each of them, which takes a moment.
pub fn font_names(system: &TextSystem) -> Vec<String> {
    // The names of the fonts that macOS keeps for itself start with a dot.
    let mut names: Vec<String> = system.all_font_names().into_iter().filter(|name| !name.starts_with('.') && is_usable(name, system)).collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

/// GPUI takes another font for one that is missing or has no Latin letters.
fn is_usable(name: &str, system: &TextSystem) -> bool {
    let id = system.resolve_font(&font(name.to_string()));
    system.get_font_for_id(id).is_some_and(|font| font.family == name)
}

pub fn font_for(face: Face, weight: Weight, italic: bool) -> Font {
    let mut font = font(match face {
        Face::Doc => READING_FONT.name(),
        Face::Ui => ".SystemUIFont".into(),
        Face::Mono => "Menlo".into(),
    });
    font.weight = match weight {
        Weight::Regular => FontWeight::NORMAL,
        // Many fonts have no weight between regular and bold.
        Weight::Semibold if face == Face::Ui => FontWeight::SEMIBOLD,
        Weight::Semibold | Weight::Bold => FontWeight::BOLD,
    };
    font.style = if italic { FontStyle::Italic } else { FontStyle::Normal };
    font
}

/// A paragraph on one endless line.
#[derive(Default)]
struct Shaped {
    glyphs: Vec<Glyph>,
    /// For each glyph, its font, size, whether it is an emoji and the index of its style.
    looks: Vec<(FontId, f32, bool, usize)>,
    /// The glyphs that stand for figures.
    figures: Vec<Stand>,
    width: f32,
}

/// A piece of a figure in a line of text.
#[derive(Clone)]
struct Stand {
    glyph: usize,
    figure: usize,
    piece: usize,
    size: Piece,
    /// An image hangs from the top of its line. Everything else stands on it.
    hangs: bool,
    is_unknown: bool,
}

/// A place where a line may end: the first character and the first glyph after it.
#[derive(Clone, Copy, PartialEq)]
struct Cut {
    text: usize,
    glyph: usize,
}

/// The picture of a region of a PDF takes at most this share of the width, and is this many letters high.
const REGION: (f32, f32) = (0.58, 13.);
/// In the dark theme images stand on light paper, which reaches this far past them.
pub const PAPER: f32 = 9.;
/// Whether they do. Every thread that lays out text needs it.
static HAS_PAPER: AtomicBool = AtomicBool::new(false);

/// Says which theme the texts are laid out for. Returns whether that changes texts with images.
pub fn set_dark(is_dark: bool) {
    HAS_PAPER.store(is_dark, Ordering::Relaxed);
}

/// The size of an image with the paper around it. It is no wider than its line.
fn image_size((width, height): (f32, f32), chosen: Option<f32>, room: f32, paper: f32) -> (f32, f32) {
    let w = chosen.unwrap_or(width + 2. * paper).min(room).max(2. * paper + 1.);
    (w, height * (w - 2. * paper) / width + 2. * paper)
}

#[test]
fn the_paper_of_an_image_stands_around_it() {
    assert_eq!(image_size((200., 100.), None, 400., 0.), (200., 100.));
    assert_eq!(image_size((200., 100.), None, 400., PAPER), (218., 118.));
    assert_eq!(image_size((800., 400.), None, 418., PAPER), (418., 218.), "a wide image has room for its paper");
    assert_eq!(image_size((200., 100.), Some(118.), 400., PAPER), (118., 68.));
}

/// The space before and after inline code, in the size of its letters.
const CODE_SPACE: f32 = 0.38;

/// How far the number of a list may stand out to the left of the text. A card has a little more space there.
const HANG: f32 = 14.;

struct Builder<'a> {
    layout: TextLayout,
    system: &'a WindowTextSystem,
    room: Room<'a>,
    /// The size of the document's text.
    em: f32,
    width: f32,
}

pub fn lay_out(parsed: Arc<ParsedText>, room: Room, system: &WindowTextSystem) -> TextLayout {
    let em = room.em;
    let mut builder = Builder { layout: TextLayout { parsed: parsed.clone(), ..Default::default() }, system, room, em, width: room.width };
    let mut y = builder.banner();
    let mut tops = Vec::with_capacity(parsed.blocks.len() + 1);
    let mut index = 0;
    while index < parsed.blocks.len() {
        let block = &parsed.blocks[index];
        y += block.above * em;
        tops.push(y);
        if let Kind::Cell { table, .. } = block.kind {
            let count = parsed.blocks[index..].iter().take_while(|b| matches!(b.kind, Kind::Cell { table: t, .. } if t == table)).count();
            y = builder.table(&parsed.blocks[index..index + count], y);
            tops.resize(index + count, y);
            index += count;
            continue;
        }
        y = builder.block(block, index, y);
        index += 1;
    }
    tops.push(y);
    let mut end = y;
    for quote in &parsed.quotes {
        let (Some(&top), Some(last)) = (tops.get(quote.blocks.start), quote.blocks.end.checked_sub(1)) else { continue };
        // The bar ends below the space after its last block.
        let bottom = tops.get(last + 1).map_or(y, |next| next - parsed.blocks.get(last + 1).map_or(0., |b| b.above * em));
        builder.layout.shapes.push(Shape { x: quote.left * em, y: top, w: 2., h: bottom - top + quote.below * em, paint: Paint::QuoteBar, wide: None });
        end = end.max(bottom + quote.below * em);
    }
    builder.layout.height = end;
    builder.layout
}

impl Builder<'_> {
    fn block(&mut self, block: &Block, index: usize, y: f32) -> f32 {
        let left = block.left * self.em;
        let column = left..self.width.max(left + 20.);
        let first = self.layout.lines.len();
        let bottom = match &block.kind {
            Kind::Rule => {
                let width = (column.end - column.start) * 0.55;
                let x = column.start + (column.end - column.start - width) / 2.;
                self.layout.shapes.push(Shape { x, y, w: width, h: 1., paint: Paint::Rule, wide: None });
                y + 1.
            }
            Kind::Code { .. } => self.code(block, column, y),
            Kind::Figure => self.figure(block, column, y),
            Kind::Check { check, state, .. } => self.check(check, state, index, column, y),
            Kind::Broken { source, reason } => self.broken(source, reason, column, y),
            Kind::Pending => {
                let em = self.em * 0.86;
                let bottom = self.paragraph(block, column.start + 0.9 * em..column.end - 0.9 * em, y + 0.7 * em, None) + 0.7 * em;
                self.shape_behind(column.start, y, column.end - column.start, bottom - y, Paint::Pending);
                bottom
            }
            Kind::Text | Kind::Cell { .. } => self.paragraph(block, column, y, None),
        };
        if let Some(marker) = &block.marker {
            self.marker(marker, left, first, block);
        }
        bottom
    }

    fn shape_behind(&mut self, x: f32, y: f32, w: f32, h: f32, paint: Paint) {
        self.layout.shapes.push(Shape { x, y, w, h, paint, wide: None });
    }

    /// A formula, a diagram or a page on lines of its own.
    fn figure(&mut self, block: &Block, column: Range<f32>, y: f32) -> f32 {
        let index = block.figures.start;
        let parsed = self.layout.parsed.clone();
        let figure = &parsed.figures[index];
        if figure.is_boxed() { self.boxed(index, column, y) } else { self.formula(block, index, column, y) }
    }

    /// The measure of a figure, if it is known.
    fn size(&self, key: &Key) -> Size {
        self.room.sizes.map_or(Size::Unknown, |sizes| sizes.get(key))
    }

    /// A formula in the middle of the page. A formula that is too wide scrolls sideways.
    fn formula(&mut self, block: &Block, index: usize, column: Range<f32>, y: f32) -> f32 {
        let parsed = self.layout.parsed.clone();
        let figure = &parsed.figures[index];
        let key = figure.key(0., 0.);
        let em = self.em * figure.size;
        let measure = match self.size(&key) {
            Size::Known(measure) => measure,
            // Until it is drawn, it takes about as much room as most formulas.
            _ => Measure { pieces: vec![Piece { width: (figure.source.len() as f32 * 0.4).min((column.end - column.start) / em), above: 1.3, below: 0.9 }], has_tag: false },
        };
        if matches!(self.size(&key), Size::Failed) {
            return self.source_of(&figure.source, column.start, y, column.end - column.start).1;
        }
        let is_unknown = matches!(self.size(&key), Size::Unknown);
        let (body, tag) = measure.pieces.split_at(measure.pieces.len() - measure.has_tag as usize);
        let room = column.end - column.start;
        let width = body.iter().map(|piece| piece.width * em).sum::<f32>();
        let above = measure.pieces.iter().map(|piece| piece.above * em).fold(0., f32::max);
        let height = above + measure.pieces.iter().map(|piece| piece.below * em).fold(0., f32::max);
        let wide = (width > room).then(|| {
            self.layout.wides.push(Wide { x: column.start, y, width: room, height, overflow: width - room, code: None });
            self.layout.wides.len() as u32 - 1
        });
        let left = column.start + ((room - width) / 2.).max(0.);
        let mut x = left;
        for (at, piece) in body.iter().chain(tag).enumerate() {
            let is_tag = at >= body.len();
            let from = if is_tag { column.end - piece.width * em } else { x };
            let (w, top) = (piece.width * em, y + above - piece.above * em);
            self.layout.figures.push(Placed { figure: index, piece: at, key, x: from, y: top, w, h: (piece.above + piece.below) * em, wide: wide.filter(|_| !is_tag), is_unknown });
            x += w;
        }
        let glyphs = self.layout.glyphs.len();
        self.layout.glyphs.push(Glyph { index: block.range.start as u32, x: 0., id: GlyphId(0) });
        let spans = self.layout.spans.len()..self.layout.spans.len();
        self.layout.lines.push(Line { range: block.range.clone(), x: left, y, width, height, raised: above - self.baseline(&BODY, block.line * self.em), glyphs: glyphs..glyphs + 1, spans, column, wide });
        y + height
    }

    /// A diagram or a page in a box.
    fn boxed(&mut self, index: usize, column: Range<f32>, y: f32) -> f32 {
        let parsed = self.layout.parsed.clone();
        let figure = &parsed.figures[index];
        let em = self.em;
        let is_diagram = figure.kind == figure::Kind::Mermaid;
        // A diagram keeps room at its corner for the button that enlarges it.
        let (right, y) = if is_diagram { (column.end - 15., y + 10.) } else { (column.end, y) };
        let (pad_x, pad_y) = (em + 1., 0.85 * em + 1.);
        let room = (right - column.start - 2. * pad_x).max(20.);
        let key = figure.key(room, em);
        let frame = self.layout.shapes.len();
        self.shape_behind(column.start, y, right - column.start, 0., Paint::Frame);
        let least = if is_diagram { 3.5 * em } else { 0. };
        let place = |builder: &mut Self, w: f32, h: f32, is_unknown: bool| {
            let top = y + pad_y + (least - h).max(0.) / 2.;
            let wide = (w > room + 0.5).then(|| {
                builder.layout.wides.push(Wide { x: column.start + 1., y: y + 1., width: right - column.start - 2., height: h + 2. * pad_y - 2., overflow: w - room, code: None });
                builder.layout.wides.len() as u32 - 1
            });
            builder.layout.figures.push(Placed { figure: index, piece: 0, key, x: column.start + pad_x, y: top, w, h, wide, is_unknown });
        };
        let height = match self.size(&key) {
            Size::Known(measure) => {
                let piece = measure.pieces[0];
                // A diagram is as wide as its box, whatever size it was drawn at.
                let scale = if is_diagram { room / piece.width } else { 1. };
                place(self, piece.width * scale, piece.above * scale, false);
                (piece.above * scale).max(least)
            }
            Size::Failed => {
                let reason = if is_diagram { "Mermaid could not render this diagram. Showing source." } else { "Unable to render visual. Showing source." };
                self.broken(&figure.source, reason, column.start + pad_x..right - pad_x, y + pad_y) - y - pad_y
            }
            Size::Unknown => {
                // A page at another width keeps its last height until it is drawn again.
                let last = self.room.sizes.and_then(|sizes| sizes.last(&key)).filter(|_| !is_diagram);
                let height = last.unwrap_or(3.5 * em).max(3.5 * em);
                place(self, room, height, true);
                let words = if is_diagram { "Drawing diagram…" } else { "Drawing…" };
                let style = Style { face: Face::Ui, size: 0.85, weight: Weight::Semibold, ink: Ink::Dim, ..BODY };
                let layout = self.words(words, style, 1.72 * 0.85, room);
                let width = layout.lines[0].width;
                self.inset(layout, column.start + pad_x + (room - width) / 2., y + pad_y + (height - 1.72 * 0.85 * em) / 2.);
                height
            }
        };
        let bottom = y + height + 2. * pad_y;
        self.layout.shapes[frame].h = bottom - y;
        bottom
    }

    /// The TeX of a formula that could not be drawn. Returns where it ends to the right and below.
    fn source_of(&mut self, tex: &str, x: f32, y: f32, room: f32) -> (f32, f32) {
        let words = self.words(tex, Style { face: Face::Mono, size: 0.82, code: true, ..BODY }, 1.72, room);
        (x + words.lines[0].width, self.inset(words, x, y))
    }

    /// The bar above a text that asks for the web: for its answer, or for the pictures in it. Returns where the text starts.
    fn banner(&mut self) -> f32 {
        let parsed = self.layout.parsed.clone();
        let (words, buttons) = match &parsed.wish {
            Some(wish) => (wish.clone(), &Allow::SEARCH[..]),
            None if parsed.figures.iter().any(|figure| figure.web == Web::Blocked) => (format!("Web images from {}", names(&parsed.blocked_sites)), &Allow::IMAGES[..]),
            None => return 0.,
        };
        let em = self.em;
        let (pad_x, pad_y, gap) = (0.8 * em, 0.5 * em, 0.3 * em);
        let style = Style { face: Face::Ui, size: 0.86, ..BODY };
        let label = |allow: &Allow| self.words(allow.words(), Style { weight: Weight::Semibold, ink: if allow.is_main() { Ink::Heading } else { Ink::Dim }, ..style }, 1.3, 1e4);
        let buttons: Vec<_> = buttons.iter().map(|allow| (*allow, label(allow))).map(|(allow, label)| (allow, label.lines[0].width + 1.4 * em, label)).collect();
        let room = (self.width - 2. * pad_x).max(em);
        let words = self.words(&words, style, 1.3, room);
        let height = buttons[0].2.height + 0.5 * em;
        let row_width = |row: &[(Allow, f32, Arc<TextLayout>)]| row.iter().map(|(_, width, _)| width + gap).sum::<f32>() - gap;
        // The buttons stand beside the words, or below them on a narrow card, and there each in a line of its own if they do not fit.
        let is_beside = words.lines.len() == 1 && words.lines[0].width + 0.8 * em + row_width(&buttons) <= room;
        let rows: Vec<_> = if row_width(&buttons) <= room { vec![&buttons[..]] } else { buttons.chunks(1).collect() };
        let below = rows.len() as f32 * (height + gap) - gap;
        let inner = if is_beside { words.height.max(height) } else { words.height + 0.4 * em + below };
        self.shape_behind(0., 0., self.width, inner + 2. * pad_y, Paint::Banner);
        self.inset(words.clone(), pad_x, if is_beside { pad_y + (inner - words.height) / 2. } else { pad_y });
        let mut y = if is_beside { pad_y + (inner - height) / 2. } else { pad_y + inner - below };
        for row in rows {
            let mut x = self.width - pad_x - row_width(row);
            for (allow, width, label) in row {
                self.shape_behind(x, y, *width, height, Paint::Allow(*allow));
                self.inset(label.clone(), x + 0.7 * em, y + 0.25 * em);
                x += width + gap;
            }
            y += height + gap;
        }
        inner + 2. * pad_y + 0.9 * em
    }

    /// The size of an image in a line. One that waits for a click has none, and shows its words like one that cannot be shown.
    fn size_in_line(&self, figure: &Figure) -> Size {
        let is_waiting = matches!(figure.kind, figure::Kind::Image { .. }) && figure.web == Web::Blocked;
        if is_waiting { Size::Failed } else { self.size(&figure.key(0., 0.)) }
    }

    /// Lays out words that are not in the text.
    fn words(&self, text: &str, style: Style, line: f32, width: f32) -> Arc<TextLayout> {
        let block = Block { range: 0..text.len(), figures: 0..0, kind: Kind::Text, above: 0., left: 0., line, marker: None, is_upper: false };
        let parsed = ParsedText { text: text.to_string(), runs: vec![(0..text.len(), style)], blocks: vec![block], ..Default::default() };
        Arc::new(lay_out(Arc::new(parsed), Room::plain(width, self.em), self.system))
    }

    /// Puts words at a place and returns where they end.
    fn inset(&mut self, layout: Arc<TextLayout>, x: f32, y: f32) -> f32 {
        let bottom = y + layout.height;
        let wide = self.layout.wides.len();
        self.layout.wides.extend(layout.wides.iter().map(|wide| Wide { x: x + wide.x, y: y + wide.y, code: None, ..wide.clone() }));
        self.layout.insets.push(Inset { x, y, layout, wide });
        bottom
    }

    fn broken(&mut self, source: &str, reason: &str, column: Range<f32>, y: f32) -> f32 {
        let em = self.em;
        let (pad_x, pad_y) = (0.9 * em + 1., 0.75 * em + 1.);
        let width = column.end - column.start - 2. * pad_x;
        let note = Style { face: Face::Ui, size: 0.82, weight: Weight::Semibold, ink: Ink::Warning, ..BODY };
        let code = Style { face: Face::Mono, size: 0.8, ..BODY };
        let text = format!("{reason}{source}");
        let block = |range: Range<usize>, kind, above, line| Block { range, figures: 0..0, kind, above, left: 0., line, marker: None, is_upper: false };
        let blocks = vec![block(0..reason.len(), Kind::Text, 0., 1.72 * 0.82), block(reason.len()..text.len(), Kind::Code { language: String::new() }, 0.55, 1.24)];
        let runs = vec![(0..reason.len(), note), (reason.len()..text.len(), code)];
        let parsed = ParsedText { text, runs, blocks, ..Default::default() };
        let frame = self.layout.shapes.len();
        self.shape_behind(column.start, y, column.end - column.start, 0., Paint::Frame);
        let layout = Arc::new(lay_out(Arc::new(parsed), Room::plain(width, em), self.system));
        let bottom = self.inset(layout, column.start + pad_x, y + pad_y) + pad_y;
        self.layout.shapes[frame].h = bottom - y;
        bottom
    }

    fn check(&mut self, check: &Check, state: &Value, index: usize, column: Range<f32>, y: f32) -> f32 {
        let em = self.em;
        let (pad_x, pad_y) = (em + 1., 0.85 * em + 1.);
        let (left, right) = (column.start + pad_x, column.end - pad_x);
        let frame = self.layout.shapes.len();
        self.shape_behind(column.start, y, column.end - column.start, 0., Paint::Frame);
        let question = self.words(&check.question, Style { weight: Weight::Bold, ..BODY }, 1.4, right - left);
        let mut y = self.inset(question, left, y + pad_y) + 0.25 * em;
        let is_revealed = state["revealed"] == true;
        for (option, text) in check.options.iter().enumerate() {
            y += 0.5 * em;
            let is_chosen = state["last"]["option"].as_u64() == Some(option as u64);
            let result = (is_revealed && (option == check.answer || is_chosen)).then_some(option == check.answer);
            let text = self.words(text, BODY, 1.72, right - left - 1.5 * em - 2.);
            let shape = self.layout.shapes.len();
            self.shape_behind(left, y, right - left, 0., Paint::Choice(index, option, result));
            let bottom = self.inset(text, left + 0.75 * em + 1., y + 0.62 * em + 1.) + 0.62 * em + 1.;
            self.layout.shapes[shape].h = bottom - y;
            y = bottom;
        }
        if is_revealed {
            y += 0.75 * em;
            // The box is there even without an explanation in it.
            let text = self.words(check.explanation.as_deref().unwrap_or_default(), BODY, 1.45, right - left - 1.6 * em - 3.);
            let height = text.height + 1.4 * em;
            self.shape_behind(left, y, right - left, height, Paint::Explanation);
            self.inset(text, left + 0.8 * em + 3., y + 0.7 * em);
            y += height;
        }
        // This button is there before an answer too.
        y += 0.75 * em;
        let again = self.words("Try again", BODY, 1.72, 1e4);
        let (w, h) = (again.lines[0].width + 1.4 * em + 2., again.height + 0.9 * em + 2.);
        self.shape_behind(right - w, y, w, h, Paint::Again(index));
        self.inset(again, right - w + 0.7 * em + 1., y + 0.45 * em + 1.);
        let bottom = y + h + pad_y;
        let shape = &mut self.layout.shapes[frame];
        shape.h = bottom - shape.y;
        bottom
    }

    /// A box of lines that never wrap.
    fn code(&mut self, block: &Block, column: Range<f32>, y: f32) -> f32 {
        let (inset_x, inset_y) = (self.em + 1., 0.85 * self.em + 1.);
        let wide = self.layout.wides.len() as u32;
        let box_index = self.layout.shapes.len();
        self.layout.shapes.push(Shape { x: column.start, y, w: column.end - column.start, h: 0., paint: Paint::CodeBox, wide: None });
        let parsed = self.layout.parsed.clone();
        let (mut start, mut bottom, mut widest) = (block.range.start, y + inset_y, 0f32);
        for text in parsed.text[block.range.clone()].split('\n') {
            let range = start..start + text.len();
            start = range.end + 1;
            let shaped = self.shape(range.clone(), 0..0, false, None);
            widest = widest.max(shaped.width);
            let inner = column.start + inset_x..column.end - inset_x;
            bottom = self.line(shaped, range, (inner.start, bottom), block.line * self.em, inner, Some(wide));
        }
        bottom += inset_y;
        self.layout.shapes[box_index].h = bottom - y;
        let width = column.end - column.start;
        self.layout.wides.push(Wide { x: column.start, y, width, height: bottom - y, overflow: (widest + 2. * inset_x - width).max(0.), code: Some(block.range.clone()) });
        bottom
    }

    fn table(&mut self, cells: &[Block], mut y: f32) -> f32 {
        let em = self.em;
        let (pad_x, pad_y) = (1.1 * 0.82 * em, 0.5 * 0.82 * em);
        let Kind::Cell { columns, .. } = cells[0].kind else { return y };
        let left = cells[0].left * em;
        let available = (self.width - left).max(20.);
        // Each column gets the width it needs, or a share of the page that is no narrower than its longest word.
        let (mut wanted, mut needed) = (vec![0f32; columns as usize], vec![0f32; columns as usize]);
        for cell in cells {
            let Kind::Cell { column, .. } = cell.kind else { continue };
            let shaped = self.shape(cell.range.clone(), cell.figures.clone(), false, Some(available - pad_x));
            let word = if shaped.figures.is_empty() { self.longest_word(&shaped, cell.range.clone()) } else { shaped.longest_part(&self.layout.parsed.text, &self.cuts(&shaped, cell.range.clone())) };
            let column = column as usize;
            wanted[column] = wanted[column].max(shaped.width + pad_x + 0.5);
            needed[column] = needed[column].max(word + pad_x + 0.5);
        }
        let (all_wanted, all_needed) = (wanted.iter().sum::<f32>(), needed.iter().sum::<f32>());
        let widths: Vec<f32> = if all_wanted <= available {
            wanted
        } else if all_needed >= available {
            needed
        } else {
            let share = (available - all_needed) / (all_wanted - all_needed);
            wanted.iter().zip(&needed).map(|(wanted, needed)| needed + (wanted - needed) * share).collect()
        };
        let total: f32 = widths.iter().sum();
        let wide = self.layout.wides.len() as u32;
        let top = y;
        for row in cells.chunk_by(|a, b| matches!((&a.kind, &b.kind), (Kind::Cell { row: a, .. }, Kind::Cell { row: b, .. }) if a == b)) {
            let mut bottom = y;
            let mut is_head_row = false;
            for cell in row {
                let Kind::Cell { column, is_head, .. } = cell.kind else { continue };
                is_head_row = is_head;
                let x = left + widths[..column as usize].iter().sum::<f32>();
                let inner = x..(x + widths[column as usize] - pad_x).max(x + 1.);
                bottom = bottom.max(self.paragraph(cell, inner, y + pad_y, Some(wide)) + pad_y);
            }
            let paint = if is_head_row { Paint::HeadRule } else { Paint::Rule };
            self.layout.shapes.push(Shape { x: left, y: bottom, w: total, h: 1., paint, wide: Some(wide) });
            y = bottom + 1.;
        }
        self.layout.wides.push(Wide { x: left, y: top, width: available, height: y - top, overflow: (total - available).max(0.), code: None });
        y
    }

    fn longest_word(&self, shaped: &Shaped, range: Range<usize>) -> f32 {
        let text = &self.layout.parsed.text[range.clone()];
        let mut start = range.start;
        let mut longest = 0f32;
        for (offset, _) in unicode_linebreak::linebreaks(text) {
            let end = range.start + text[..offset].trim_end().len();
            longest = longest.max(shaped.x(end) - shaped.x(start));
            start = range.start + offset;
        }
        longest
    }

    /// Puts wrapped lines below `y` and returns where the last one ends.
    fn paragraph(&mut self, block: &Block, column: Range<f32>, mut y: f32, wide: Option<u32>) -> f32 {
        let parsed = self.layout.parsed.clone();
        let height = block.line * self.em;
        let first_break = parsed.breaks.partition_point(|(at, figures)| (*at, *figures) < (block.range.start, block.figures.start));
        let (mut start, mut first_figure) = (block.range.start, block.figures.start);
        let last = (block.range.end, block.figures.end);
        let stops = parsed.breaks[first_break..].iter().copied().take_while(|stop| *stop < last).chain([last]);
        for (stop, figures) in stops {
            let mut shaped = self.shape(start..stop, first_figure..figures, block.is_upper, Some(column.end - column.start));
            first_figure = figures;
            if !shaped.figures.is_empty() {
                let cuts = self.cuts(&shaped, start..stop);
                let mut taken = 0;
                for end in shaped.ends(&parsed.text, &cuts, column.end - column.start) {
                    let line = shaped.take(end.glyph - taken);
                    taken = end.glyph;
                    y = self.line(line, start..end.text, (column.start, y), height, column.clone(), wide);
                    start = end.text;
                }
                start = stop;
                continue;
            }
            let ends = line_ends(&parsed.text, start..stop, &shaped, column.end - column.start);
            let is_right_to_left = parsed.text[start..stop].chars().any(is_right_to_left);
            let count = ends.len();
            for end in ends {
                let range = start..end;
                let line = match count {
                    1 => std::mem::take(&mut shaped),
                    _ if is_right_to_left => self.shape(range.clone(), 0..0, block.is_upper, None),
                    _ => shaped.take_until(end),
                };
                // Right-to-left paragraphs start at the right edge.
                let x = if is_right_to_left && starts_right_to_left(&parsed.text[start..stop]) { (column.end - line.width).max(column.start) } else { column.start };
                y = self.line(line, range, (x, y), height, column.clone(), wide);
                start = end;
            }
            start = stop;
        }
        y
    }

    /// Where a paragraph with figures may be broken. A figure counts as one letter that can stand at the end or the start of a line.
    fn cuts(&self, shaped: &Shaped, range: Range<usize>) -> Vec<Cut> {
        const FIGURE: char = '\u{FFFC}';
        let text = &self.layout.parsed.text;
        let mut plain = String::with_capacity(range.len());
        // Where each stretch of the text starts in `plain`, in the text and among the glyphs.
        let mut starts = vec![];
        let mut at = range.start;
        for stand in &shaped.figures {
            let index = shaped.glyphs[stand.glyph].index as usize;
            let figure = &self.layout.parsed.figures[stand.figure];
            if index > at {
                starts.push((plain.len(), at, shaped.glyphs.partition_point(|glyph| (glyph.index as usize) < at)));
                plain += &text[at..index];
            }
            starts.push((plain.len(), index, stand.glyph));
            plain.push(FIGURE);
            at = at.max(figure.range.end);
            starts.push((plain.len(), at, stand.glyph + 1));
        }
        plain += &text[at..range.end.max(at)];
        let cuts = unicode_linebreak::linebreaks(&plain).map(|(offset, _)| {
            let (from, index, glyph) = starts[starts.partition_point(|start| start.0 <= offset).saturating_sub(1)];
            if offset < from {
                return Cut { text: range.start + offset, glyph: offset };
            }
            let index = index + offset - from;
            let after = shaped.glyphs[glyph..].partition_point(|other| (other.index as usize) < index);
            Cut { text: index, glyph: glyph + after }
        });
        let mut cuts: Vec<Cut> = cuts.collect();
        if let Some(last) = cuts.last_mut() {
            *last = Cut { text: range.end, glyph: shaped.glyphs.len() };
        }
        cuts
    }

    fn line(&mut self, shaped: Shaped, range: Range<usize>, (x, y): (f32, f32), height: f32, column: Range<f32>, wide: Option<u32>) -> f32 {
        let parsed = self.layout.parsed.clone();
        let (first_glyph, first_span) = (self.layout.glyphs.len(), self.layout.spans.len());
        // Letters stand where the block's main font would put them, so that lines of mixed fonts stay evenly spaced.
        let styles = parsed.runs[style_at(&parsed, range.start)..].iter().take_while(|run| run.0.start < range.end).map(|run| run.1);
        let base = styles.reduce(|base, style| if style.size > base.size { style } else { base }).unwrap_or(BODY);
        let main = Style { size: if base.code || base.raise != 0. { base.size / 0.82 } else { base.size }, face: if base.code { Face::Doc } else { base.face }, ..base };
        let baseline = self.baseline(&main, height);
        let reach = |of: fn(&Piece) -> f32| shaped.figures.iter().filter(|stand| !stand.hangs).map(|stand| of(&stand.size)).fold(0., f32::max);
        let raised = (reach(|size| size.above) - baseline).max(0.);
        let hanging = shaped.figures.iter().filter(|stand| stand.hangs).map(|stand| stand.size.above).fold(0., f32::max);
        // A line grows with the figures in it.
        let height = (raised + height.max(baseline + reach(|size| size.below))).max(hanging);
        let baseline = baseline + raised;
        for stand in &shaped.figures {
            self.stand(stand, x + shaped.glyphs[stand.glyph].x, y, baseline, wide);
        }
        let width = shaped.width_between(&parsed.text, 0, shaped.glyphs.len());
        let is_figure = |at: usize| shaped.figures.iter().any(|stand| stand.glyph == at);
        for (at, look) in shaped.looks.iter().enumerate() {
            if !shaped.figures.is_empty() && is_figure(at) {
                continue;
            }
            let is_same = at > 0 && *look == shaped.looks[at - 1] && (shaped.figures.is_empty() || !is_figure(at - 1));
            let glyph = (first_glyph + at) as u32;
            if is_same {
                self.layout.spans.last_mut().expect("a span was started").glyphs.1 = glyph + 1;
                continue;
            }
            let style = &parsed.runs[look.3].1;
            self.layout.spans.push(Span {
                glyphs: (glyph, glyph + 1),
                font: look.0,
                size: look.1,
                is_emoji: look.2,
                ink: if style.link.is_some() { Ink::Link } else { style.ink },
                is_link: style.link.is_some(),
                is_struck: style.strike,
                baseline: baseline - style.raise * look.1,
            });
        }
        // The shaded background of inline code and of changed lines.
        for (run, style) in parsed.runs[style_at(&parsed, range.start)..].iter().take_while(|run| run.0.start < range.end) {
            if style.code && run.end > range.start {
                let (from, to) = (shaped.x(run.start.max(range.start)), if run.end >= range.end { width } else { shaped.x(run.end) });
                let size = style.size * self.em;
                let h = size * 1.4;
                // At the start of a line, the space hangs out to the left of it. Code that was broken goes on without space.
                let from = if run.start >= range.start { from - CODE_SPACE * size } else { from };
                self.layout.shapes.push(Shape { x: x + from, y: y + baseline - size * 1.02, w: to - from, h, paint: Paint::InlineCode, wide });
            } else if let Some((light, dark)) = highlight::wash(style.ink) {
                let (from, to) = (shaped.x(run.start.max(range.start)), if run.end >= range.end { width } else { shaped.x(run.end) });
                let size = style.size * self.em;
                self.layout.shapes.push(Shape { x: x + from, y: y + baseline - size * 0.93, w: to - from, h: size * 1.16, paint: Paint::Wash(light, dark), wide });
            }
        }
        self.layout.lines.push(Line {
            range,
            x,
            y,
            width,
            height,
            raised,
            glyphs: first_glyph..first_glyph + shaped.glyphs.len(),
            spans: first_span..self.layout.spans.len(),
            column,
            wide,
        });
        self.layout.glyphs.extend(shaped.glyphs);
        y + height
    }

    fn baseline(&self, style: &Style, height: f32) -> f32 {
        let font = self.system.resolve_font(&font_for(style.face, style.weight, style.italic));
        let size = px(style.size * self.em);
        let (ascent, descent) = (f32::from(self.system.ascent(font, size)), f32::from(self.system.descent(font, size)).abs());
        (height - ascent - descent) / 2. + ascent
    }

    fn marker(&mut self, marker: &Marker, left: f32, first_line: usize, block: &Block) {
        let Some(line) = self.layout.lines.get(first_line).cloned() else { return };
        let baseline = line.raised + self.baseline(&BODY, block.line * self.em);
        let em = self.em;
        let kind = match marker {
            // As large as in Chrome: a dot, a ring in the second list and a square further in.
            Marker::Bullet(depth) => MarkKind::Dot { radius: em * if *depth == 2 { 0.22 } else { 0.18 }, depth: *depth },
            Marker::Task(is_checked) => MarkKind::Box { is_checked: *is_checked, size: em * 0.85 },
            Marker::Number(number) => {
                let font = font_for(Face::Doc, Weight::Regular, false);
                let run = TextRun { len: number.len(), font, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
                let shaped = self.system.layout_line(number.as_str(), px(em), &[run], None);
                // A number that does not fit comes closer to the words, and then gets smaller.
                let width = f32::from(shaped.width);
                let share = ((left + HANG - em * 0.2) / width).min(1.);
                let (first_glyph, first_span) = (self.layout.glyphs.len(), self.layout.spans.len());
                for run in &shaped.runs {
                    let start = self.layout.glyphs.len() as u32;
                    self.layout.glyphs.extend(run.glyphs.iter().map(|glyph| Glyph { index: 0, x: f32::from(glyph.position.x) * share, id: glyph.id }));
                    let glyphs = (start, self.layout.glyphs.len() as u32);
                    self.layout.spans.push(Span { glyphs, font: run.font_id, size: em * share, is_emoji: false, ink: Ink::Dim, is_link: false, is_struck: false, baseline });
                }
                let x = (left - em * 0.45 - width).max(-HANG);
                let kind = MarkKind::Number { spans: first_span..self.layout.spans.len(), glyphs: first_glyph..self.layout.glyphs.len() };
                self.layout.marks.push(Mark { x, y: line.y, kind });
                return;
            }
        };
        let (x, y) = match kind {
            MarkKind::Dot { .. } => (left - em * 0.96, line.y + baseline - em * 0.27),
            _ => (left - em * 0.2 - em * 0.85, line.y + baseline - em * 0.76),
        };
        self.layout.marks.push(Mark { x, y, kind });
    }

    /// Puts a piece of a figure into a line, or the words of an image that cannot be shown.
    fn stand(&mut self, stand: &Stand, x: f32, y: f32, baseline: f32, wide: Option<u32>) {
        let parsed = self.layout.parsed.clone();
        let figure = &parsed.figures[stand.figure];
        let key = figure.key(0., 0.);
        let Piece { width: w, above, below } = stand.size;
        let figure::Kind::Image { alt, origin, .. } = &figure.kind else {
            if matches!(self.size(&key), Size::Failed) {
                self.source_of(&figure.source, x, y + baseline - above, f32::MAX);
                return;
            }
            let placed = Placed { figure: stand.figure, piece: stand.piece, key, x, y: y + baseline - above, w, h: above + below, wide, is_unknown: stand.is_unknown };
            return self.layout.figures.push(placed);
        };
        let top = y + 0.15 * self.em;
        if matches!(self.size_in_line(figure), Size::Failed) {
            if *origin == Origin::Area {
                return;
            }
            self.shape_behind(x, top, w, above - self.em, Paint::Frame);
            let words = self.words(name_of(alt), Style { face: Face::Ui, size: 0.82, ink: Ink::Dim, ..BODY }, 1.4, w - 1.2 * self.em);
            self.inset(words, x + 0.6 * self.em, top + 0.4 * self.em);
            return;
        }
        // An image whose width a person chose stands in the middle.
        let (x, w) = match self.room.resized.and_then(|widths| widths.get(&stand.figure)) {
            Some(chosen) if w > *chosen => (x + (w - chosen) / 2., *chosen),
            _ => (x, w),
        };
        if *origin == Origin::Area && !stand.is_unknown {
            self.shape_behind(x - 1., top - 1., w + 2., above - self.em + 2., Paint::Frame);
        }
        if *origin == Origin::Text && !stand.is_unknown {
            self.layout.shapes.push(Shape { x, y: top, w, h: above - self.em, paint: Paint::Matte, wide });
        }
        self.layout.figures.push(Placed { figure: stand.figure, piece: 0, key, x, y: top, w, h: above - self.em, wide, is_unknown: stand.is_unknown });
    }

    /// The pieces of a figure in a line of text, in points.
    fn pieces(&self, index: usize, room: f32) -> (Vec<Piece>, bool) {
        let figure = &self.layout.parsed.figures[index];
        let size = self.size_in_line(figure);
        let is_unknown = matches!(size, Size::Unknown);
        let pieces = match (&figure.kind, size) {
            (figure::Kind::Image { origin: Origin::Area, .. }, Size::Known(measure)) => {
                let Piece { width, above, .. } = measure.pieces[0];
                let share = (REGION.0 * room / width).min(REGION.1 * self.em / above).min(1.);
                vec![Piece { width: width * share, above: above * share + self.em, below: 0. }]
            }
            (figure::Kind::Image { origin: Origin::Area, .. }, Size::Failed) => vec![Piece { width: 0., above: 0., below: 0. }],
            (figure::Kind::Image { origin, .. }, Size::Known(measure)) => {
                let Piece { width, above, .. } = measure.pieces[0];
                let chosen = self.room.resized.and_then(|widths| widths.get(&index)).copied();
                let paper = if *origin == Origin::Text && HAS_PAPER.load(Ordering::Relaxed) { PAPER } else { 0. };
                let (w, h) = image_size((width, above), chosen, room, paper);
                // The space above and below it is part of its line. An image whose width a person chose has the line for itself.
                vec![Piece { width: if chosen.is_some() && room < f32::MAX { room } else { w }, above: h + self.em, below: 0. }]
            }
            (figure::Kind::Image { alt, .. }, Size::Failed) => {
                let words = self.words(name_of(alt), Style { face: Face::Ui, size: 0.82, ..BODY }, 1.4, room - 1.2 * self.em);
                let width = words.lines.iter().map(|line| line.width).fold(0., f32::max);
                vec![Piece { width: width + 1.2 * self.em + 1., above: words.height + 1.8 * self.em, below: 0. }]
            }
            (figure::Kind::Image { .. }, Size::Unknown) => vec![Piece { width: 0., above: 0., below: 0. }],
            (_, Size::Known(measure)) => {
                let em = figure.size * self.em;
                measure.pieces.iter().map(|piece| Piece { width: piece.width * em, above: piece.above * em, below: piece.below * em }).collect()
            }
            (_, Size::Failed) => {
                let words = self.words(&figure.source, Style { face: Face::Mono, size: 0.82, code: true, ..BODY }, 1.72, f32::MAX);
                let line = &words.lines[0];
                vec![Piece { width: line.width, above: self.baseline(&BODY, line.height), below: 0. }]
            }
            _ => {
                let letters = figure.source.chars().filter(|c| c.is_alphanumeric()).count().clamp(1, 24);
                vec![Piece { width: letters as f32 * 0.5 * figure.size * self.em, above: 0., below: 0. }]
            }
        };
        (pieces, is_unknown)
    }

    /// Puts the pieces of a figure after the letters so far.
    fn push_figure(&self, shaped: &mut Shaped, index: usize, room: f32) {
        let figure = &self.layout.parsed.figures[index];
        let (pieces, is_unknown) = self.pieces(index, room);
        let hangs = matches!(figure.kind, figure::Kind::Image { .. });
        // Each piece stands for one letter of the formula's text, so that a line can end after it.
        let mut letters = self.layout.parsed.text[figure.range.clone()].char_indices().map(|(at, _)| figure.range.start + at);
        let mut letter = figure.range.start;
        for (piece, size) in pieces.into_iter().enumerate() {
            letter = letters.next().unwrap_or(letter);
            shaped.figures.push(Stand { glyph: shaped.glyphs.len(), figure: index, piece, size, hangs, is_unknown });
            shaped.glyphs.push(Glyph { index: letter as u32, x: shaped.width, id: GlyphId(0) });
            shaped.looks.push((FontId(0), 0., false, 0));
            shaped.width += size.width;
        }
    }

    /// Puts text on one endless line. Images are no wider than `room`.
    fn shape(&self, range: Range<usize>, mut figures: Range<usize>, is_upper: bool, room: Option<f32>) -> Shaped {
        let parsed = &self.layout.parsed;
        let mut shaped = Shaped { glyphs: Vec::with_capacity(range.len()), looks: Vec::with_capacity(range.len()), ..Default::default() };
        let room = room.unwrap_or(f32::MAX);
        for (at, (run, style)) in parsed.runs.iter().enumerate().skip(style_at(parsed, range.start)) {
            let part = run.start.max(range.start)..run.end.min(range.end);
            if run.start >= range.end {
                break;
            }
            // Images stand between letters, and formulas in place of them.
            let mut start = part.start;
            while let Some(index) = figures.clone().next().filter(|index| parsed.figures[*index].range.start < part.end) {
                let figure = &parsed.figures[index].range;
                self.shape_letters(&mut shaped, start..figure.start, &range, at, is_upper);
                self.push_figure(&mut shaped, index, room);
                start = start.max(figure.end);
                figures.next();
            }
            if !style.is_hidden {
                self.shape_letters(&mut shaped, start..part.end, &range, at, is_upper);
            }
        }
        for index in figures {
            self.push_figure(&mut shaped, index, room);
        }
        shaped
    }

    /// Puts a part of the run with the number `at` after the letters so far.
    fn shape_letters(&self, shaped: &mut Shaped, part: Range<usize>, range: &Range<usize>, at: usize, is_upper: bool) {
        if part.is_empty() {
            return;
        }
        let parsed = &self.layout.parsed;
        let style = &parsed.runs[at].1;
        let mut text = parsed.text[part.clone()].replace(['\n', '\r'], " ");
        if text.contains('\t') {
            text = text.replace('\t', " "); // A tab has no width of its own. Code keeps its columns below.
        }
        if is_upper {
            text = upper(&text);
        }
        // Each run is shaped alone, so an invisible letter tells it which way the whole paragraph goes.
        let has_direction = text.chars().any(is_right_to_left);
        if has_direction {
            text.insert(0, if starts_right_to_left(&parsed.text[range.clone()]) { '\u{200F}' } else { '\u{200E}' });
        }
        let added_bytes = if has_direction { 3 } else { 0 };
        let font = font_for(style.face, style.weight, style.italic);
        let size = style.size * self.em;
        let look = TextRun { len: text.len(), font, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
        let line = self.system.layout_line(text, px(size), &[look], None);
        let tracking = style.tracking * size;
        let tab = style.face == Face::Mono && !style.code && parsed.text[part.clone()].contains('\t');
        // Inline code has space at both ends.
        let ends = &parsed.runs[at].0;
        let space = |is_end: bool| if style.code && is_end { CODE_SPACE * size } else { 0. };
        let (mut added, mut before) = (0., shaped.width + space(ends.start == part.start));
        for run in &line.runs {
            for glyph in run.glyphs.iter().filter(|glyph| glyph.index >= added_bytes) {
                let index = part.start + glyph.index - added_bytes;
                let x = before + f32::from(glyph.position.x) + added;
                shaped.glyphs.push(Glyph { index: index as u32, x, id: glyph.id });
                shaped.looks.push((run.font_id, size, glyph.is_emoji, at));
                added += tracking;
                if tab && parsed.text.as_bytes()[index] == b'\t' {
                    // Tabs stop at every eighth column.
                    let step = f32::from(self.system.layout_width(run.font_id, px(size), ' '));
                    let column = (x / step).round();
                    added += step * (7. - column % 8.);
                }
            }
        }
        before += f32::from(line.width) + added + space(ends.end == part.end);
        shaped.width = before;
    }
}

/// The words in place of an image that is not shown.
fn name_of(alt: &str) -> &str {
    if alt.trim().is_empty() { "Web image" } else { alt }
}

/// The first run that reaches past `index`.
fn style_at(parsed: &ParsedText, index: usize) -> usize {
    parsed.runs.partition_point(|run| run.0.end <= index)
}

/// Capital letters that take the same number of bytes, so that positions in the text stay right.
fn upper(text: &str) -> String {
    let capital = |c: char| {
        let mut capitals = c.to_uppercase();
        match (capitals.next(), capitals.next()) {
            (Some(capital), None) if capital.len_utf8() == c.len_utf8() => capital,
            _ => c,
        }
    };
    text.chars().map(capital).collect()
}

fn is_right_to_left(c: char) -> bool {
    matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF)
}

fn starts_right_to_left(text: &str) -> bool {
    text.chars().find(|c| c.is_alphabetic()).is_some_and(is_right_to_left)
}

impl Shaped {
    fn x(&self, index: usize) -> f32 {
        self.glyphs.get(self.glyphs.partition_point(|glyph| (glyph.index as usize) < index)).map_or(self.width, |glyph| glyph.x)
    }

    /// Splits off the glyphs before `end` as a line that starts at zero.
    fn take_until(&mut self, end: usize) -> Shaped {
        self.take(self.glyphs.partition_point(|glyph| (glyph.index as usize) < end))
    }

    fn take(&mut self, count: usize) -> Shaped {
        let from = self.glyphs.first().map_or(0., |glyph| glyph.x);
        let to = self.glyphs.get(count).map_or(self.width, |glyph| glyph.x);
        let rest = self.glyphs.split_off(count);
        let looks = self.looks.split_off(count);
        let mut figures = self.figures.split_off(self.figures.partition_point(|stand| stand.glyph < count));
        figures.iter_mut().for_each(|stand| stand.glyph -= count);
        let mut line = Shaped {
            glyphs: std::mem::replace(&mut self.glyphs, rest),
            looks: std::mem::replace(&mut self.looks, looks),
            figures: std::mem::replace(&mut self.figures, figures),
            width: to - from,
        };
        line.glyphs.iter_mut().for_each(|glyph| glyph.x -= from);
        line
    }

    fn glyph_x(&self, glyph: usize) -> f32 {
        self.glyphs.get(glyph).map_or(self.width, |glyph| glyph.x)
    }

    /// How wide the glyphs between two cuts are, without the spaces at their end.
    fn width_between(&self, text: &str, from: usize, to: usize) -> f32 {
        let is_space = |glyph: usize| !self.figures.iter().any(|stand| stand.glyph == glyph) && text[self.glyphs[glyph].index as usize..].starts_with([' ', '\n', '\t']);
        let end = (from..to).rev().find(|glyph| !is_space(*glyph)).map_or(from, |glyph| glyph + 1);
        self.glyph_x(end) - self.glyph_x(from)
    }

    /// Where the lines of a paragraph with figures end.
    fn ends(&self, text: &str, cuts: &[Cut], width: f32) -> Vec<Cut> {
        let mut ends: Vec<Cut> = vec![];
        let mut last: Option<Cut> = None;
        for &cut in cuts {
            let start = ends.last().map_or(0, |end| end.glyph);
            if let Some(last) = last.filter(|last| last.glyph > start && self.width_between(text, start, cut.glyph) > width) {
                ends.push(last);
            }
            last = Some(cut);
        }
        ends.extend(last);
        ends
    }

    /// The widest part that no line can break.
    fn longest_part(&self, text: &str, cuts: &[Cut]) -> f32 {
        let starts = std::iter::once(0).chain(cuts.iter().map(|cut| cut.glyph));
        starts.zip(cuts).map(|(start, cut)| self.width_between(text, start, cut.glyph)).fold(0., f32::max)
    }
}

/// Where the lines of a paragraph end, in bytes from the start of the text.
fn line_ends(text: &str, range: Range<usize>, shaped: &Shaped, width: f32) -> Vec<usize> {
    use unicode_segmentation::UnicodeSegmentation;
    if shaped.width <= width {
        return vec![range.end];
    }
    let mut ends = vec![];
    let (mut start, mut last) = (range.start, range.start);
    for (offset, _) in unicode_linebreak::linebreaks(&text[range.clone()]) {
        let next = range.start + offset;
        let visible = |start: usize| start + text[start..next].trim_end().len();
        if shaped.x(visible(start)) - shaped.x(start) > width {
            if last > start {
                ends.push(last);
                start = last;
            }
            // A word that is wider than a whole line breaks anywhere.
            while shaped.x(visible(start)) - shaped.x(start) > width {
                let mut cut = start;
                for (at, part) in text[start..next].grapheme_indices(true) {
                    let end = start + at + part.len();
                    if at > 0 && shaped.x(end) - shaped.x(start) > width {
                        break;
                    }
                    cut = end;
                }
                if cut >= visible(start) {
                    break;
                }
                ends.push(cut);
                start = cut;
            }
        }
        last = next;
    }
    if ends.last() != Some(&range.end) {
        ends.push(range.end);
    }
    ends
}

/// Reading positions.
impl TextLayout {
    /// The buttons above the text that ask for the web, with their places.
    pub fn allows(&self) -> impl Iterator<Item = (Allow, &Shape)> {
        self.shapes.iter().filter_map(|shape| if let Paint::Allow(allow) = shape.paint { Some((allow, shape)) } else { None })
    }

    /// The one of these buttons at a point.
    pub fn allow_at(&self, x: f32, y: f32) -> Option<Allow> {
        self.allows().find(|(_, shape)| x >= shape.x && x < shape.x + shape.w && y >= shape.y && y < shape.y + shape.h).map(|(allow, _)| allow)
    }

    /// The line that holds a character.
    pub fn line_of(&self, index: usize) -> Option<&Line> {
        let after = self.lines.partition_point(|line| line.range.start <= index);
        self.lines.get(after.saturating_sub(1))
    }

    /// How far right of the start of its line a character is.
    pub fn offset(&self, line: &Line, index: usize) -> f32 {
        if index >= line.range.end {
            return line.width;
        }
        let glyphs = &self.glyphs[line.glyphs.clone()];
        glyphs.iter().find(|glyph| glyph.index as usize >= index).map_or(line.width, |glyph| glyph.x)
    }

    /// The character closest to a point. `shifts` says how far each wide box is scrolled sideways.
    pub fn index_at(&self, x: f32, y: f32, shifts: &[f32]) -> usize {
        let Some(line) = self.line_at(x, y) else { return if y < 0. { 0 } else { self.parsed.text.len() } };
        let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
        let x = x - line.x + shift;
        let glyphs = &self.glyphs[line.glyphs.clone()];
        for (at, glyph) in glyphs.iter().enumerate() {
            let end = glyphs.get(at + 1).map_or(line.width, |next| next.x);
            if x < (glyph.x + end) / 2. {
                return glyph.index as usize;
            }
        }
        self.end_of(line)
    }

    /// The letter closest to a point. After the end of a line, that is the last letter of the line and not the first of the next one.
    pub fn letter_at(&self, x: f32, y: f32, shifts: &[f32]) -> usize {
        let index = self.index_at(x, y, shifts);
        match self.line_at(x, y) {
            Some(line) if index >= self.end_of(line) && index > line.range.start => self.parsed.text.floor_char_boundary(index - 1),
            _ => index,
        }
    }

    /// The space at the end of a wrapped line is not a place to stop, because the next line starts there.
    fn end_of(&self, line: &Line) -> usize {
        line.range.start + self.parsed.text[line.range.clone()].trim_end().len()
    }

    fn line_at(&self, x: f32, y: f32) -> Option<&Line> {
        let distance = |line: &Line| {
            let vertical = (line.y - y).max(y - line.y - line.height).max(0.);
            let horizontal = (line.column.start - x).max(x - line.column.end).max(0.);
            (vertical, horizontal)
        };
        // Lines go down the page, apart from table cells, so only the lines near the point can be the closest.
        let near = self.lines.partition_point(|line| line.y + line.height < y - 400.).saturating_sub(1);
        let far = (near + self.lines[near.min(self.lines.len())..].partition_point(|line| line.y < y + 400.) + 1).min(self.lines.len());
        self.lines[near.min(far)..far].iter().min_by(|a, b| {
            let (a, b) = (distance(a), distance(b));
            a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
    }

    /// The left edge, top, width and height of a stretch of text. Over several lines, it is as wide as the text.
    pub fn area(&self, range: &Range<usize>) -> Option<(f32, f32, f32, f32)> {
        let (first, last) = (self.line_of(range.start)?, self.line_of(range.end.saturating_sub(1).max(range.start))?);
        let (left, right) = if first.range == last.range {
            (first.x + self.offset(first, range.start), first.x + self.offset(first, range.end))
        } else {
            (first.column.start, first.column.end)
        };
        Some((left, first.y, right - left, last.y + last.height - first.y))
    }

    /// Whether a point is on a stretch of text.
    pub fn is_on(&self, range: &Range<usize>, x: f32, y: f32, shifts: &[f32]) -> bool {
        self.lines.iter().any(|line| {
            let (start, end) = (range.start.max(line.range.start), range.end.min(line.range.end));
            let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
            let x = x - line.x + shift;
            start < end && y >= line.y && y < line.y + line.height && x >= self.offset(line, start) && x < self.offset(line, end)
        })
    }

    /// The character at a height of the text, and how far its line is above that height.
    pub fn place_at(&self, y: f32) -> (usize, f32) {
        let line = self.lines.iter().find(|line| line.y + line.height > y).or(self.lines.last());
        line.map_or((0, 0.), |line| (line.range.start, (y - line.y) / line.height))
    }

    /// The height of a place from `place_at` in this layout, which may have other lines.
    pub fn height_of(&self, (index, share): (usize, f32)) -> f32 {
        self.line_of(index).map_or(0., |line| line.y + share * line.height).max(0.)
    }

    /// The address of the link under a point.
    pub fn link_at(&self, x: f32, y: f32, shifts: &[f32]) -> Option<&str> {
        self.parsed.links.get(self.link_index_at(x, y, shifts)? as usize).map(String::as_str)
    }

    pub fn link_index_at(&self, x: f32, y: f32, shifts: &[f32]) -> Option<u32> {
        let line = self.lines.iter().find(|line| {
            let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
            y >= line.y && y < line.y + line.height && x + shift >= line.x && x + shift < line.x + line.width
        })?;
        let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
        let glyph = self.glyphs[line.glyphs.clone()].iter().rfind(|glyph| glyph.x <= x + shift - line.x)?;
        let (_, style) = self.parsed.runs.get(style_at(&self.parsed, glyph.index as usize))?;
        style.link
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::markdown::CODE_SIZE;

    #[test]
    fn a_font_that_cannot_be_used_gives_way_to_the_usual_one_and_is_not_listed() {
        // The app shares its fonts between tests, so this one has its own.
        let chosen = ChosenFont::new("test-font", "Charter");
        let system = TextSystem::new(Arc::new(gpui_platform_apple::AppleTextSystem::new()));
        let mut choose = |name: Option<&str>| {
            chosen.choose(name.map(String::from), &system);
            chosen.name()
        };
        assert_eq!([Some("Georgia"), Some("No Such Font"), Some("Zapf Dingbats"), Some("Helvetica"), None].map(&mut choose), ["Georgia", "Charter", "Charter", "Helvetica", "Charter"]);
        let names = font_names(&system);
        assert!(names.contains(&"Georgia".into()) && !names.iter().any(|name| name == "Zapf Dingbats" || name.starts_with('.')));
    }

    /// Two paragraphs, "gone" and "one". Every letter is 10 wide and every line 20 high.
    fn two_lines() -> TextLayout {
        let line = |range: Range<usize>, y: f32| Line { x: 0., y, width: range.len() as f32 * 10., height: 20., raised: 0., glyphs: range.clone(), spans: 0..0, column: 0. ..100., wide: None, range };
        TextLayout {
            parsed: Arc::new(ParsedText { text: "goneone".into(), ..Default::default() }),
            lines: vec![line(0..4, 0.), line(4..7, 20.)],
            glyphs: [0, 1, 2, 3, 0, 1, 2].into_iter().enumerate().map(|(index, at)| Glyph { id: gpui::GlyphId(0), x: at as f32 * 10., index: index as u32 }).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn a_place_keeps_its_line_in_another_layout() {
        let (mut layout, place) = (two_lines(), two_lines().place_at(25.));
        assert_eq!(place, (4, 0.25));
        layout.lines[1].y = 100.;
        assert_eq!(layout.height_of(place), 105.);
    }

    #[test]
    fn a_point_is_on_a_passage_only_between_its_letters() {
        let layout = two_lines();
        assert!(layout.is_on(&(2..6), 25., 5., &[]) && layout.is_on(&(2..6), 5., 25., &[]));
        assert!(!layout.is_on(&(2..6), 5., 5., &[]) && !layout.is_on(&(2..6), 25., 25., &[]));
    }

    #[test]
    fn a_point_after_a_line_belongs_to_the_last_letter_of_that_line() {
        let layout = two_lines();
        assert_eq!(layout.index_at(90., 5., &[]), 4);
        assert_eq!(layout.letter_at(90., 5., &[]), 3);
        assert_eq!(layout.letter_at(2., 25., &[]), 4);
    }

    /// Lays a text out in the usual fonts, with the measures of its formulas.
    fn laid_out(source: &str, width: f32, measure: Option<Piece>) -> TextLayout {
        let system = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(gpui_platform_apple::AppleTextSystem::new()))));
        let parsed = crate::text::markdown::parse(source);
        let sizes = Sizes::default();
        for figure in &parsed.figures {
            sizes.set(figure.key(0., 0.), measure.map(|piece| Measure { pieces: vec![piece], has_tag: false }));
        }
        lay_out(Arc::new(parsed), Room { width, em: 14., sizes: Some(&sizes), resized: None }, &system)
    }

    #[test]
    fn the_bar_above_a_text_names_the_sites_of_its_images() {
        let words = |source: &str| laid_out(source, 400., None).insets[0].layout.parsed.text.clone();
        assert_eq!(words("![](https://a.example/1.png?q=x) ![](https://a.example/2.png)"), "Web images from a.example");
        assert_eq!(words("![](https://a.example/1.png)\n\n```show\n<img src=//b.example/2.png>\n```"), "Web images from a.example and b.example");
        let many: String = ["a", "b", "c", "d", "e", "f"].iter().map(|site| format!("![](https://{site}.example/1.png) ")).collect();
        assert_eq!(words(&many), "Web images from a.example, b.example, c.example and 3 more");
        // A long name could hide the site at its end.
        assert_eq!(words(&format!("![](https://wikipedia.org.{}evil.example/1.png)", "x.".repeat(90))), format!("Web images from …{}evil.example", "x.".repeat(13)));
    }

    #[test]
    fn the_buttons_of_the_bar_fit_on_a_card_of_any_width() {
        let system = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(gpui_platform_apple::AppleTextSystem::new()))));
        let mut rows = vec![];
        for width in [700., 400., 170.] {
            let parsed = ParsedText { wish: Some("Use the web to search for “moles”".into()), ..crate::text::markdown::parse("") };
            let layout = lay_out(Arc::new(parsed), Room::plain(width, 14.), &system);
            let bar = layout.shapes.iter().find(|shape| shape.paint == Paint::Banner).unwrap();
            let buttons: Vec<_> = layout.allows().collect();
            assert_eq!(buttons.iter().map(|(allow, _)| *allow).collect::<Vec<_>>(), [Allow::NoSearch, Allow::AllSearch, Allow::Search]);
            assert!(buttons.iter().all(|(_, shape)| shape.x >= 0. && shape.x + shape.w <= width && shape.y >= bar.y && shape.y + shape.h <= bar.y + bar.h), "at {width}");
            assert!(layout.height > bar.h, "the text starts below the bar");
            let words = &layout.insets[0];
            rows.push((buttons[0].1.y > words.y + words.layout.height, buttons[0].1.y != buttons[2].1.y));
            let place = |shape: &Shape| (shape.x + shape.w / 2., shape.y + shape.h / 2.);
            assert!(buttons.iter().all(|(allow, shape)| layout.allow_at(place(shape).0, place(shape).1) == Some(*allow)));
        }
        assert_eq!(rows, [(false, false), (true, false), (true, true)], "beside the words, below them, and below each other");
    }

    #[test]
    fn a_wrapped_line_ends_with_its_last_letter() {
        let words = "the example page about the way that rivers slow down in the delta";
        for source in [format!("[{words}](https://example.com)"), format!("`{words}`"), format!("~~{words}~~")] {
            let layout = laid_out(&source, 200., None);
            assert!(layout.lines.len() > 2, "it wraps");
            for line in &layout.lines[..layout.lines.len() - 1] {
                let space = layout.glyphs[line.glyphs.clone()].last().unwrap();
                assert!(layout.parsed.text[space.index as usize..].starts_with(' '));
                assert_eq!(line.width, space.x, "{source}");
                assert!(line.width <= 200.);
            }
            for shape in layout.shapes.iter().filter(|shape| shape.paint == Paint::InlineCode) {
                assert!(shape.x + shape.w <= 200., "the background of code stays in the column");
            }
        }
    }

    #[test]
    fn the_background_of_code_has_space_before_its_first_letter_on_every_line() {
        // The code does not fit after the words, so it starts the second line.
        let layout = laid_out("Some words before `flow_rate(speed)`", 200., None);
        let line = &layout.lines[1];
        let shape = layout.shapes.iter().find(|shape| shape.paint == Paint::InlineCode).unwrap();
        let letter = line.x + layout.glyphs[line.glyphs.start].x;
        assert_eq!(letter, 0., "the letters stand below those of the line above");
        assert!((letter - shape.x - CODE_SPACE * CODE_SIZE * 14.).abs() < 0.01, "{}", shape.x);
    }

    #[test]
    fn an_item_that_starts_with_code_or_a_formula_has_its_number() {
        let layout = laid_out("1. ```\n   make check\n   ```\n2. Then push\n3. $$x$$", 400., Some(Piece { width: 1., above: 3., below: 1. }));
        let numbers: Vec<&Mark> = layout.marks.iter().filter(|mark| matches!(mark.kind, MarkKind::Number { .. })).collect();
        assert_eq!(numbers.len(), 3);
    }

    #[test]
    fn a_wide_number_stays_on_the_card_and_beside_its_words() {
        let system = WindowTextSystem::new(Arc::new(TextSystem::new(Arc::new(gpui_platform_apple::AppleTextSystem::new()))));
        for (source, em) in [("9. Nine", 14.), ("12. Twelve", 14.), ("12. Twelve", 28.), ("120. Many", 28.), ("12000. Very many", 28.)] {
            let layout = lay_out(Arc::new(crate::text::markdown::parse(source)), Room::plain(400., em), &system);
            let MarkKind::Number { glyphs, spans } = &layout.marks[0].kind else { panic!("it is a number") };
            let (x, size) = (layout.marks[0].x, layout.spans[spans.start].size);
            // The last glyph is the dot, which is narrower than half a letter.
            let end = x + layout.glyphs[glyphs.end - 1].x + 0.3 * size;
            assert!(x >= -HANG && end < layout.lines[0].x, "{source} at {em}: {x} to {end}, words from {}", layout.lines[0].x);
            assert_eq!(size == em, !source.starts_with("120"), "{source} at {em} has {size}");
        }
    }

    #[test]
    fn a_number_stands_on_the_line_of_the_words_beside_a_tall_formula() {
        let layout = laid_out("1. $x$ is tall\n2. Plain", 400., Some(Piece { width: 1., above: 3., below: 1. }));
        for (mark, line) in layout.marks.iter().zip(&layout.lines) {
            let MarkKind::Number { spans, .. } = &mark.kind else { panic!("it is a number") };
            let letters = layout.spans[line.spans.clone()].last().unwrap().baseline;
            assert!((mark.y + layout.spans[spans.start].baseline - line.y - letters).abs() < 0.01);
        }
    }
}
