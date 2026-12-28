//! Lays out styled text once, at 100% zoom, and paints it at any zoom.
//! Lines therefore never break differently while the canvas zooms.

use crate::{
    markdown::{Face, Look, Rich, Tint},
    theme::Theme,
};
use gpui::{
    Bounds, Font, FontId, FontStyle, FontWeight, GlyphId, Hsla, Pixels, Point, TextRun, UnderlineStyle, Window, WindowTextSystem,
    bounds, fill, font, point, px, size,
};
use std::{ops::Range, sync::Arc};

struct Glyph {
    /// Where its character starts in the text.
    index: usize,
    /// From the start of the line.
    x: f32,
    id: GlyphId,
    font: FontId,
    size: f32,
    emoji: bool,
    look: usize,
}

pub struct Line {
    pub range: Range<usize>,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    baseline: f32,
    glyphs: Range<usize>,
    /// The part of the width this line belongs to: a table cell, or everything.
    column: Range<f32>,
}

pub struct TextLayout {
    pub rich: Arc<Rich>,
    pub lines: Vec<Line>,
    glyphs: Vec<Glyph>,
    /// The lines under table rows: x, y and width.
    rules: Vec<(f32, f32, f32)>,
    pub height: f32,
}

const CELL_PADDING: f32 = 6.;

pub fn font_for(look: &Look) -> Font {
    let mut font = font(match look.face {
        Face::Body => "Charter",
        Face::Ui => ".SystemUIFont",
        Face::Mono => "Menlo",
    });
    if look.bold {
        font.weight = if look.face == Face::Ui { FontWeight::SEMIBOLD } else { FontWeight::BOLD };
    }
    if look.italic {
        font.style = FontStyle::Italic;
    }
    font
}

struct Shaped {
    glyphs: Vec<Glyph>,
    width: f32,
}

fn shape(rich: &Rich, zoom: f32, range: Range<usize>, system: &WindowTextSystem) -> Shaped {
    let mut shaped = Shaped { glyphs: vec![], width: 0. };
    let first = rich.runs.partition_point(|r| r.0.end <= range.start);
    for (look_index, (run, look)) in rich.runs.iter().enumerate().skip(first) {
        let part = run.start.max(range.start)..run.end.min(range.end);
        if part.start >= range.end {
            break;
        }
        if part.is_empty() {
            continue;
        }
        let run = TextRun {
            len: part.len(),
            font: font_for(look),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        // A tab would have no width.
        let text = rich.text[part.clone()].replace(['\t', '\r'], " ");
        let size = look.size * zoom;
        let line = system.layout_line(text, px(size), &[run], None);
        for run in &line.runs {
            for glyph in run.glyphs.iter() {
                shaped.glyphs.push(Glyph {
                    index: part.start + glyph.index,
                    x: shaped.width + f32::from(glyph.position.x),
                    id: glyph.id,
                    font: run.font_id,
                    size,
                    emoji: glyph.is_emoji,
                    look: look_index,
                });
            }
        }
        shaped.width += f32::from(line.width);
    }
    shaped
}

fn is_right_to_left(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0x590..=0x8FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

/// Where the lines of a paragraph end, in bytes from the start of the text.
fn line_ends(text: &str, range: Range<usize>, shaped: &Shaped, first_width: f32, width: f32) -> Vec<usize> {
    let x = |index: usize| match shaped.glyphs.partition_point(|g| g.index < index) {
        i if i < shaped.glyphs.len() => shaped.glyphs[i].x,
        _ => shaped.width,
    };
    let mut ends = vec![];
    let mut start = range.start;
    let mut last = start;
    let available = |ends: &Vec<usize>| if ends.is_empty() { first_width } else { width };
    if shaped.width <= first_width {
        return vec![range.end];
    }
    for (offset, _) in unicode_linebreak::linebreaks(&text[range.clone()]) {
        let next = range.start + offset;
        let visible = start + text[start..next].trim_end().len();
        if x(visible) - x(start) > available(&ends) {
            if last > start {
                ends.push(last);
                start = last;
            }
            // A word that is wider than a whole line breaks anywhere.
            loop {
                let visible = start + text[start..next].trim_end().len();
                let limit = x(start) + available(&ends);
                if x(visible) <= limit {
                    break;
                }
                use unicode_segmentation::UnicodeSegmentation;
                let mut cut = start;
                for (i, part) in text[start..visible].grapheme_indices(true) {
                    if i > 0 && x(start + i + part.len()) > limit {
                        break;
                    }
                    cut = start + i + part.len();
                }
                if cut >= visible {
                    break;
                }
                ends.push(cut);
                start = cut;
            }
        }
        last = next;
    }
    ends.push(range.end);
    ends
}

impl TextLayout {
    /// `text_zoom` changes the size of the letters, while the width stays.
    pub fn new(rich: Arc<Rich>, width: f32, text_zoom: f32, system: &WindowTextSystem) -> Self {
        let mut layout = Self { lines: vec![], glyphs: vec![], rules: vec![], height: 0., rich: rich.clone() };
        let mut y = 0.;
        let mut gap: f32 = 0.;
        let mut paragraphs = rich.paragraphs.iter().peekable();
        while let Some(paragraph) = paragraphs.next() {
            if let Some(cell) = paragraph.cell {
                if cell.column == 0 && (cell.row == 0 || layout.rules.is_empty()) {
                    y += gap;
                }
                let column_width = width / cell.columns.max(1) as f32;
                // All cells of a row start at the same height, and the tallest one decides where the next row starts.
                let mut bottom = y;
                let mut current = Some(paragraph);
                gap = 0.;
                while let Some(p) = current {
                    let Some(this) = p.cell else { break };
                    let left = column_width * this.column as f32;
                    let inner = left + CELL_PADDING..(left + column_width - CELL_PADDING).max(left + CELL_PADDING + 1.);
                    let end = layout.add(p, inner, y + CELL_PADDING, text_zoom, system);
                    bottom = f32::max(bottom, end + CELL_PADDING);
                    gap = p.after;
                    let same_row = |next: &&crate::markdown::Paragraph| next.cell.is_some_and(|n| n.table == this.table && n.row == this.row);
                    current = paragraphs.next_if(same_row);
                }
                y = bottom;
                layout.rules.push((0., y, width));
                y += 1.;
                continue;
            }
            if !layout.lines.is_empty() {
                y += gap + paragraph.before;
            }
            y = layout.add(paragraph, 0.0..width, y, text_zoom, system);
            gap = paragraph.after;
        }
        layout.height = y;
        layout
    }

    fn add(&mut self, p: &crate::markdown::Paragraph, column: Range<f32>, mut y: f32, zoom: f32, system: &WindowTextSystem) -> f32 {
        let rich = self.rich.clone();
        let width = |indent: f32| (column.end - column.start - indent).max(20.);
        let mut shaped = shape(&rich, zoom, p.range.clone(), system);
        let right_to_left = is_right_to_left(&rich.text[p.range.clone()]);
        let ends = line_ends(&rich.text, p.range.clone(), &shaped, width(p.first_indent), width(p.indent));
        let count = ends.len();
        let mut start = p.range.start;
        for (i, end) in ends.into_iter().enumerate() {
            let range = start..end;
            start = end;
            let line = if count == 1 {
                std::mem::replace(&mut shaped, Shaped { glyphs: vec![], width: 0. })
            } else if right_to_left {
                shape(&rich, zoom, range.clone(), system)
            } else {
                let rest = shaped.glyphs.split_off(shaped.glyphs.partition_point(|g| g.index < end));
                let from = shaped.glyphs.first().map_or(0., |g| g.x);
                let to = rest.first().map_or(shaped.width, |g| g.x);
                let mut glyphs = std::mem::replace(&mut shaped.glyphs, rest);
                glyphs.iter_mut().for_each(|g| g.x -= from);
                Shaped { glyphs, width: to - from }
            };
            let (mut ascent, mut descent) = (0f32, 0f32);
            let measure = |font: FontId, size: f32| {
                let (ascent, descent): (f32, f32) = (system.ascent(font, px(size)).into(), system.descent(font, px(size)).into());
                (ascent, descent.abs())
            };
            // Glyphs of the same run share a font, so look only where it changes.
            let mut last = None;
            for glyph in &line.glyphs {
                if last != Some((glyph.font, glyph.look)) && !glyph.emoji {
                    last = Some((glyph.font, glyph.look));
                    let (up, down) = measure(glyph.font, glyph.size);
                    (ascent, descent) = (ascent.max(up), descent.max(down));
                }
            }
            if ascent == 0. {
                let look = rich.runs.iter().find(|r| r.0.end > range.start).or(rich.runs.last()).map(|r| r.1.clone());
                let look = look.unwrap_or(Look::plain(Face::Body, 16.));
                (ascent, descent) = measure(system.resolve_font(&font_for(&look)), look.size * zoom);
            }
            let height = (ascent + descent).ceil() + p.leading;
            let first = self.glyphs.len();
            self.glyphs.extend(line.glyphs);
            self.lines.push(Line {
                range,
                x: column.start + if i == 0 { p.first_indent } else { p.indent },
                y,
                width: line.width,
                height,
                baseline: ascent.ceil(),
                glyphs: first..self.glyphs.len(),
                column: column.clone(),
            });
            y += height;
        }
        y
    }

    pub fn line_of(&self, index: usize) -> Option<&Line> {
        let after = self.lines.partition_point(|line| line.range.start <= index);
        self.lines.get(after.saturating_sub(1))
    }

    /// How far right of the start of the line a character is.
    fn offset(&self, line: &Line, index: usize) -> f32 {
        let glyphs = &self.glyphs[line.glyphs.clone()];
        glyphs.iter().find(|g| g.index >= index).map_or(line.width, |g| g.x)
    }

    pub fn caret(&self, index: usize) -> (f32, f32, f32) {
        match self.line_of(index) {
            Some(line) => (line.x + self.offset(line, index), line.y, line.height),
            None => (0., 0., 20.),
        }
    }

    /// The character closest to a point.
    pub fn index_at(&self, x: f32, y: f32) -> usize {
        let distance = |line: &Line| {
            let vertical = (line.y - y).max(y - line.y - line.height).max(0.);
            let horizontal = (line.column.start - x).max(x - line.column.end).max(0.);
            (vertical, horizontal)
        };
        let Some(line) = self.lines.iter().min_by(|a, b| distance(a).partial_cmp(&distance(b)).unwrap_or(std::cmp::Ordering::Equal)) else {
            return 0;
        };
        let x = x - line.x;
        let glyphs = &self.glyphs[line.glyphs.clone()];
        for (i, glyph) in glyphs.iter().enumerate() {
            let end = glyphs.get(i + 1).map_or(line.width, |g| g.x);
            if x < (glyph.x + end) / 2. {
                return glyph.index;
            }
        }
        // The space at the end of a wrapped line is not a place to put the caret, because the next line starts there.
        let text = &self.rich.text[line.range.clone()];
        let wraps = self.rich.text[line.range.end..].chars().next().is_some_and(|c| c != '\n');
        if wraps { line.range.start + text.trim_end().len() } else { line.range.end }
    }

    /// The link under a point.
    pub fn link_at(&self, x: f32, y: f32) -> Option<&str> {
        let line = self.lines.iter().find(|l| y >= l.y && y < l.y + l.height && x >= l.x && x < l.x + l.width)?;
        let glyph = self.glyphs[line.glyphs.clone()].iter().rfind(|g| g.x <= x - line.x)?;
        self.rich.runs[glyph.look].1.link.as_deref()
    }

    pub fn middle_of(&self, range: &Range<usize>) -> f32 {
        let (_, top, _) = self.caret(range.start);
        let (_, bottom, height) = self.caret(range.end);
        (top + bottom + height) / 2.
    }

    fn highlights(&self, range: &Range<usize>, visible: Range<usize>, mut paint: impl FnMut(f32, f32, f32, f32)) {
        for line in &self.lines[visible] {
            let (start, end) = (range.start.max(line.range.start), range.end.min(line.range.end));
            let is_empty_inside = line.range.is_empty() && range.start <= line.range.start && range.end > line.range.end;
            if start >= end && !is_empty_inside {
                continue;
            }
            let left = self.offset(line, start);
            let right = if end == line.range.end { line.width } else { self.offset(line, end) };
            paint(line.x + left, line.y, (right - left).max(4.), line.height);
        }
    }

    /// Paints the part inside `clip`. `origin` is where the text starts in the window.
    pub fn paint(&self, origin: Point<Pixels>, clip: Bounds<Pixels>, style: PaintStyle, window: &mut Window) {
        let PaintStyle { zoom, raster_zoom, theme, selection, passages } = style;
        let place = |x: f32, y: f32| point(origin.x + px(x * zoom), origin.y + px(y * zoom));
        let top = f32::from(clip.top() - origin.y) / zoom;
        let bottom = f32::from(clip.bottom() - origin.y) / zoom;
        // The lines of a table row are beside each other, so their order is not strictly by height. A margin covers that.
        let first = self.lines.partition_point(|l| l.y + l.height < top - 200.);
        let last = first + self.lines[first..].partition_point(|l| l.y < bottom + 200.);
        let area = |x: f32, y: f32, w: f32, h: f32| bounds(place(x, y), size(px(w * zoom), px(h * zoom)));

        for (range, look) in &self.rich.runs {
            let shown = self.lines.get(first).zip(self.lines[..last].last());
            if !look.code || shown.is_none_or(|(a, b)| range.end <= a.range.start || range.start >= b.range.end) {
                continue;
            }
            self.highlights(range, first..last, |x, y, w, h| window.paint_quad(fill(area(x, y, w, h - 1.), theme.rule.opacity(0.38))));
        }
        for passage in passages {
            self.highlights(passage, first..last, |x, y, w, h| window.paint_quad(fill(area(x, y, w, h), theme.blue.opacity(0.14))));
        }
        if !selection.is_empty() {
            self.highlights(&selection, first..last, |x, y, w, h| window.paint_quad(fill(area(x, y, w, h), theme.selection)));
        }
        for &(x, y, width) in &self.rules {
            if y > top && y < bottom {
                window.paint_quad(fill(bounds(place(x, y), size(px(width * zoom), px(1.))), theme.rule));
            }
        }
        for line in &self.lines[first..last] {
            if line.y + line.height < top || line.y > bottom {
                continue;
            }
            let baseline = line.y + line.baseline;
            for glyph in &self.glyphs[line.glyphs.clone()] {
                let look = &self.rich.runs[glyph.look].1;
                let at = place(line.x + glyph.x, baseline);
                let size = px(glyph.size * raster_zoom);
                // A glyph that cannot be drawn leaves a gap, as in every text view.
                let _ = if glyph.emoji {
                    window.paint_emoji(at, glyph.font, glyph.id, size)
                } else {
                    window.paint_glyph(at, glyph.font, glyph.id, size, theme.text(look))
                };
            }
            self.paint_lines(line, baseline, &place, zoom, theme, window);
        }
    }

    /// Underlines links and strikes through deleted text.
    fn paint_lines(&self, line: &Line, baseline: f32, place: &impl Fn(f32, f32) -> Point<Pixels>, zoom: f32, theme: &Theme, window: &mut Window) {
        let first = self.rich.runs.partition_point(|r| r.0.end <= line.range.start);
        for (range, look) in self.rich.runs[first..].iter().take_while(|r| r.0.start < line.range.end) {
            if look.link.is_none() && !look.strike {
                continue;
            }
            let start = self.offset(line, range.start.max(line.range.start));
            let end = if range.end >= line.range.end { line.width } else { self.offset(line, range.end) };
            let y = if look.strike { baseline - look.size * 0.28 } else { baseline + 2. };
            let style = UnderlineStyle { thickness: px(zoom.max(0.5)), color: Some(theme.text(look)), wavy: false };
            window.paint_underline(place(line.x + start, y), px((end - start) * zoom), &style);
        }
    }
}

pub struct PaintStyle<'a> {
    pub zoom: f32,
    /// The zoom the letters are drawn at. While zooming it moves in steps, so that letters can be reused between frames.
    pub raster_zoom: f32,
    pub theme: &'a Theme,
    pub selection: Range<usize>,
    pub passages: &'a [Range<usize>],
}

impl Theme {
    fn text(&self, look: &Look) -> Hsla {
        match look.tint {
            _ if look.link.is_some() => self.blue,
            Tint::Ink => self.ink,
            Tint::Stone => self.stone,
        }
    }
}
