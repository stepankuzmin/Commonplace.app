//! One card: a document at a place on the canvas.

use super::{camera::Rect, letters::ReadyLevels};
use crate::text::{
    layout::{TextLayout, lay_out},
    markdown::{self, BODY, Block, Document, Face, Ink, Kind, Style, Weight},
};
use gpui::WindowTextSystem;
use serde_json::Value;
use std::{ops::Range, sync::Arc};

/// The size of a document's text on the canvas.
pub const EM: f32 = 14.;
pub const HEAD: f32 = 35.;
/// The empty space around the text: left, right, and above and below.
pub const INSET: (f32, f32, f32) = (17., 13., 14.);
const COLLAPSED: f32 = 36.;
const ROOT_SIZE: (f32, f32) = (480., 580.);
const CHILD_SIZE: (f32, f32) = (420., 460.);

/// The text in another card that a card was asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub range: Range<usize>,
}

pub struct Card {
    pub id: String,
    pub parent: Option<String>,
    pub document: Arc<Document>,
    pub layout: Arc<TextLayout>,
    pub title: Arc<TextLayout>,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// The tallest the card may be. A short document makes a shorter card.
    pub max_h: f32,
    pub text_scale: f32,
    pub is_root: bool,
    pub is_note: bool,
    pub is_docked: bool,
    pub is_collapsed: bool,
    pub is_pending: bool,
    pub is_followup: bool,
    pub anchor: Option<Anchor>,
    /// How far the text is scrolled down.
    pub scroll: f32,
    /// How far each code block or table is scrolled sideways.
    pub shifts: Vec<f32>,
    /// The sizes at which the title and the text can be shown without drawing new letters.
    pub ready: [ReadyLevels; 2],
    /// Whether the last frame showed letters and not bars.
    pub has_letters: bool,
}

fn title_layout(title: &str, width: f32, system: &WindowTextSystem) -> Arc<TextLayout> {
    let style = Style { face: Face::Ui, size: 1., weight: Weight::Semibold, ink: Ink::Heading, tracking: 0.01, ..BODY };
    let line = |text: String| {
        let range = 0..text.len();
        let block = Block { range: range.clone(), kind: Kind::Text, above: 0., left: 0., line: 1.55, marker: None, is_upper: false };
        let runs = if text.is_empty() { vec![] } else { vec![(range, style)] };
        lay_out(Arc::new(Document { text, runs, blocks: vec![block], ..Default::default() }), 1e6, 11.5, system)
    };
    let text = title.replace(['\n', '\r'], " ");
    let whole = line(text.clone());
    if whole.lines[0].width <= width {
        return Arc::new(whole);
    }
    let end = whole.index_at(width - 12., 0., &[]);
    Arc::new(line(format!("{}…", text[..end].trim_end())))
}

impl Card {
    /// Reads a node of a saved document. It is slow, so it runs on a background thread.
    pub fn new(node: &Value, root: &str, system: &WindowTextSystem) -> Option<Card> {
        let id = node["id"].as_str()?.to_string();
        let origin = &node["origin"];
        let is_root = id == root;
        let (default_w, default_h) = if is_root { ROOT_SIZE } else { CHILD_SIZE };
        let number = |value: &Value| value.as_f64().map(|n| n as f32);
        let w = number(&node["size"]["w"]).unwrap_or(default_w);
        let text_scale = number(&node["font_scale"]).unwrap_or(1.);
        let document = Arc::new(markdown::parse(node["markdown"].as_str().unwrap_or_default()));
        let layout = Arc::new(lay_out(document.clone(), text_width(w), EM * text_scale, system));
        let anchor = (|| {
            let offset = |name| origin["anchor"][name].as_u64().map(|n| n as usize);
            Some(Anchor { range: offset("offset_start")?..offset("offset_end")? })
        })();
        Some(Card {
            title: title_layout(node["title"].as_str().unwrap_or_default(), w - 26., system),
            shifts: vec![0.; layout.wides.len()],
            parent: node["parent_id"].as_str().map(str::to_string),
            x: number(&node["position"]["x"]).unwrap_or(0.),
            y: number(&node["position"]["y"]).unwrap_or(0.),
            w,
            max_h: number(&node["size"]["h"]).unwrap_or(default_h),
            text_scale,
            is_root,
            is_note: origin["kind"] == "note",
            is_docked: node["extensions"]["note"]["docked"] == true,
            is_collapsed: node["collapsed"] == true,
            is_pending: node["status"] == "pending",
            is_followup: origin["branch_type"] == "followup",
            anchor,
            scroll: 0.,
            ready: Default::default(),
            has_letters: false,
            id,
            document,
            layout,
        })
    }

    pub fn frame(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.w, h: self.height() }
    }

    pub fn height(&self) -> f32 {
        if self.is_collapsed {
            return COLLAPSED;
        }
        if self.is_root || (self.is_note && self.parent.is_none()) {
            return self.max_h;
        }
        (HEAD + 1. + self.layout.height + 2. * INSET.2).min(self.max_h)
    }

    /// The part of the card that shows its text, on the canvas.
    pub fn body(&self) -> Rect {
        let frame = self.frame();
        Rect { x: frame.x + 1., y: frame.y + HEAD, w: frame.w - 2., h: (frame.h - HEAD - 1.).max(0.) }
    }

    /// The most the text can scroll down.
    pub fn overflow(&self) -> f32 {
        if self.is_collapsed { 0. } else { (self.layout.height + 2. * INSET.2 - self.body().h).max(0.) }
    }

    pub fn scroll_by(&mut self, by: f32) -> bool {
        let before = self.scroll;
        self.scroll = (self.scroll + by).clamp(0., self.overflow());
        self.scroll != before
    }

    /// Where the text starts on the canvas.
    pub fn text_origin(&self) -> (f32, f32) {
        (self.x + INSET.0, self.y + HEAD + INSET.2 - self.scroll)
    }

    /// The middle of a stretch of text on the canvas, kept inside the visible part of the card.
    pub fn mark(&self, range: &Range<usize>) -> Option<(f32, f32)> {
        if self.is_collapsed || range.end > self.document.text.len() {
            return None;
        }
        let (first, last) = (self.layout.line_of(range.start)?, self.layout.line_of(range.end.saturating_sub(1).max(range.start))?);
        let (origin_x, origin_y) = self.text_origin();
        let (left, right) = if first.range == last.range {
            (first.x + self.layout.offset(first, range.start), first.x + self.layout.offset(first, range.end))
        } else {
            (first.column.start, first.column.end)
        };
        let body = self.body();
        let y = origin_y + (first.y + last.y + last.height) / 2.;
        Some(((origin_x + (left + right) / 2.).clamp(body.x + 10., (body.right() - 10.).max(body.x + 10.)), y.clamp(body.y + 10., (body.bottom() - 10.).max(body.y + 10.))))
    }
}

pub fn text_width(card_width: f32) -> f32 {
    card_width - INSET.0 - INSET.1
}

/// Reads all cards of a document on every core. Positions of anchors in a file count UTF-16 units, and here they count bytes.
pub fn read_cards(hole: &Value, text_system: &Arc<gpui::TextSystem>) -> Vec<Card> {
    let root = hole["root_id"].as_str().unwrap_or_default();
    let nodes = hole["nodes"].as_array().map(Vec::as_slice).unwrap_or_default();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(nodes.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut cards: Vec<(usize, Card)> = std::thread::scope(|scope| {
        let work = || {
            let system = WindowTextSystem::new(text_system.clone());
            let mut done = vec![];
            while let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                && let Some(node) = nodes.get(index)
            {
                done.extend(Card::new(node, root, &system).map(|card| (index, card)));
            }
            done
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("reading a card does not panic")).collect()
    });
    cards.sort_by_key(|(index, _)| *index);
    let mut cards: Vec<Card> = cards.into_iter().map(|(_, card)| card).collect();
    let texts: std::collections::HashMap<String, Arc<Document>> = cards.iter().map(|card| (card.id.clone(), card.document.clone())).collect();
    for card in &mut cards {
        let parent = card.parent.as_ref().and_then(|parent| texts.get(parent));
        card.anchor = card.anchor.take().zip(parent).and_then(|(anchor, parent)| {
            let range = bytes_from_utf16(&parent.text, anchor.range);
            (!range.is_empty()).then_some(Anchor { range })
        });
    }
    cards
}

pub fn bytes_from_utf16(text: &str, range: Range<usize>) -> Range<usize> {
    if text.is_ascii() {
        return range.start.min(text.len())..range.end.min(text.len());
    }
    let (mut units, mut start) = (0, text.len());
    for (at, c) in text.char_indices() {
        if units >= range.start && start == text.len() {
            start = at;
        }
        if units >= range.end {
            return start..at;
        }
        units += c.len_utf16();
    }
    start..text.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_in_a_file_count_utf16_units() {
        let text = "a👩b漢c";
        assert_eq!(&text[bytes_from_utf16(text, 3..5)], "b漢");
        assert_eq!(bytes_from_utf16(text, 5..99), 9..10);
        assert_eq!(bytes_from_utf16("abc", 1..99), 1..3);
    }
}
