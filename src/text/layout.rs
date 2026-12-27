//! Breaks a document into lines once, at 100% zoom. The canvas paints the same lines at every zoom,
//! so a line never breaks differently while the canvas zooms.

use super::markdown::{BODY, Block, Document, Face, Ink, Kind, Marker, Style, Weight};
use gpui::{Font, FontId, FontStyle, FontWeight, GlyphId, Hsla, TextRun, WindowTextSystem, font, px};
use std::{ops::Range, sync::Arc};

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
    pub width: f32,
    pub height: f32,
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
    Choice(Option<bool>),
    Image(usize),
    InlineCode,
    QuoteBar,
    Rule,
    HeadRule,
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
#[derive(Clone, Debug)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub kind: MarkKind,
}

#[derive(Clone, Debug)]
pub enum MarkKind {
    Dot { radius: f32 },
    /// Glyphs of the number in `TextLayout::glyphs`, and where they stand.
    Number { spans: Range<usize>, glyphs: Range<usize> },
    Box { is_checked: bool, size: f32 },
}

#[derive(Debug, Default)]
pub struct TextLayout {
    pub document: Arc<Document>,
    pub lines: Vec<Line>,
    pub glyphs: Vec<Glyph>,
    pub spans: Vec<Span>,
    pub shapes: Vec<Shape>,
    pub marks: Vec<Mark>,
    pub wides: Vec<Wide>,
    /// Every different letter in the text, for drawing them ahead of time.
    pub letters: Vec<Letter>,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Letter {
    pub font: FontId,
    pub id: GlyphId,
    /// The bits of the size, because floating-point numbers cannot be compared exactly.
    pub size: u32,
    /// Letters of different colors are different pictures, because macOS draws light text thicker.
    pub ink: Ink,
}

pub fn font_for(face: Face, weight: Weight, italic: bool) -> Font {
    let mut font = font(match face {
        Face::Doc => "Charter",
        Face::Ui => ".SystemUIFont",
        Face::Mono => "Menlo",
    });
    font.weight = match weight {
        Weight::Regular => FontWeight::NORMAL,
        // Charter and Menlo have no weight between regular and bold.
        Weight::Semibold if face == Face::Ui => FontWeight::SEMIBOLD,
        Weight::Semibold | Weight::Bold => FontWeight::BOLD,
    };
    font.style = if italic { FontStyle::Italic } else { FontStyle::Normal };
    font
}

/// A paragraph on one endless line.
struct Shaped {
    glyphs: Vec<Glyph>,
    /// For each glyph, its font, size, whether it is an emoji and the index of its style.
    looks: Vec<(FontId, f32, bool, usize)>,
    width: f32,
}

struct Builder<'a> {
    layout: TextLayout,
    system: &'a WindowTextSystem,
    /// The size of the document's text.
    em: f32,
    width: f32,
}

pub fn lay_out(document: Arc<Document>, width: f32, em: f32, system: &WindowTextSystem) -> TextLayout {
    let mut builder = Builder { layout: TextLayout { document: document.clone(), ..Default::default() }, system, em, width };
    let mut y = 0.;
    let mut tops = Vec::with_capacity(document.blocks.len() + 1);
    let mut index = 0;
    while index < document.blocks.len() {
        let block = &document.blocks[index];
        y += block.above * em;
        tops.push(y);
        if let Kind::Cell { table, .. } = block.kind {
            let count = document.blocks[index..].iter().take_while(|b| matches!(b.kind, Kind::Cell { table: t, .. } if t == table)).count();
            y = builder.table(&document.blocks[index..index + count], y);
            tops.resize(index + count, y);
            index += count;
            continue;
        }
        y = builder.block(block, index, y);
        index += 1;
    }
    tops.push(y);
    for quote in &document.quotes {
        let (Some(&top), Some(last)) = (tops.get(quote.blocks.start), quote.blocks.end.checked_sub(1)) else { continue };
        // The bar ends where the text of the last block ends.
        let bottom = tops.get(last + 1).map_or(y, |next| next - document.blocks.get(last + 1).map_or(0., |b| b.above * em));
        builder.layout.shapes.push(Shape { x: quote.left * em, y: top, w: 2., h: bottom - top, paint: Paint::QuoteBar, wide: None });
    }
    builder.layout.height = y;
    builder.collect_letters();
    builder.layout
}

impl Builder<'_> {
    fn block(&mut self, block: &Block, index: usize, y: f32) -> f32 {
        let left = block.left * self.em;
        let column = left..self.width.max(left + 20.);
        match &block.kind {
            Kind::Rule => {
                let width = (column.end - column.start) * 0.55;
                let x = column.start + (column.end - column.start - width) / 2.;
                self.layout.shapes.push(Shape { x, y, w: width, h: 1., paint: Paint::Rule, wide: None });
                y + 1.
            }
            Kind::Code { .. } => self.code(block, column, y),
            Kind::Image { picture: Some(image), .. } => {
                let dimensions = image.size(0);
                let actual = dimensions.width.0 as f32;
                let width = actual.min(column.end - left);
                let height = dimensions.height.0 as f32 * width / actual;
                let x = left + (column.end - left - width) / 2.;
                self.layout.shapes.push(Shape { x, y, w: width, h: height, paint: Paint::Image(index), wide: None });
                y + height
            }
            Kind::Image { picture: None, .. } => self.paragraph(block, column, y, None),
            Kind::Choice { result, .. } => {
                let inside = column.start + 0.75 * self.em..column.end - 0.75 * self.em;
                let bottom = self.paragraph(block, inside, y + 0.45 * self.em, None) + 0.45 * self.em;
                self.layout.shapes.push(Shape { x: left, y, w: column.end - left, h: bottom - y, paint: Paint::Choice(*result), wide: None });
                bottom
            }
            Kind::Text | Kind::Cell { .. } => {
                let first = self.layout.lines.len();
                let bottom = self.paragraph(block, column, y, None);
                if let Some(marker) = &block.marker {
                    self.marker(marker, left, first, block);
                }
                bottom
            }
        }
    }

    /// A box of lines that never wrap.
    fn code(&mut self, block: &Block, column: Range<f32>, y: f32) -> f32 {
        let (inset_x, inset_y) = (self.em + 1., 0.85 * self.em + 1.);
        let wide = self.layout.wides.len() as u32;
        let box_index = self.layout.shapes.len();
        self.layout.shapes.push(Shape { x: column.start, y, w: column.end - column.start, h: 0., paint: Paint::CodeBox, wide: None });
        let document = self.layout.document.clone();
        let (mut start, mut bottom, mut widest) = (block.range.start, y + inset_y, 0f32);
        for text in document.text[block.range.clone()].split('\n') {
            let range = start..start + text.len();
            start = range.end + 1;
            let shaped = self.shape(range.clone(), false);
            widest = widest.max(shaped.width);
            let inner = column.start + inset_x..column.end - inset_x;
            bottom = self.line(shaped, range, column.start + inset_x, bottom, block.line * self.em, inner, Some(wide));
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
            let shaped = self.shape(cell.range.clone(), false);
            let word = self.longest_word(&shaped, cell.range.clone());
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
        let text = &self.layout.document.text[range.clone()];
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
        let document = self.layout.document.clone();
        let height = block.line * self.em;
        let first_break = document.breaks.partition_point(|at| *at < block.range.start);
        let mut start = block.range.start;
        let stops = document.breaks[first_break..].iter().copied().take_while(|at| *at < block.range.end).chain([block.range.end]);
        for stop in stops {
            let mut shaped = self.shape(start..stop, block.is_upper);
            let ends = line_ends(&document.text, start..stop, &shaped, column.end - column.start);
            let is_right_to_left = document.text[start..stop].chars().any(is_right_to_left);
            let count = ends.len();
            for end in ends {
                let range = start..end;
                let line = match count {
                    1 => std::mem::replace(&mut shaped, Shaped { glyphs: vec![], looks: vec![], width: 0. }),
                    _ if is_right_to_left => self.shape(range.clone(), block.is_upper),
                    _ => shaped.take_until(end),
                };
                // Right-to-left paragraphs start at the right edge.
                let x = if is_right_to_left && starts_right_to_left(&document.text[start..stop]) { (column.end - line.width).max(column.start) } else { column.start };
                y = self.line(line, range, x, y, height, column.clone(), wide);
                start = end;
            }
            start = stop;
        }
        y
    }

    fn line(&mut self, shaped: Shaped, range: Range<usize>, x: f32, y: f32, height: f32, column: Range<f32>, wide: Option<u32>) -> f32 {
        let document = self.layout.document.clone();
        let (first_glyph, first_span) = (self.layout.glyphs.len(), self.layout.spans.len());
        // Letters stand where the block's main font would put them, so that lines of mixed fonts stay evenly spaced.
        let base = document.runs.get(style_at(&document, range.start)).map_or(BODY, |run| run.1);
        let main = Style { size: if base.code || base.raise != 0. { base.size / 0.82 } else { base.size }, face: if base.code { Face::Doc } else { base.face }, ..base };
        let baseline = self.baseline(&main, height);
        for (at, look) in shaped.looks.iter().enumerate() {
            let is_same = at > 0 && *look == shaped.looks[at - 1];
            let glyph = (first_glyph + at) as u32;
            if is_same {
                self.layout.spans.last_mut().expect("a span was started").glyphs.1 = glyph + 1;
                continue;
            }
            let style = &document.runs[look.3].1;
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
        // The shaded background of inline code.
        for (run, style) in document.runs[style_at(&document, range.start)..].iter().take_while(|run| run.0.start < range.end) {
            if style.code && run.end > range.start {
                let (from, to) = (shaped.x(run.start.max(range.start)), if run.end >= range.end { shaped.width } else { shaped.x(run.end) });
                let size = style.size * self.em;
                let h = size * 1.4;
                self.layout.shapes.push(Shape { x: x + from - 2., y: y + baseline - size * 1.02, w: to - from + 4., h, paint: Paint::InlineCode, wide });
            }
        }
        self.layout.lines.push(Line {
            range,
            x,
            y,
            width: shaped.width,
            height,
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
        let baseline = self.baseline(&BODY, block.line * self.em);
        let em = self.em;
        let kind = match marker {
            Marker::Bullet => MarkKind::Dot { radius: em * 0.17 },
            Marker::Task(is_checked) => MarkKind::Box { is_checked: *is_checked, size: em * 0.85 },
            Marker::Number(number) => {
                let font = font_for(Face::Doc, Weight::Regular, false);
                let run = TextRun { len: number.len(), font, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
                let shaped = self.system.layout_line(number.as_str(), px(em), &[run], None);
                let (first_glyph, first_span) = (self.layout.glyphs.len(), self.layout.spans.len());
                for run in &shaped.runs {
                    let start = self.layout.glyphs.len() as u32;
                    self.layout.glyphs.extend(run.glyphs.iter().map(|glyph| Glyph { index: 0, x: glyph.position.x.into(), id: glyph.id }));
                    let glyphs = (start, self.layout.glyphs.len() as u32);
                    self.layout.spans.push(Span { glyphs, font: run.font_id, size: em, is_emoji: false, ink: Ink::Faint, is_link: false, is_struck: false, baseline });
                }
                let x = left - em * 0.45 - f32::from(shaped.width);
                let kind = MarkKind::Number { spans: first_span..self.layout.spans.len(), glyphs: first_glyph..self.layout.glyphs.len() };
                self.layout.marks.push(Mark { x, y: line.y, kind });
                return;
            }
        };
        let (x, y) = match kind {
            MarkKind::Dot { .. } => (left - em * 0.62, line.y + baseline - em * 0.27),
            _ => (left - em * 0.2 - em * 0.85, line.y + baseline - em * 0.76),
        };
        self.layout.marks.push(Mark { x, y, kind });
    }

    fn shape(&self, range: Range<usize>, is_upper: bool) -> Shaped {
        let document = &self.layout.document;
        let mut shaped = Shaped { glyphs: Vec::with_capacity(range.len()), looks: Vec::with_capacity(range.len()), width: 0. };
        for (at, (run, style)) in document.runs.iter().enumerate().skip(style_at(document, range.start)) {
            let part = run.start.max(range.start)..run.end.min(range.end);
            if run.start >= range.end {
                break;
            }
            if part.is_empty() {
                continue;
            }
            let mut text = document.text[part.clone()].replace(['\n', '\r'], " ");
            if text.contains('\t') {
                text = text.replace('\t', " "); // A tab has no width of its own. Code keeps its columns below.
            }
            if is_upper {
                text = upper(&text);
            }
            // Each run is shaped alone, so an invisible letter tells it which way the whole paragraph goes.
            let has_direction = text.chars().any(is_right_to_left);
            if has_direction {
                text.insert(0, if starts_right_to_left(&document.text[range.clone()]) { '\u{200F}' } else { '\u{200E}' });
            }
            let added_bytes = if has_direction { 3 } else { 0 };
            let font = font_for(style.face, style.weight, style.italic);
            let size = style.size * self.em;
            let look = TextRun { len: text.len(), font, color: Hsla::default(), background_color: None, underline: None, strikethrough: None };
            let line = self.system.layout_line(text, px(size), &[look], None);
            let tracking = style.tracking * size;
            let tab = style.face == Face::Mono && !style.code && document.text[part.clone()].contains('\t');
            let (mut added, mut before) = (0., shaped.width);
            for run in &line.runs {
                for glyph in run.glyphs.iter().filter(|glyph| glyph.index >= added_bytes) {
                    let index = part.start + glyph.index - added_bytes;
                    let x = before + f32::from(glyph.position.x) + added;
                    shaped.glyphs.push(Glyph { index: index as u32, x, id: glyph.id });
                    shaped.looks.push((run.font_id, size, glyph.is_emoji, at));
                    added += tracking;
                    if tab && document.text.as_bytes()[index] == b'\t' {
                        // Tabs stop at every eighth column.
                        let step = f32::from(self.system.layout_width(run.font_id, px(size), ' '));
                        let column = (x / step).round();
                        added += step * (7. - column % 8.);
                    }
                }
            }
            before += f32::from(line.width) + added;
            shaped.width = before;
        }
        shaped
    }

    fn collect_letters(&mut self) {
        let layout = &mut self.layout;
        let mut letters: Vec<_> = (layout.spans.iter())
            .filter(|span| !span.is_emoji)
            .flat_map(|span| layout.glyphs[span.glyphs.0 as usize..span.glyphs.1 as usize].iter().map(|glyph| Letter { font: span.font, id: glyph.id, size: span.size.to_bits(), ink: span.ink }))
            .collect();
        letters.sort_unstable_by_key(|letter| (letter.font.0, letter.size, letter.id.0, letter.ink));
        letters.dedup();
        layout.letters = letters;
    }
}

/// The first run that reaches past `index`.
fn style_at(document: &Document, index: usize) -> usize {
    document.runs.partition_point(|run| run.0.end <= index)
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
        let count = self.glyphs.partition_point(|glyph| (glyph.index as usize) < end);
        let from = self.glyphs.first().map_or(0., |glyph| glyph.x);
        let to = self.glyphs.get(count).map_or(self.width, |glyph| glyph.x);
        let rest = self.glyphs.split_off(count);
        let looks = self.looks.split_off(count);
        let mut line = Shaped { glyphs: std::mem::replace(&mut self.glyphs, rest), looks: std::mem::replace(&mut self.looks, looks), width: to - from };
        line.glyphs.iter_mut().for_each(|glyph| glyph.x -= from);
        line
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
        let Some(line) = self.line_at(x, y) else { return if y < 0. { 0 } else { self.document.text.len() } };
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
            Some(line) if index >= self.end_of(line) && index > line.range.start => self.document.text.floor_char_boundary(index - 1),
            _ => index,
        }
    }

    /// The space at the end of a wrapped line is not a place to stop, because the next line starts there.
    fn end_of(&self, line: &Line) -> usize {
        line.range.start + self.document.text[line.range.clone()].trim_end().len()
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
        let line = self.lines.iter().find(|line| line.y + line.height > y);
        line.map_or((0, 0.), |line| (line.range.start, (y - line.y) / line.height))
    }

    /// The height of a place from `place_at` in this layout, which may have other lines.
    pub fn height_of(&self, (index, share): (usize, f32)) -> f32 {
        self.line_of(index).map_or(0., |line| line.y + share * line.height).max(0.)
    }

    /// The address of the link under a point.
    pub fn link_at(&self, x: f32, y: f32, shifts: &[f32]) -> Option<&str> {
        let line = self.lines.iter().find(|line| {
            let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
            y >= line.y && y < line.y + line.height && x + shift >= line.x && x + shift < line.x + line.width
        })?;
        let shift = line.wide.and_then(|wide| shifts.get(wide as usize)).copied().unwrap_or(0.);
        let glyph = self.glyphs[line.glyphs.clone()].iter().rfind(|glyph| glyph.x <= x + shift - line.x)?;
        let (_, style) = self.document.runs.get(style_at(&self.document, glyph.index as usize))?;
        self.document.links.get(style.link? as usize).map(String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two paragraphs, "gone" and "one". Every letter is 10 wide and every line 20 high.
    fn two_lines() -> TextLayout {
        let line = |range: Range<usize>, y: f32| Line { x: 0., y, width: range.len() as f32 * 10., height: 20., glyphs: range.clone(), spans: 0..0, column: 0. ..100., wide: None, range };
        TextLayout {
            document: Arc::new(Document { text: "goneone".into(), ..Default::default() }),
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
}
