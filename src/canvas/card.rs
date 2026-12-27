//! One card: a document at a place on the canvas.

use super::{Part, attached::ROW, camera::Rect, letters::ReadyLevels, pdf::Marks, pins::Pin};
use crate::{
    hole::{Hole, Node, assets},
    pdf::Source,
    settings::questions::asked,
    text::{
        figure::Sizes,
        layout::{Room, TextLayout, lay_out},
        markdown::{self, BODY, Block, Document, Face, Ink, Kind, Style, Weight},
    },
};
use gpui::WindowTextSystem;
use std::{
    collections::HashMap,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

/// The size of a document's text on the canvas.
pub const EM: f32 = 14.;
pub const HEAD: f32 = 35.;
/// The empty space around the text: left, right, and above and below.
pub const INSET: (f32, f32, f32) = (17., 13., 14.);
pub(super) const COLLAPSED: f32 = 36.;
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
    /// An agent has the question since then, and this is what it does.
    Agent { words: &'static str, since: Instant, is_away: bool },
    /// Why there is no answer. A button below it asks again.
    Unanswered(Arc<TextLayout>),
    /// What went wrong, in a box with a title and a button that asks again.
    Failed(Arc<TextLayout>),
}

const GAP: f32 = 12.;
pub const RETRY: f32 = 26.;
/// The space inside the box of a failure, the height of its title with the space below it, and the size of its button.
pub(super) const BOX: f32 = 13.;
pub(super) const BOX_TITLE: f32 = 21.;
pub(super) const BOX_RETRY: (f32, f32) = (60., 33.);

impl Tail {
    /// How much it adds to the height of the text.
    pub fn height(&self, is_empty: bool) -> f32 {
        match self {
            Tail::None => 0.,
            Tail::Writing(_) | Tail::Agent { .. } if is_empty => 122.,
            Tail::Writing(_) | Tail::Agent { .. } => GAP + 20.,
            Tail::Unanswered(reason) => reason.height + GAP + RETRY + self.above(is_empty),
            Tail::Failed(reason) => 2. * BOX + BOX_TITLE + reason.height + 10. + BOX_RETRY.1 + self.above(is_empty),
        }
    }

    /// When the text that still arrives began, and whether its caret moves.
    pub fn caret(&self) -> Option<(Instant, bool)> {
        match self {
            Tail::Writing(since) => Some((*since, true)),
            Tail::Agent { since, is_away, .. } => Some((*since, !is_away)),
            _ => None,
        }
    }

    /// The space between the text and what stands below it.
    pub fn above(&self, is_empty: bool) -> f32 {
        if is_empty { 0. } else { GAP }
    }

    /// The word that stops the answer or the button that asks again, from where the tail starts.
    pub fn button(&self, width: f32) -> Option<Rect> {
        match self {
            Tail::None | Tail::Agent { .. } => None,
            Tail::Writing(_) => Some(Rect { x: width - 40., y: 0., w: 40., h: 22. }),
            Tail::Unanswered(reason) => Some(Rect { x: 0., y: reason.height + GAP, w: 58., h: RETRY }),
            Tail::Failed(reason) => Some(Rect { x: BOX, y: BOX + BOX_TITLE + reason.height + 10., w: BOX_RETRY.0, h: BOX_RETRY.1 }),
        }
    }
}

pub struct Card {
    pub id: String,
    pub parent: Option<String>,
    pub document: Arc<Document>,
    pub layout: Arc<TextLayout>,
    pub title: Arc<TextLayout>,
    /// The question, which stands above the answer.
    pub question: Option<Arc<TextLayout>>,
    /// The files of the pictures below the question.
    pub attached: Vec<String>,
    pub tail: Tail,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// The tallest the card may be. A short document makes a shorter card.
    pub max_h: f32,
    pub text_scale: f64,
    pub is_root: bool,
    pub is_note: bool,
    pub is_docked: bool,
    pub is_collapsed: bool,
    pub is_pending: bool,
    pub is_followup: bool,
    pub anchor: Option<Anchor>,
    /// The places in the PDF of another card that this card was asked about.
    pub marks: Option<Marks>,
    /// Whether the card shows the pages of a PDF and not its text.
    pub is_pdf: bool,
    /// Whether a model writes the text of the PDF now.
    pub is_converting: bool,
    /// How far the text is scrolled down.
    pub scroll: f32,
    /// How far each code block or table is scrolled sideways.
    pub shifts: Vec<f32>,
    /// The sizes of the figures of the whole document, which all cards share.
    pub sizes: Sizes,
    /// The widths that the person gave to images.
    pub resized: HashMap<usize, f32>,
    /// The sizes at which the title, the text and the question can be shown without drawing new letters.
    pub ready: [ReadyLevels; 3],
    /// Whether the last frame showed letters and not bars.
    pub has_letters: bool,
    /// The window that shows the card while it is pinned. The card itself then only marks its place on the canvas.
    pub pin: Option<Box<Pin>>,
    /// Whether this is such a window.
    pub is_window: bool,
    /// How far from its place the card started to slide there, and when.
    pub slide: Option<(f32, f32, Instant)>,
    /// When the card appeared, if it is new.
    pub entered_at: Option<Instant>,
}

/// Words of the app itself, in one paragraph.
pub fn plain(document: Document, em: f32, width: f32, system: &WindowTextSystem) -> TextLayout {
    let block = Block { range: 0..document.text.len(), figures: 0..0, kind: Kind::Text, above: 0., left: 0., line: 1.55, marker: None, is_upper: false };
    lay_out(Arc::new(Document { blocks: vec![block], ..document }), Room::plain(width, em), system)
}

fn in_style(text: String, style: Style) -> Document {
    let runs = if text.is_empty() { vec![] } else { vec![(0..text.len(), style)] };
    Document { text, runs, ..Default::default() }
}

/// The pictures the question was asked with.
pub fn attached(node: &Node) -> Vec<String> {
    if node.is_note() {
        return vec![];
    }
    let mut names = assets::attachments(&node.origin["attachment_assets"]);
    // Older versions of the original saved a picture of the place in a PDF that a question was about.
    names.extend(node.origin["crop_asset"].as_str().filter(|name| assets::is_image(name)).map(str::to_string));
    names
}

/// What stands for the question when there are only pictures.
pub fn words_for_pictures(node: &Node) -> Option<&'static str> {
    let has_pasted = !assets::attachments(&node.origin["attachment_assets"]).is_empty();
    (!attached(node).is_empty()).then_some(if has_pasted { "Pasted image" } else { "Selected PDF region" })
}

fn question_layout(node: &Node, width: f32, system: &WindowTextSystem) -> Option<Arc<TextLayout>> {
    let question = match asked(node).filter(|_| !node.is_note()) {
        Some(question) => format!("“{question}”"),
        None => words_for_pictures(node)?.to_string(),
    };
    Some(Arc::new(plain(in_style(question, Style { italic: true, ink: Ink::Dim, ..BODY }), 12., width - 11., system)))
}

pub fn title_layout(title: &str, width: f32, system: &WindowTextSystem) -> Arc<TextLayout> {
    let style = Style { face: Face::Ui, size: 1., weight: Weight::Semibold, ink: Ink::Heading, tracking: 0.01, ..BODY };
    let line = |text: String| plain(in_style(text, style), 11.5, 1e6, system);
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
        // A PDF shows its pages. Its text is for the questions about it.
        let is_pdf = Source::shown(node).is_some();
        let document = if is_pdf { Arc::default() } else { Arc::new(markdown::parse_node(node)) };
        let mut card = Card::sized(node, document, (w, max_h), node.font_scale, system);
        (card.is_root, card.is_pdf) = (is_root, is_pdf);
        card.set_title(&node.title, system);
        card.pin = Pin::read(node, &card, system).map(Box::new);
        card
    }

    pub fn sized(node: &Node, document: Arc<Document>, (w, max_h): (f32, f32), text_scale: f64, system: &WindowTextSystem) -> Card {
        let layout = Arc::new(lay_out(document.clone(), Room::plain(text_width(w), em_for(EM, text_scale)), system));
        Card {
            id: node.id.clone(),
            parent: node.parent_id.clone(),
            title: Arc::default(),
            question: question_layout(node, text_width(w), system),
            attached: attached(node),
            tail: if node.is_pending { unanswered("This question has no answer yet.", w, system) } else { Tail::None },
            shifts: vec![0.; layout.wides.len()],
            sizes: Sizes::default(),
            resized: HashMap::new(),
            x: node.position.0 as f32,
            y: node.position.1 as f32,
            w,
            max_h,
            text_scale,
            is_root: false,
            is_note: node.is_note(),
            is_docked: node.is_docked(),
            is_collapsed: node.collapsed,
            is_pending: node.is_pending,
            is_followup: node.is_followup(),
            anchor: None,
            marks: Marks::read(&node.origin["anchor"]["pdf"]),
            is_pdf: false,
            is_converting: false,
            scroll: 0.,
            ready: Default::default(),
            has_letters: false,
            pin: None,
            is_window: false,
            slide: None,
            entered_at: None,
            document,
            layout,
        }
    }

    pub fn set_title(&mut self, title: &str, system: &WindowTextSystem) {
        let width = self.w - self.title_left() - self.buttons().last().map_or(0., |(.., from_right)| from_right + 11.);
        (self.title, self.ready[0]) = (title_layout(title, width, system), ReadyLevels::default());
    }

    /// Where the title starts. The first document has a rabbit before it, and a window its pin.
    pub fn title_left(&self) -> f32 {
        13. + if self.is_root { 21. } else { 0. } + if self.is_window { 23. } else { 0. }
    }

    /// The buttons in the head from right to left: what each does, its icon and where it starts, counted from the right edge.
    pub fn buttons(&self) -> impl Iterator<Item = (Part, &'static str, f32)> + use<> {
        let locate = self.is_window.then_some((Part::Locate, "locate"));
        let fold = (Part::Fold, if self.is_collapsed { "restore" } else { "collapse" });
        // A line stands between the menu and the others.
        let others = locate.into_iter().chain([(Part::Open, "expand"), fold]).enumerate().map(|(at, (part, icon))| (part, icon, 62. + 24. * at as f32));
        std::iter::once((Part::Menu, "more", 31.)).chain(others)
    }

    /// The part of the card at a point of the canvas, if the point is on the card.
    pub fn part_at(&self, x: f32, y: f32, has_buttons: bool) -> Option<Part> {
        let frame = self.frame();
        if !frame.contains(x, y) {
            return None;
        }
        let (left, from_right) = (x - frame.x, frame.right() - x);
        let is_head = y < frame.y + HEAD || self.is_collapsed;
        Some(if !has_buttons {
            if is_head { Part::Head } else { Part::Body }
        } else if is_head {
            let button = self.buttons().find(|(.., start)| from_right <= *start && from_right > start - 24.);
            button.map_or(if self.is_window && (11.0..31.).contains(&left) { Part::Unpin } else { Part::Head }, |(part, ..)| part)
        } else if from_right < 16. && frame.bottom() - y < 16. {
            Part::Corner
        } else if self.tail_button().is_some_and(|button| button.contains(x, y)) {
            Part::Tail
        } else {
            Part::Body
        })
    }

    /// The card as the person reads it: in its window while it is pinned.
    pub fn live(&self) -> &Card {
        self.pin.as_ref().map_or(self, |pin| &pin.card)
    }

    pub fn live_mut(&mut self) -> &mut Card {
        if self.pin.is_some() { &mut self.pin.as_mut().expect("it is pinned").card } else { self }
    }

    /// Shows an empty text that a model or an agent will write, instead of the pages of a PDF.
    pub fn show_converting(&mut self) {
        (self.is_pdf, self.is_converting) = (false, true);
        self.set_text(Arc::default(), Arc::default());
        self.tail = Tail::Agent { words: "Creating text version", since: Instant::now(), is_away: false };
    }

    /// Changes the card and its window in the same way.
    pub fn change(&mut self, change: impl Fn(&mut Card)) {
        change(self);
        if let Some(pin) = &mut self.pin {
            change(&mut pin.card);
        }
    }

    /// Lets the card use the sizes of figures that the canvas knows.
    pub fn share_sizes(&mut self, sizes: &Sizes) {
        self.change(|card| card.sizes = sizes.clone());
    }

    /// The space for the text.
    pub fn room(&self) -> Room<'_> {
        Room { width: text_width(self.w), em: em_for(EM, self.text_scale), sizes: Some(&self.sizes), resized: Some(&self.resized) }
    }

    /// Replaces the text. The line at the top of a card that is scrolled down stays there, whatever changed above it.
    pub fn set_text(&mut self, document: Arc<Document>, layout: Arc<TextLayout>) {
        let above = self.above() + INSET.2;
        if self.scroll > above && !self.layout.lines.is_empty() && !layout.lines.is_empty() {
            self.scroll = above + layout.height_of(self.layout.place_at(self.scroll - above));
        }
        if layout.wides.len() != self.shifts.len() {
            self.shifts.resize(layout.wides.len(), 0.);
        }
        (self.document, self.layout, self.ready[1]) = (document, layout, ReadyLevels::default());
        self.scroll_by(0.);
    }

    /// Shows another document in the same card.
    pub fn set_document(&mut self, document: Arc<Document>, system: &WindowTextSystem) {
        let layout = lay_out(document.clone(), self.room(), system);
        self.set_text(document, Arc::new(layout));
    }

    /// The part of the tail that can be clicked, on the canvas.
    pub fn tail_button(&self) -> Option<Rect> {
        let (x, y) = self.tail_origin();
        self.tail.button(text_width(self.w)).map(|button| Rect { x: x + button.x, y: y + button.y, ..button })
    }

    pub fn tail_origin(&self) -> (f32, f32) {
        let (x, y) = self.text_origin();
        (x, y + self.layout.height + self.tail.above(self.is_empty()))
    }

    /// Gives the card another size and lays out everything in it again.
    pub fn resize(&mut self, node: &Node, w: f32, max_h: f32, system: &WindowTextSystem) {
        self.max_h = max_h;
        if self.w != w {
            self.w = w;
            self.set_title(&node.title, system);
            (self.question, self.ready[2]) = (question_layout(node, text_width(w), system), ReadyLevels::default());
            let layout = lay_out(self.document.clone(), self.room(), system);
            self.set_text(self.document.clone(), Arc::new(layout));
        }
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
        if self.is_root || self.is_window || self.is_pdf || (self.is_note && self.parent.is_none()) {
            return self.max_h;
        }
        (HEAD + self.bar() + 1. + self.content_height() + 2. * INSET.2).min(self.max_h)
    }

    /// The height of the question above the text.
    fn above(&self) -> f32 {
        self.question.as_ref().map_or(0., |question| question.height + GAP) + if self.attached.is_empty() { 0. } else { ROW }
    }

    pub fn is_empty(&self) -> bool {
        self.document.text.is_empty()
    }

    /// Whether the card is about a passage or a place on a page, and not about the whole document.
    pub fn is_about_a_part(&self) -> bool {
        self.anchor.is_some() || self.marks.is_some()
    }

    fn content_height(&self) -> f32 {
        self.above()
            + self.layout.height
            + self.tail.height(self.is_empty())
    }


    /// The height of the bar above the pages of a PDF.
    pub fn bar(&self) -> f32 {
        if self.is_pdf || self.is_converting { 35. } else { 0. }
    }

    /// Whether nothing can be asked about it yet.
    pub fn is_busy(&self) -> bool {
        self.is_pending || self.is_converting
    }

    /// The part of the card that shows its text, on the canvas.
    pub fn body(&self) -> Rect {
        let frame = self.frame();
        let top = HEAD + self.bar();
        Rect { x: frame.x + 1., y: frame.y + top, w: frame.w - 2., h: (frame.h - top - 1.).max(0.) }
    }

    /// The most the text can scroll down.
    pub fn overflow(&self) -> f32 {
        if self.is_collapsed || self.is_pdf { 0. } else { (self.content_height() + 2. * INSET.2 - self.body().h).max(0.) }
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
        (self.x + INSET.0, self.y + HEAD + self.bar() + INSET.2 - self.scroll + self.above())
    }

    /// The middle of a stretch of text on the canvas, kept inside the visible part of the card.
    pub fn mark(&self, range: &Range<usize>) -> Option<(f32, f32)> {
        if self.is_collapsed || range.end > self.document.text.len() {
            return None;
        }
        let (left, top) = self.text_origin();
        let (x, y, w, h) = self.layout.area(range)?;
        let (x, y) = Rect { x: left + x, y: top + y, w, h }.center();
        let body = self.body();
        Some((x.clamp(body.x + 10., (body.right() - 10.).max(body.x + 10.)), y.clamp(body.y + 10., (body.bottom() - 10.).max(body.y + 10.))))
    }
}

pub fn unanswered(reason: &str, card_width: f32, system: &WindowTextSystem) -> Tail {
    Tail::Unanswered(Arc::new(plain(in_style(reason.to_string(), Style { face: Face::Ui, ink: Ink::Dim, ..BODY }), 12., text_width(card_width), system)))
}

pub fn failed(reason: &str, card_width: f32, system: &WindowTextSystem) -> Tail {
    Tail::Failed(Arc::new(plain(in_style(reason.to_string(), Style { face: Face::Ui, ..BODY }), 13., text_width(card_width) - 2. * BOX, system)))
}

/// The person's own reading size, which applies to every document. Every thread that lays out text needs it.
static READING_SCALE: AtomicU32 = AtomicU32::new(100);

pub fn reading_scale() -> f32 {
    READING_SCALE.load(Ordering::Relaxed) as f32 / 100.
}

pub fn set_reading_scale(scale: f32) {
    READING_SCALE.store((scale * 100.).round() as u32, Ordering::Relaxed);
}

/// The size of a text whose usual size is `base`, in whole pixels as in the original.
pub fn em_for(base: f32, text_scale: f64) -> f32 {
    (f64::from(base) * f64::from(reading_scale()) * text_scale).round() as f32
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
        let scroll = hole.view_state["cards"][&card.id].as_f64().unwrap_or(0.) as f32;
        card.live_mut().scroll_by(scroll);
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
