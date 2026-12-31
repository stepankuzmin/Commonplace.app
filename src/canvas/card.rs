//! One card: a document at a place in the canvas view.

use super::{Part, attached::ROW, camera::Rect, pdf::Marks, pins::Pin};
use crate::{
    book::{Canvas, Document, assets, loads::Loads, versions::{Asking, State}},
    pdf::Source,
    composer::QUESTION,
    settings::{self, questions::asked},
    store::Store,
    text::{
        figure::Sizes,
        layout::{Room, TextLayout, lay_out},
        markdown::{self, BODY, PLAIN_LINE, Block, ParsedText, Face, Ink, Kind, Style, Weight},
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

/// The size of a document's text in the canvas view.
pub const EM: f32 = 14.;
pub const HEAD: f32 = 35.;
/// How round the corners of a card are.
pub(super) const RADIUS: f32 = 10.;
/// The empty space around the text: left, right, and above and below.
pub const INSET: (f32, f32, f32) = (17., 13., 14.);
pub(super) use crate::book::layout::FOLDED as COLLAPSED;
/// The height of the buttons at the lower edge while something on the card is changed.
pub(super) const FOOT: f32 = 40.;
/// How far the words of a question stand from the start of its bar.
pub(super) const BAR: f32 = 11.;
/// How far the edge of each other version stands out.
pub(super) const EDGE: f32 = 7.;
pub use crate::book::{CHILD_SIZE, ROOT_SIZE};
pub use crate::text::layout::{ChosenFont, READING_FONT, WRITING_FONT, font_names};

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
    /// The answer is on its way since then, and waits for something that the person decides.
    Waiting(Instant),
    /// An agent has the question since then, and this is what it does.
    Agent { words: &'static str, since: Instant, is_away: bool },
    /// Why there is no answer. A button below it asks again.
    Unanswered(Arc<TextLayout>),
    /// Why it is not clear what the question is about. A button below it lets the person select the passage again.
    Lost(Arc<TextLayout>),
    /// What went wrong, in a box with a title and a button that asks again. The button does nothing after a key was refused.
    Failed { reason: Arc<TextLayout>, can_retry: bool },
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
            Tail::Writing(_) | Tail::Waiting(_) | Tail::Agent { .. } if is_empty => 122.,
            Tail::Writing(_) | Tail::Waiting(_) | Tail::Agent { .. } => GAP + 20.,
            Tail::Unanswered(reason) | Tail::Lost(reason) => reason.height + GAP + RETRY + self.above(is_empty),
            Tail::Failed { reason, .. } => 2. * BOX + BOX_TITLE + reason.height + 10. + BOX_RETRY.1 + self.above(is_empty),
        }
    }

    /// Lays out the reason again, for a card of another width.
    pub fn fit(&mut self, card_width: f32, system: &WindowTextSystem) {
        let (Tail::Unanswered(reason) | Tail::Lost(reason) | Tail::Failed { reason, .. }) = self else { return };
        let text = reason.parsed.text.clone();
        *self = match self {
            Tail::Failed { can_retry, .. } => failed(&text, *can_retry, card_width, system),
            Tail::Lost(_) => Tail::Lost(plain_reason(&text, card_width, system)),
            _ => unanswered(&text, card_width, system),
        };
    }

    /// When the text that still arrives began, and whether its caret moves.
    pub fn caret(&self) -> Option<(Instant, bool)> {
        match self {
            Tail::Writing(since) => Some((*since, true)),
            Tail::Waiting(since) => Some((*since, false)),
            Tail::Agent { since, is_away, .. } => Some((*since, !is_away)),
            _ => None,
        }
    }

    /// The space between the text and what stands below it.
    pub fn above(&self, is_empty: bool) -> f32 {
        if is_empty { 0. } else { GAP }
    }

    /// The button that asks again, from where the tail starts.
    pub fn button(&self) -> Option<Rect> {
        match self {
            Tail::None | Tail::Agent { .. } | Tail::Writing(_) | Tail::Waiting(_) => None,
            Tail::Unanswered(reason) => Some(Rect { x: 0., y: reason.height + GAP, w: 58., h: RETRY }),
            Tail::Lost(reason) => Some(Rect { x: 0., y: reason.height + GAP, w: 96., h: RETRY }),
            Tail::Failed { reason, can_retry } => can_retry.then(|| retry_place(reason)),
        }
    }

    /// What the button says.
    pub fn action(&self) -> &'static str {
        if matches!(self, Tail::Lost(_)) { "Select again" } else { "Retry" }
    }
}

/// Where the button of a failure is, from where the tail starts.
pub(super) fn retry_place(reason: &TextLayout) -> Rect {
    Rect { x: BOX, y: BOX + BOX_TITLE + reason.height + 10., w: BOX_RETRY.0, h: BOX_RETRY.1 }
}

pub struct Card {
    pub id: String,
    pub parent: Option<String>,
    pub parsed: Arc<ParsedText>,
    pub layout: Arc<TextLayout>,
    pub title: Arc<TextLayout>,
    /// The question, which stands above the answer.
    pub question: Option<Arc<TextLayout>>,
    /// How tall the question is while a person changes it on the card. Then buttons stand at the lower edge.
    pub writing: Option<f32>,
    /// The files of the pictures below the question.
    pub attached: Vec<String>,
    pub tail: Tail,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    /// The tallest the card may be. A short document makes a shorter card, if its height is not fixed.
    pub max_h: f32,
    /// Whether the person chose the height, so that the text does not change it.
    pub is_fixed: bool,
    pub text_scale: f64,
    pub is_root: bool,
    pub title_mark: Option<(&'static str, String)>,
    pub is_note: bool,
    pub is_docked: bool,
    pub is_collapsed: bool,
    pub is_pending: bool,
    /// How far it is while it is asked again.
    pub asking: Option<Asking>,
    /// How many versions of the question there are.
    pub versions: usize,
    pub is_followup: bool,
    pub anchor: Option<Anchor>,
    /// The places in the PDF of another card that this card was asked about.
    pub marks: Option<Marks>,
    /// Whether the card shows the pages of a PDF and not its text.
    pub is_pdf: bool,
    /// Whether a model writes the text of the PDF now.
    pub is_transcribing: bool,
    /// How far the text is scrolled down.
    pub scroll: f32,
    /// How far each code block or table is scrolled sideways.
    pub shifts: Vec<f32>,
    /// The sizes of the figures of the whole document, which all cards share.
    pub sizes: Sizes,
    /// The widths that the person gave to images.
    pub resized: HashMap<usize, f32>,
    /// Whether the last frame showed letters and not bars.
    pub has_letters: bool,
    /// The window that shows the card while it is pinned. The card itself then only marks its place in the canvas view.
    pub pin: Option<Box<Pin>>,
    /// Whether this is such a window.
    pub is_window: bool,
    /// How tall it was when the cards below it got their places. None until then.
    pub settled: Option<f32>,
    /// The document as the canvas had it when it opened, for a card whose pictures or formulas come later. They add nothing that the person has not seen.
    pub opened_with: Option<Arc<Document>>,
    /// How far from its place the card started to slide there, and when.
    pub slide: Option<(f32, f32, Instant)>,
    /// When the card appeared, if it is new.
    pub entered_at: Option<Instant>,
}

/// Words of the app itself, in one paragraph.
pub fn plain(parsed: ParsedText, em: f32, width: f32, system: &WindowTextSystem) -> TextLayout {
    let block = Block { range: 0..parsed.text.len(), figures: 0..0, kind: Kind::Text, above: 0., left: 0., line: PLAIN_LINE, marker: None, is_upper: false };
    lay_out(Arc::new(ParsedText { blocks: vec![block], ..parsed }), Room::plain(width, em), system)
}

fn in_style(text: String, style: Style) -> ParsedText {
    let runs = if text.is_empty() { vec![] } else { vec![(0..text.len(), style)] };
    ParsedText { text, runs, ..Default::default() }
}

/// The pictures the question was asked with.
pub fn attached(document: &Document) -> Vec<String> {
    if document.is_note() {
        return vec![];
    }
    assets::attachments(&document.origin["attachment_assets"])
}

/// What stands for the question when there are only pictures.
pub fn words_for_pictures(document: &Document) -> Option<&'static str> {
    (!attached(document).is_empty()).then_some("Pasted image")
}

/// The question above an answer whose letters are `em` large. It is laid out in the same width.
pub(super) fn question_layout(document: &Document, width: f32, em: f32, system: &WindowTextSystem) -> Option<Arc<TextLayout>> {
    let question = match asked(document).filter(|_| !document.is_note()) {
        Some(question) => format!("“{question}”"),
        None => words_for_pictures(document)?.to_string(),
    };
    Some(Arc::new(plain(in_style(question, Style { italic: true, ink: Ink::Dim, ..BODY }), QUESTION * em / EM, width - BAR, system)))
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
    pub fn new(canvas: &Canvas, document: &Document, loads: &Loads, system: &WindowTextSystem) -> Card {
        let is_root = document.id == canvas.root_id;
        let (default_w, default_h) = if is_root { ROOT_SIZE } else { CHILD_SIZE };
        let (w, max_h) = document.size.map_or((default_w, default_h), |(w, h)| (w as f32, h as f32));
        // A PDF shows its pages. Its text is for the questions about it.
        let is_pdf = Source::shown(document).is_some();
        let parsed = if is_pdf { Arc::default() } else { Arc::new(markdown::parse_document(document, loads)) };
        let mut card = Card::sized(document, parsed, (w, max_h), document.font_scale, system);
        (card.is_root, card.is_pdf) = (is_root, is_pdf);
        if canvas.asking(&document.id).is_some() {
            card.show_asking(canvas.asking(&document.id), system);
        }
        let source = document.extension("answer");
        if let Some(choice) = crate::settings::CHOICES.into_iter().find(|choice| source["provider"] == choice.key())
            && let Some(model) = source["model"].as_str().filter(|name| !name.is_empty())
        {
            card.title_mark = Some((choice.key(), model.to_owned()));
        } else if is_root {
            card.title_mark = Some(("mark", "Where this canvas begins".into()));
        }
        card.set_title(&document.title, system);
        card.pin = Pin::read(document, &card, system).map(Box::new);
        card
    }

    pub fn sized(document: &Document, parsed: Arc<ParsedText>, (w, max_h): (f32, f32), text_scale: f64, system: &WindowTextSystem) -> Card {
        let layout = Arc::new(lay_out(parsed.clone(), Room::plain(text_width(w), em_for(EM, text_scale)), system));
        Card {
            id: document.id.clone(),
            parent: document.parent_id.clone(),
            title: Arc::default(),
            question: question_layout(document, text_width(w), em_for(EM, text_scale), system),
            writing: None,
            attached: attached(document),
            tail: if document.is_pending { unanswered("This question has no answer yet.", w, system) } else { Tail::None },
            shifts: vec![0.; layout.wides.len()],
            sizes: Sizes::default(),
            resized: HashMap::new(),
            x: document.position.0 as f32,
            y: document.position.1 as f32,
            w,
            max_h,
            is_fixed: document.has_fixed_height(),
            text_scale,
            is_root: false,
            title_mark: None,
            is_note: document.is_note(),
            is_docked: document.is_docked(),
            is_collapsed: document.collapsed,
            is_pending: document.is_pending,
            asking: None,
            versions: document.history.count(),
            is_followup: document.is_followup(),
            anchor: None,
            marks: Marks::read(&document.origin["anchor"]["pdf"]),
            is_pdf: false,
            is_transcribing: false,
            scroll: 0.,
            has_letters: false,
            pin: None,
            is_window: false,
            settled: None,
            opened_with: None,
            slide: None,
            entered_at: None,
            parsed,
            layout,
        }
    }

    /// Says below the answer what happens with the question. The answer from before stays until there is a new one.
    pub fn show_asking(&mut self, asking: Option<Asking>, system: &WindowTextSystem) {
        self.asking = asking;
        self.tail = match asking.map(|asking| asking.state) {
            Some(State::Queued) => Tail::Agent { words: "Waiting for the answer above", since: Instant::now(), is_away: true },
            Some(State::Lost) => Tail::Lost(plain_reason("The passage is missing or appears more than once in the new answer.", self.w, system)),
            Some(State::Failed) => unanswered("No new answer. Showing the previous one.", self.w, system),
            _ if self.is_pending => unanswered("This question has no answer yet.", self.w, system),
            _ => Tail::None,
        };
    }

    pub fn set_title(&mut self, title: &str, system: &WindowTextSystem) {
        let width = self.w - self.title_left() - self.buttons().last().map_or(0., |(.., from_right)| from_right + 11.);
        self.title = title_layout(title, width, system);
    }

    /// Where the title starts. Leave room for the icon and the pin.
    pub fn title_left(&self) -> f32 {
        13. + if self.title_mark.is_some() { 21. } else { 0. } + if self.is_window { 23. } else { 0. }
    }

    /// Whether its answer is written now, or waits to be written again.
    pub fn can_stop(&self) -> bool {
        self.asking.is_some_and(|asking| asking.state != State::Failed) || self.is_pending && matches!(self.tail, Tail::Writing(_) | Tail::Waiting(_))
    }

    /// The buttons in the head from right to left: what each does, its icon and where it starts, counted from the right edge.
    pub fn buttons(&self) -> impl Iterator<Item = (Part, &'static str, f32)> + use<> {
        let stop = self.can_stop().then_some((Part::Stop, "stop"));
        let locate = self.is_window.then_some((Part::Locate, "locate"));
        let fold = (Part::Collapse, if self.is_collapsed { "restore" } else { "collapse" });
        // A line stands between the menu and the others.
        let others = locate.into_iter().chain([(Part::Open, "expand"), fold]).chain(stop).enumerate().map(|(at, (part, icon))| (part, icon, 62. + 24. * at as f32));
        std::iter::once((Part::Menu, "more", 31.)).chain(others)
    }

    /// The part of the card at a point of the canvas view, if the point is on the card.
    pub fn part_at(&self, x: f32, y: f32, has_buttons: bool) -> Option<Part> {
        let frame = self.frame();
        if has_buttons && self.stack().is_some_and(|stack| stack.contains(x, y)) {
            return Some(Part::Versions);
        }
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
            Part::Retry
        } else {
            Part::Body
        })
    }

    /// How many edges of other versions show above the card.
    pub fn edges(&self) -> usize {
        (self.versions - 1).min(2)
    }

    /// The edges of the other versions, in the canvas view. They stand above the card, which stays as large as it is.
    pub fn stack(&self) -> Option<Rect> {
        let height = EDGE * self.edges() as f32;
        let frame = self.frame();
        (height > 0.).then_some(Rect { x: frame.x + EDGE, y: frame.y - height, w: frame.w - 2. * EDGE, h: height })
    }

    /// The card as the person reads it: in its window while it is pinned.
    pub fn live(&self) -> &Card {
        self.pin.as_ref().map_or(self, |pin| &pin.card)
    }

    pub fn live_mut(&mut self) -> &mut Card {
        match self {
            Card { pin: Some(pin), .. } => &mut pin.card,
            card => card,
        }
    }

    /// Shows an empty text that a model or an agent will write, instead of the pages of a PDF.
    pub fn show_transcribing(&mut self) {
        (self.is_pdf, self.is_transcribing) = (false, true);
        self.set_text(Arc::default(), Arc::default());
        self.tail = Tail::Agent { words: "Creating transcription", since: Instant::now(), is_away: false };
    }

    /// Changes the card and its window in the same way.
    pub fn change(&mut self, change: impl Fn(&mut Card)) {
        change(self);
        if let Some(pin) = &mut self.pin {
            change(&mut pin.card);
        }
    }

    /// Lets the card use the sizes of figures that the canvas view knows.
    pub fn share_sizes(&mut self, sizes: &Sizes) {
        self.change(|card| card.sizes = sizes.clone());
    }

    /// The space for the text.
    pub fn room(&self) -> Room<'_> {
        Room { width: text_width(self.w), em: em_for(EM, self.text_scale), sizes: Some(&self.sizes), resized: Some(&self.resized) }
    }

    /// Replaces the text. The line at the top of a card that is scrolled down stays there, whatever changed above it.
    pub fn set_text(&mut self, parsed: Arc<ParsedText>, layout: Arc<TextLayout>) {
        let above = self.above() + INSET.2;
        if self.scroll > above && !self.layout.lines.is_empty() && !layout.lines.is_empty() {
            self.scroll = above + layout.height_of(self.layout.place_at(self.scroll - above));
        }
        if layout.wides.len() != self.shifts.len() {
            self.shifts.resize(layout.wides.len(), 0.);
        }
        (self.parsed, self.layout) = (parsed, layout);
        self.scroll_by(0.);
    }

    /// Shows another document in the same card.
    pub fn set_parsed(&mut self, parsed: Arc<ParsedText>, system: &WindowTextSystem) {
        let layout = lay_out(parsed.clone(), self.room(), system);
        self.set_text(parsed, Arc::new(layout));
    }

    /// The part of the tail that can be clicked, in the canvas view.
    pub fn tail_button(&self) -> Option<Rect> {
        let (x, y) = self.tail_origin();
        self.tail.button().map(|button| Rect { x: x + button.x, y: y + button.y, ..button })
    }

    pub fn tail_origin(&self) -> (f32, f32) {
        let (x, y) = self.text_origin();
        (x, y + self.layout.height + self.tail.above(self.is_empty()))
    }

    /// Gives the card the size that the person wants and lays out everything in it again.
    pub fn resize(&mut self, document: &Document, (w, h): (f32, f32), system: &WindowTextSystem) {
        (self.max_h, self.is_fixed) = (h, true);
        if self.w != w {
            self.w = w;
            self.set_title(&document.title, system);
            self.fit_question(document, system);
            self.tail.fit(w, system);
            let layout = lay_out(self.parsed.clone(), self.room(), system);
            self.set_text(self.parsed.clone(), Arc::new(layout));
        }
        self.scroll_by(0.);
    }

    /// Lays out the question again, in another font or another width.
    pub fn fit_question(&mut self, document: &Document, system: &WindowTextSystem) {
        self.set_question(question_layout(document, text_width(self.w), em_for(EM, self.text_scale), system));
    }

    /// Replaces the question. The text below it stays where it is on a card that is scrolled down.
    pub fn set_question(&mut self, question: Option<Arc<TextLayout>>) {
        let before = self.above();
        self.question = question;
        if self.scroll > before + INSET.2 {
            self.scroll += self.above() - before;
        }
    }

    /// Finds the highlighted text in the parent. Positions in a saved document count UTF-16 units, and here they count bytes.
    pub fn find_anchor(&mut self, document: &Document, parent: Option<&ParsedText>) {
        let offset = |name: &str| document.origin["anchor"][name].as_f64().map(|n| n as usize);
        let range = offset("offset_start").zip(offset("offset_end")).zip(parent).map(|((start, end), parent)| parent.passage_from_file(start..end));
        self.anchor = range.filter(|range| !range.is_empty()).map(|range| Anchor { range });
    }

    pub fn frame(&self) -> Rect {
        Rect { x: self.x, y: self.y, w: self.w, h: self.height() }
    }

    /// The space that it needs when it is not collapsed.
    pub fn open_frame(&self) -> Rect {
        Rect { h: self.open_height(), ..self.frame() }
    }

    pub fn height(&self) -> f32 {
        if self.is_collapsed { COLLAPSED } else { self.open_height() }
    }

    /// How tall it is when it is not collapsed.
    pub fn open_height(&self) -> f32 {
        if self.is_fixed || self.is_root || self.is_window || self.is_pdf || (self.is_note && self.parent.is_none()) {
            // A question that is changed is in sight with its buttons, however low the card is.
            let writing = self.writing.map_or(0., |question| HEAD + 1. + question + 2. * INSET.2 + FOOT);
            return self.max_h.max(writing);
        }
        self.full_height().min(self.max_h)
    }

    /// How tall it would be with all of its text in sight.
    pub fn full_height(&self) -> f32 {
        HEAD + self.bar() + 1. + self.content_height() + 2. * INSET.2 + self.foot()
    }

    /// How tall the question is, if it is on the card.
    pub fn question_height(&self) -> Option<f32> {
        self.writing.or(self.question.as_ref().map(|question| question.height))
    }

    fn foot(&self) -> f32 {
        if self.writing.is_some() { FOOT } else { 0. }
    }

    /// The height of the question above the text.
    pub fn above(&self) -> f32 {
        self.question_height().map_or(0., |height| height + GAP) + if self.attached.is_empty() { 0. } else { ROW }
    }

    /// The words of the document for the search. A card that shows the pages of a PDF does not have them.
    pub fn words<'a>(&'a self, document: &'a Document) -> &'a str {
        if self.is_pdf { &document.markdown } else { &self.parsed.text }
    }

    pub fn is_empty(&self) -> bool {
        self.parsed.text.is_empty()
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
        if self.is_pdf || self.is_transcribing { 35. } else { 0. }
    }

    /// Whether nothing can be asked about it yet.
    pub fn is_busy(&self) -> bool {
        self.is_pending || self.is_transcribing || self.asking.is_some_and(Asking::is_waiting)
    }

    /// Whether a point of the canvas view is on the question above the answer.
    pub fn is_on_question(&self, x: f32, y: f32) -> bool {
        let Some(question) = &self.question else { return false };
        let (left, top) = self.question_origin();
        Rect { x: left - BAR, y: top, w: text_width(self.w), h: question.height }.contains(x, y)
    }

    /// The part of the card that shows its text, in the canvas view.
    pub fn body(&self) -> Rect {
        let frame = self.frame();
        let top = HEAD + self.bar();
        Rect { x: frame.x + 1., y: frame.y + top, w: frame.w - 2., h: (frame.h - top - 1. - self.foot()).max(0.) }
    }

    /// The most the text can scroll down.
    pub fn overflow(&self) -> f32 {
        let over = self.content_height() + 2. * INSET.2 - self.body().h;
        // Sums of measured heights are not exact, and a part of a point is nothing to scroll.
        if self.is_collapsed || self.is_pdf || over < 0.5 { 0. } else { over }
    }

    pub fn scroll_by(&mut self, by: f32) -> bool {
        let before = self.scroll;
        self.scroll = (self.scroll + by).clamp(0., self.overflow());
        self.scroll != before
    }

    /// Where the question starts in the canvas view, after its bar.
    pub fn question_origin(&self) -> (f32, f32) {
        let (x, y) = self.text_origin();
        (x + BAR, y - self.above())
    }

    /// Where the text starts in the canvas view.
    pub fn text_origin(&self) -> (f32, f32) {
        (self.x + INSET.0, self.y + HEAD + self.bar() + INSET.2 - self.scroll + self.above())
    }

    /// The middle of a stretch of text in the canvas view, kept inside the visible part of the card.
    pub fn mark(&self, range: &Range<usize>) -> Option<(f32, f32)> {
        if self.is_collapsed || range.end > self.parsed.text.len() {
            return None;
        }
        let (left, top) = self.text_origin();
        let (x, y, w, h) = self.layout.area(range)?;
        let (x, y) = Rect { x: left + x, y: top + y, w, h }.center();
        let body = self.body();
        Some((x.clamp(body.x + 10., (body.right() - 10.).max(body.x + 10.)), y.clamp(body.y + 10., (body.bottom() - 10.).max(body.y + 10.))))
    }
}

fn plain_reason(reason: &str, card_width: f32, system: &WindowTextSystem) -> Arc<TextLayout> {
    Arc::new(plain(in_style(reason.to_string(), Style { face: Face::Ui, ink: Ink::Dim, ..BODY }), 12., text_width(card_width), system))
}

pub fn unanswered(reason: &str, card_width: f32, system: &WindowTextSystem) -> Tail {
    Tail::Unanswered(plain_reason(reason, card_width, system))
}

pub fn failed(reason: &str, can_retry: bool, card_width: f32, system: &WindowTextSystem) -> Tail {
    let reason = Arc::new(plain(in_style(reason.to_string(), Style { face: Face::Ui, ..BODY }), 13., text_width(card_width) - 2. * BOX, system));
    Tail::Failed { reason, can_retry }
}

/// The person's own reading size, which applies to every document. Every thread that lays out text needs it.
static READING_SCALE: AtomicU32 = AtomicU32::new(100);

pub fn reading_scale() -> f32 {
    READING_SCALE.load(Ordering::Relaxed) as f32 / 100.
}

pub fn set_reading_scale(scale: f32) {
    READING_SCALE.store((scale * 100.).round() as u32, Ordering::Relaxed);
}

/// Takes the fonts that the person has chosen.
pub fn load_fonts(store: &Store, system: &gpui::TextSystem) {
    for font in [&READING_FONT, &WRITING_FONT] {
        font.choose(settings::font(store, font.setting), system);
    }
}

/// The size of a text whose usual size is `base`, in whole pixels.
pub fn em_for(base: f32, text_scale: f64) -> f32 {
    // A file from elsewhere can ask for any size, and very large letters take all the memory.
    (f64::from(base) * f64::from(reading_scale()) * text_scale.clamp(0.7, 2.4)).round() as f32
}

pub fn text_width(card_width: f32) -> f32 {
    card_width - INSET.0 - INSET.1
}

/// Makes the cards of a canvas on every core.
pub fn read_cards(canvas: &Canvas, loads: &Loads, text_system: &Arc<gpui::TextSystem>) -> Vec<Card> {
    let documents: Vec<&Document> = canvas.documents.values().map(|document| &**document).collect();
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(documents.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut cards: Vec<(usize, Card)> = std::thread::scope(|scope| {
        let work = || {
            let system = WindowTextSystem::new(text_system.clone());
            let mut done = vec![];
            while let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                && let Some(document) = documents.get(index)
            {
                done.push((index, Card::new(canvas, document, loads, &system)));
            }
            done
        };
        let workers: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        workers.into_iter().flat_map(|worker| worker.join().expect("making a card does not panic")).collect()
    });
    cards.sort_by_key(|(index, _)| *index);
    let mut cards: Vec<Card> = cards.into_iter().map(|(_, card)| card).collect();
    let texts: HashMap<String, Arc<ParsedText>> = cards.iter().map(|card| (card.id.clone(), card.parsed.clone())).collect();
    for (card, document) in cards.iter_mut().zip(&documents) {
        card.find_anchor(document, document.parent_id.as_ref().and_then(|parent| texts.get(parent)).map(|text| &**text));
        let scroll = canvas.state.view_state["cards"][&card.id].as_f64().unwrap_or(0.) as f32;
        card.live_mut().scroll_by(scroll);
    }
    cards
}

#[test]
fn a_file_cannot_ask_for_letters_of_any_size() {
    assert_eq!([1e-300, 1e6, f64::MAX].map(|scale| em_for(16., scale)), [0.7, 2.4, 2.4].map(|scale| em_for(16., scale)));
}
