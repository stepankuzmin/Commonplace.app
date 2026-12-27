//! One card: a document at a place on the canvas.

use super::{camera::Rect, letters::ReadyLevels};
use crate::{
    hole::{Hole, Node},
    text::{
        layout::{TextLayout, lay_out},
        markdown::{self, BODY, Block, Document, Face, Ink, Kind, Style, Weight},
    },
};
use gpui::WindowTextSystem;
use std::{collections::HashMap, ops::Range, sync::Arc, time::Instant};

/// The size of a document's text on the canvas.
pub const EM: f32 = 14.;
pub const HEAD: f32 = 35.;
/// The empty space around the text: left, right, and above and below.
pub const INSET: (f32, f32, f32) = (17., 13., 14.);
const COLLAPSED: f32 = 36.;
pub const ROOT_SIZE: (f32, f32) = (480., 580.);
pub const CHILD_SIZE: (f32, f32) = (420., 460.);

/// The text in another card that a card was asked about.
#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    pub range: Range<usize>,
}

/// What a card shows below its text while it has no complete answer.
#[derive(Clone, Debug, Default)]
pub enum Tail {
    #[default]
    None,
    /// The answer is arriving since then.
    Writing(Instant),
    /// Why there is no answer. A button below it asks again.
    Unanswered(Arc<TextLayout>),
}

/// The heights of what stands below the text.
pub const WAITING: f32 = 122.;
const STATUS: f32 = 32.;
pub const RETRY: f32 = 26.;
const GAP: f32 = 12.;

pub struct Card {
    pub id: String,
    pub parent: Option<String>,
    pub document: Arc<Document>,
    pub layout: Arc<TextLayout>,
    pub title: Arc<TextLayout>,
    /// The question, which stands above the answer.
    pub question: Option<Arc<TextLayout>>,
    pub tail: Tail,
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
    /// The sizes at which the title, the text and the question can be shown without drawing new letters.
    pub ready: [ReadyLevels; 3],
    /// Whether the last frame showed letters and not bars.
    pub has_letters: bool,
}

/// Words of the app itself, in one style.
fn plain(text: String, style: Style, em: f32, width: f32, system: &WindowTextSystem) -> TextLayout {
    let range = 0..text.len();
    let block = Block { range: range.clone(), kind: Kind::Text, above: 0., left: 0., line: 1.55, marker: None, is_upper: false };
    let runs = if text.is_empty() { vec![] } else { vec![(range, style)] };
    lay_out(Arc::new(Document { text, runs, blocks: vec![block], ..Default::default() }), width, em, system)
}

fn question_layout(node: &Node, width: f32, system: &WindowTextSystem) -> Option<Arc<TextLayout>> {
    let question = node.question().filter(|_| !node.is_note())?;
    Some(Arc::new(plain(format!("“{question}”"), Style { italic: true, ink: Ink::Dim, ..BODY }, 12., width - 11., system)))
}

pub fn title_layout(title: &str, width: f32, system: &WindowTextSystem) -> Arc<TextLayout> {
    let style = Style { face: Face::Ui, size: 1., weight: Weight::Semibold, ink: Ink::Heading, tracking: 0.01, ..BODY };
    let line = |text: String| plain(text, style, 11.5, 1e6, system);
    let text = title.replace(['\n', '\r'], " ");
    let whole = line(text.clone());
    if whole.lines[0].width <= width {
        return Arc::new(whole);
    }
    let end = whole.index_at(width - 12., 0., &[]);
    Arc::new(line(format!("{}…", text[..end].trim_end())))
}

impl Card {
    /// Lays out a document. It is slow, so many cards are made on background threads.
    pub fn new(node: &Node, is_root: bool, system: &WindowTextSystem) -> Card {
        let (default_w, default_h) = if is_root { ROOT_SIZE } else { CHILD_SIZE };
        let (w, max_h) = node.size.map_or((default_w, default_h), |(w, h)| (w as f32, h as f32));
        let document = Arc::new(markdown::parse(&node.markdown));
        let text_scale = node.font_scale as f32;
        let layout = Arc::new(lay_out(document.clone(), text_width(w), EM * text_scale, system));
        Card {
            id: node.id.clone(),
            parent: node.parent_id.clone(),
            title: title_layout(&node.title, w - 26., system),
            question: question_layout(node, text_width(w), system),
            tail: if node.is_pending { unanswered("This question has no answer yet.", w, system) } else { Tail::None },
            shifts: vec![0.; layout.wides.len()],
            x: node.position.0 as f32,
            y: node.position.1 as f32,
            w,
            max_h,
            text_scale,
            is_root,
            is_note: node.is_note(),
            is_docked: node.is_docked(),
            is_collapsed: node.collapsed,
            is_pending: node.is_pending,
            is_followup: node.is_followup(),
            anchor: None,
            scroll: 0.,
            ready: Default::default(),
            has_letters: false,
            document,
            layout,
        }
    }

    pub fn set_title(&mut self, title: &str, system: &WindowTextSystem) {
        (self.title, self.ready[0]) = (title_layout(title, self.w - 26., system), ReadyLevels::default());
    }

    /// Replaces the text. A card that is scrolled down stays where it is, if it is still long enough.
    pub fn set_text(&mut self, document: Arc<Document>, layout: Arc<TextLayout>) {
        if layout.wides.len() != self.shifts.len() {
            self.shifts.resize(layout.wides.len(), 0.);
        }
        (self.document, self.layout, self.ready[1]) = (document, layout, ReadyLevels::default());
        self.scroll_by(0.);
    }

    /// Finds the highlighted text in the parent. Positions in a saved document count UTF-16 units, and here they count bytes.
    pub fn find_anchor(&mut self, node: &Node, parent: Option<&Document>) {
        let offset = |name: &str| node.origin["anchor"][name].as_f64().map(|n| n as usize);
        let range = offset("offset_start").zip(offset("offset_end")).zip(parent).map(|((start, end), parent)| bytes_from_utf16(&parent.text, start..end));
        self.anchor = range.filter(|range| !range.is_empty()).map(|range| Anchor { range });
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
        (HEAD + 1. + self.content_height() + 2. * INSET.2).min(self.max_h)
    }

    /// The height of the question above the text.
    fn above(&self) -> f32 {
        self.question.as_ref().map_or(0., |question| question.height + GAP)
    }

    pub fn is_empty(&self) -> bool {
        self.document.text.is_empty()
    }

    fn content_height(&self) -> f32 {
        self.above()
            + self.layout.height
            + match &self.tail {
                Tail::None => 0.,
                Tail::Writing(_) if self.is_empty() => WAITING,
                Tail::Writing(_) => STATUS,
                Tail::Unanswered(reason) => reason.height + GAP + RETRY + if self.is_empty() { 0. } else { GAP },
            }
    }

    /// Where the part below the text starts on the canvas.
    pub fn tail_origin(&self) -> (f32, f32) {
        let (x, y) = self.text_origin();
        (x, y + self.layout.height + if self.is_empty() { 0. } else { GAP })
    }

    /// The button that asks again.
    pub fn retry(&self) -> Option<Rect> {
        let Tail::Unanswered(reason) = &self.tail else { return None };
        let (x, y) = self.tail_origin();
        Some(Rect { x, y: y + reason.height + GAP, w: 58., h: RETRY })
    }

    /// The word that stops the answer.
    pub fn stop(&self) -> Option<Rect> {
        let Tail::Writing(_) = self.tail else { return None };
        let (_, y) = self.tail_origin();
        Some(Rect { x: self.x + self.w - INSET.1 - 40., y, w: 40., h: 22. })
    }

    /// The part of the card that shows its text, on the canvas.
    pub fn body(&self) -> Rect {
        let frame = self.frame();
        Rect { x: frame.x + 1., y: frame.y + HEAD, w: frame.w - 2., h: (frame.h - HEAD - 1.).max(0.) }
    }

    /// The most the text can scroll down.
    pub fn overflow(&self) -> f32 {
        if self.is_collapsed { 0. } else { (self.content_height() + 2. * INSET.2 - self.body().h).max(0.) }
    }

    pub fn scroll_by(&mut self, by: f32) -> bool {
        let before = self.scroll;
        self.scroll = (self.scroll + by).clamp(0., self.overflow());
        self.scroll != before
    }

    /// Where the question starts on the canvas, after its bar.
    pub fn question_origin(&self) -> (f32, f32) {
        let (x, y) = self.text_origin();
        (x + 11., y - self.above())
    }

    /// Where the text starts on the canvas.
    pub fn text_origin(&self) -> (f32, f32) {
        (self.x + INSET.0, self.y + HEAD + INSET.2 - self.scroll + self.above())
    }

    /// The space that a stretch of text takes up on the canvas.
    pub fn passage(&self, range: &Range<usize>) -> Option<Rect> {
        let (first, last) = (self.layout.line_of(range.start)?, self.layout.line_of(range.end.saturating_sub(1).max(range.start))?);
        let (x, y) = self.text_origin();
        let (left, right) = if first.range == last.range {
            (first.x + self.layout.offset(first, range.start), first.x + self.layout.offset(first, range.end))
        } else {
            (first.column.start, first.column.end)
        };
        Some(Rect { x: x + left, y: y + first.y, w: right - left, h: last.y + last.height - first.y })
    }

    /// The middle of a stretch of text on the canvas, kept inside the visible part of the card.
    pub fn mark(&self, range: &Range<usize>) -> Option<(f32, f32)> {
        if self.is_collapsed || range.end > self.document.text.len() {
            return None;
        }
        let (x, y) = self.passage(range)?.center();
        let body = self.body();
        Some((x.clamp(body.x + 10., (body.right() - 10.).max(body.x + 10.)), y.clamp(body.y + 10., (body.bottom() - 10.).max(body.y + 10.))))
    }
}

pub fn unanswered(reason: &str, card_width: f32, system: &WindowTextSystem) -> Tail {
    Tail::Unanswered(Arc::new(plain(reason.to_string(), Style { face: Face::Ui, ink: Ink::Dim, ..BODY }, 12., text_width(card_width), system)))
}

pub fn text_width(card_width: f32) -> f32 {
    card_width - INSET.0 - INSET.1
}

/// Makes the cards of a Rabbithole on every core.
pub fn read_cards(hole: &Hole, text_system: &Arc<gpui::TextSystem>) -> Vec<Card> {
    let nodes: Vec<&Node> = hole.nodes.values().map(|node| &**node).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(nodes.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut cards: Vec<(usize, Card)> = std::thread::scope(|scope| {
        let work = || {
            let system = WindowTextSystem::new(text_system.clone());
            let mut done = vec![];
            while let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                && let Some(node) = nodes.get(index)
            {
                done.push((index, Card::new(node, node.id == hole.root_id, &system)));
            }
            done
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("making a card does not panic")).collect()
    });
    cards.sort_by_key(|(index, _)| *index);
    let mut cards: Vec<Card> = cards.into_iter().map(|(_, card)| card).collect();
    let texts: HashMap<String, Arc<Document>> = cards.iter().map(|card| (card.id.clone(), card.document.clone())).collect();
    for (card, node) in cards.iter_mut().zip(&nodes) {
        card.find_anchor(node, node.parent_id.as_ref().and_then(|parent| texts.get(parent)).map(|text| &**text));
        card.scroll_by(hole.view_state["cards"][&card.id].as_f64().unwrap_or(0.) as f32);
    }
    cards
}

/// Counts a place in the text in UTF-16 units, as files do.
pub fn utf16_from_bytes(text: &str, at: usize) -> usize {
    text[..at].encode_utf16().count()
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
        assert_eq!((utf16_from_bytes(text, 5), utf16_from_bytes(text, 9)), (3, 5));
    }
}
