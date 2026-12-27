//! Text on a page that a person can select. pdf.js finds the pieces of text and where each letter ends.

use super::page::{Page, Point, Quad, around};
use regex::Regex;
use serde_json::Value;
use std::{ops::Range, sync::LazyLock};

/// A piece of text on one line.
#[derive(Clone, Debug)]
pub struct Piece {
    /// Places in the text count UTF-16 units, as in the original.
    pub text: Vec<u16>,
    /// Where the line of the text starts, and its direction with a length of 1.
    start: Point,
    along: Point,
    /// The direction and size of tall letters.
    up: Point,
    /// How far the letters reach above and below the line, as a share of `up`.
    ascent: f64,
    descent: f64,
    /// Where each letter ends, along the line.
    bounds: Vec<f64>,
    ends_line: bool,
}

impl Piece {
    fn read(item: &Value) -> Option<Piece> {
        let transform: Vec<f64> = item["transform"].as_array()?.iter().map(Value::as_f64).collect::<Option<_>>()?;
        let [a, b, c, d, x, y]: [f64; 6] = transform.try_into().ok()?;
        let text: Vec<u16> = item["str"].as_str()?.encode_utf16().collect();
        let ends_line = item["hasEOL"] == true;
        if item["vertical"] == true {
            // Vertical text runs down from its start, with the line in the middle of the letters.
            let step = item["height"].as_f64()? / text.len().max(1) as f64;
            let bounds = (0..=text.len()).map(|at| at as f64 * step).collect();
            return Some(Piece { text, start: [x, y], along: [0., -1.], up: [a.hypot(b), 0.], ascent: 0.5, descent: -0.5, bounds, ends_line });
        }
        let length = a.hypot(b);
        let bounds: Vec<f64> = item["bounds"].as_array()?.iter().map(|bound| bound.as_f64().unwrap_or(0.)).collect();
        let is_right = length > 0. && bounds.len() == text.len() + 1;
        is_right.then(|| Piece { start: [x, y], along: [a / length, b / length], up: [c, d], ascent: item["ascent"].as_f64().unwrap_or(1.), descent: item["descent"].as_f64().unwrap_or(0.), text, bounds, ends_line })
    }

    /// The corners of some letters in points of the page.
    pub fn quad(&self, range: Range<usize>) -> Quad {
        let at = |along: f64, up: f64| [0, 1].map(|i| self.start[i] + self.along[i] * along + self.up[i] * up);
        let (from, to) = (self.bounds[range.start], self.bounds[range.end]);
        [at(from, self.ascent), at(to, self.ascent), at(to, self.descent), at(from, self.descent)]
    }

    /// The place between two letters that is closest to a point of the page.
    fn closest(&self, [x, y]: Point) -> usize {
        let along = (x - self.start[0]) * self.along[0] + (y - self.start[1]) * self.along[1];
        let distance = |at: &usize| (self.bounds[*at] - along).abs();
        (0..self.bounds.len()).filter(|at| !is_inside_letter(&self.text, *at)).min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(0)
    }

    /// The word at a place. An apostrophe or a hyphen between letters belongs to the word.
    fn word(&self, at: usize) -> Option<Range<usize>> {
        static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}\p{M}_]+(?:[\u{2019}'\u{2010}\u{2011}\u{2013}-][\p{L}\p{N}\p{M}_]+)*").expect("the pattern is right"));
        let text = String::from_utf16_lossy(&self.text);
        let units = |bytes: usize| text[..bytes].encode_utf16().count();
        let words: Vec<Range<usize>> = WORD.find_iter(&text).map(|word| units(word.start())..units(word.end())).collect();
        words.iter().find(|word| word.contains(&at)).or_else(|| words.iter().find(|word| word.end == at)).cloned()
    }
}

fn is_inside_letter(text: &[u16], at: usize) -> bool {
    text.get(at).is_some_and(|unit| (0xdc00..0xe000).contains(unit))
}

pub type Pieces = Vec<Piece>;

pub fn read(items: &Value) -> Pieces {
    items.as_array().into_iter().flatten().filter_map(Piece::read).collect()
}

/// A place in the text of the PDF: the page by its index, the piece and the letter. Places are in the order of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot {
    pub page: usize,
    pub piece: usize,
    pub at: usize,
}

fn is_in([left, top, right, bottom]: [f64; 4], [x, y]: Point) -> bool {
    x >= left && x <= right && y >= top && y <= bottom
}

/// The text at a point of the page, if there is any.
pub fn spot_on(pieces: &[Piece], page: &Page, index: usize, point: Point) -> Option<Spot> {
    let seen = page.seen(point);
    let is_on = |piece: &Piece| !piece.text.is_empty() && around(piece.quad(0..piece.text.len()).map(|corner| page.seen(corner))).is_some_and(|bounds| is_in(bounds, seen));
    let piece = pieces.iter().rposition(is_on)?;
    Some(Spot { page: index, piece, at: pieces[piece].closest(point) })
}

/// The text closest to a point of the page: on the closest line, and there the closest piece.
pub fn spot_near(pieces: &[Piece], page: &Page, index: usize, point: Point) -> Option<Spot> {
    let [x, y] = page.seen(point);
    let away = |piece: &Piece| {
        let [left, top, right, bottom] = around(piece.quad(0..piece.text.len()).map(|corner| page.seen(corner))).expect("there are four corners");
        ((top - y).max(y - bottom).max(0.), (left - x).max(x - right).max(0.))
    };
    let pieces_with_text = pieces.iter().enumerate().filter(|(_, piece)| !piece.text.is_empty());
    let (piece, _) = pieces_with_text.map(|(at, piece)| (at, away(piece))).min_by(|(_, a), (_, b)| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))?;
    Some(Spot { page: index, piece, at: pieces[piece].closest(point) })
}

/// The word at a place, or the whole piece.
pub fn unit(pieces: &[Piece], spot: Spot, is_word: bool) -> Option<(Spot, Spot)> {
    let piece = &pieces[spot.piece];
    let range = if is_word { piece.word(spot.at)? } else { 0..piece.text.len() };
    Some((Spot { at: range.start, ..spot }, Spot { at: range.end, ..spot }))
}

/// The selected part of each piece on one page, and whether the selection goes on after the piece.
fn parts(pieces: &[Piece], page: usize, from: Spot, to: Spot) -> impl Iterator<Item = (&Piece, Range<usize>, bool)> {
    pieces.iter().enumerate().filter_map(move |(index, piece)| {
        let [start, end] = [0, piece.text.len()].map(|at| Spot { page, piece: index, at });
        let (first, last) = (from.max(start), to.min(end));
        (first <= last).then(|| (piece, first.at..last.at, to > end))
    })
}

/// The corners of the selected text on one page.
pub fn quads(pieces: &[Piece], page: usize, from: Spot, to: Spot) -> Vec<Quad> {
    parts(pieces, page, from, to).filter(|(_, range, _)| !range.is_empty()).map(|(piece, range, _)| piece.quad(range)).collect()
}

/// The selected text on one page, with its line breaks.
pub fn text(pieces: &[Piece], page: usize, from: Spot, to: Spot) -> String {
    let mut text = vec![];
    for (piece, range, goes_on) in parts(pieces, page, from, to) {
        text.extend_from_slice(&piece.text[range]);
        if piece.ends_line && goes_on {
            text.push(u16::from(b'\n'));
        }
    }
    String::from_utf16_lossy(&text)
}

/// The text whose start lies in an area of the page, in one line.
pub fn text_inside(pieces: &[Piece], quad: &Quad) -> String {
    let bounds = around(*quad).expect("there are four corners");
    let inside = pieces.iter().filter(|piece| is_in(bounds, piece.start)).map(|piece| String::from_utf16_lossy(&piece.text));
    inside.collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}
