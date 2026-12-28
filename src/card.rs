//! One card: its record in the file, how it looks and what someone is doing with it.

use crate::{
    document::{Record, content_field, integer, string},
    editor::Editor,
    markdown::{self, Face, Look, Rich},
    provider::Cancel,
    text::TextLayout,
};
use gpui::{Entity, SharedString, WindowTextSystem};
use serde_json::{Value, json};
use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

/// A rectangle on the canvas. As in the file, y grows downwards.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn encloses(&self, other: &Self) -> bool {
        other.x >= self.x && other.y >= self.y && other.right() <= self.right() && other.bottom() <= self.bottom()
    }
    pub fn intersects(&self, other: &Self) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }
    pub fn grown(&self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + 2. * by, self.h + 2. * by)
    }
    pub fn union(&self, other: &Self) -> Self {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Self::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Port,
    /// Opens the card in reading mode.
    Expand,
    /// Shrinks the card to its header, or brings it back.
    Collapse,
    Edit,
    Ask,
    Retry,
}

/// Which part of a card is under the pointer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Part {
    Button(Button),
    Text,
    /// The header and the edges, which move the card.
    Handle,
    /// Changes the size of the card.
    Corner,
}

/// The height of a collapsed card.
pub const HEADER: f32 = 38.;
const CORNER: f32 = 20.;
pub const TEXT_INSET: (f32, f32) = (12., 14.);

pub struct Generation {
    pub cancel: Cancel,
    pub _task: gpui::Task<()>,
}

pub struct Card {
    pub data: Arc<Record>,
    pub id: SharedString,
    pub frame: Rect,
    /// Present while the text can be edited.
    pub editor: Option<Entity<Editor>>,
    pub name: SharedString,
    /// The formatted text and its lines, until the content or the width changes.
    rich: Option<Arc<Rich>>,
    layout: Option<(Arc<TextLayout>, f32, f32)>,
    passage_ranges: Option<Vec<Range<usize>>>,
    /// Passages of this card that other cards were asked about.
    pub passages: Vec<String>,
    pub scroll: f32,
    pub scrolled_at: Option<Instant>,
    pub selection: Range<usize>,
    pub generation: Option<Generation>,
    /// Counts answers, so one that was stopped cannot change the card later.
    pub attempt: usize,
    /// Why the last answer stopped. The file keeps only the mark that the answer is unfinished.
    pub failure: Option<String>,
    pub last_viewed: Instant,
    /// Folded by automatic tidying.
    pub hidden: bool,
    /// The question typed for this card but not sent.
    pub draft: String,
    /// The passage the question is about.
    pub quote: String,
}

impl Card {
    pub fn new(data: Arc<Record>) -> Self {
        let mut card = Self {
            id: string(&data, "id").unwrap_or_default().to_string().into(),
            frame: Self::frame_of(&data),
            data,
            editor: None,
            name: "".into(),
            rich: None,
            layout: None,
            passage_ranges: None,
            passages: vec![],
            scroll: 0.,
            scrolled_at: None,
            selection: 0..0,
            generation: None,
            attempt: 0,
            failure: None,
            last_viewed: Instant::now(),
            hidden: false,
            draft: String::new(),
            quote: String::new(),
        };
        card.rename();
        card
    }

    fn frame_of(data: &Record) -> Rect {
        let number = |key| integer(data.get(key)).unwrap_or_default() as f32;
        let is_collapsed = data.get("mindMapCollapsed") == Some(&Value::Bool(true));
        Rect::new(number("x"), number("y"), number("width"), if is_collapsed { HEADER } else { number("height") })
    }

    pub fn kind(&self) -> &str {
        string(&self.data, "type").unwrap_or("text")
    }
    pub fn is_group(&self) -> bool {
        self.kind() == "group"
    }
    pub fn is_text(&self) -> bool {
        self.kind() == "text"
    }
    fn field(&self) -> &'static str {
        content_field(self.kind()).unwrap_or("text")
    }
    /// The text as it is in the file.
    pub fn raw(&self) -> &str {
        string(&self.data, self.field()).unwrap_or_default()
    }
    pub fn is_generating(&self) -> bool {
        self.generation.is_some()
    }
    pub fn can_retry(&self) -> bool {
        self.data.contains_key("mindMapUnfinished") && !self.is_generating() && self.editor.is_none()
    }

    pub fn is_collapsed(&self) -> bool {
        self.data.get("mindMapCollapsed") == Some(&Value::Bool(true))
    }
    pub fn set_collapsed(&mut self, value: bool) {
        self.set("mindMapCollapsed", value.then_some(Value::Bool(true)));
        self.frame.h = Self::frame_of(&self.data).h;
    }

    /// Changes the size, down to one that still fits the header and a few lines.
    pub fn resize(&mut self, w: f32, h: f32) {
        let (w, h) = (w.round().max(240.), h.round().max(160.));
        if (w, h) != (self.frame.w, self.frame.h) {
            (self.frame.w, self.frame.h) = (w, h);
            self.set("width", Some((w as i64).into()));
            self.set("height", Some((h as i64).into()));
        }
    }

    pub fn set(&mut self, key: &str, value: Option<Value>) {
        let data = Arc::make_mut(&mut self.data);
        match value {
            Some(value) => data.insert(key.into(), value),
            None => data.shift_remove(key),
        };
    }

    pub fn set_raw(&mut self, text: &str) {
        self.set(self.field(), Some(json!(text)));
        self.changed();
    }

    /// Call when what the card shows has changed.
    pub fn changed(&mut self) {
        self.rich = None;
        self.layout = None;
        self.passage_ranges = None;
        self.rename();
    }

    fn rename(&mut self) {
        let mut letters = self.kind().chars();
        self.name = if self.is_text() {
            let line = self.raw().split('\n').find(|line| !line.is_empty()).unwrap_or_default();
            markdown::title(if self.editor.is_some() { line.into() } else { markdown::render(line).text }.as_str()).into()
        } else {
            letters.next().map(|c| c.to_uppercase().chain(letters).collect::<String>()).unwrap_or_default().into()
        };
    }

    pub fn set_passages(&mut self, passages: Vec<String>) {
        if self.passages != passages {
            self.passages = passages;
            self.passage_ranges = None;
        }
    }

    /// Shows the card as it was, or will be again, at another point in the history.
    pub fn restore(&mut self, data: Arc<Record>) {
        self.stop();
        self.failure = None;
        self.frame = Self::frame_of(&data);
        self.data = data;
        self.editor = None;
        self.selection = 0..0;
        self.changed();
    }

    /// Stops the answer at once. What still arrives is ignored.
    pub fn stop(&mut self) {
        self.attempt += 1;
        if let Some(generation) = self.generation.take() {
            generation.cancel.cancel();
        }
    }

    // MARK: Geometry, from the top left corner of the card

    pub fn button_place(&self, button: Button) -> Rect {
        let column = match button {
            Button::Port => return Rect::new(2., 4., 28., 30.),
            Button::Expand => 0.,
            Button::Collapse => 1.,
            Button::Edit => 2.,
            Button::Ask => 3.,
            Button::Retry => 4.,
        };
        Rect::new(self.frame.w - 34. - column * 30., 4., 28., 30.)
    }
    pub fn buttons(&self) -> impl Iterator<Item = Button> + use<> {
        let (text, retry) = (self.is_text(), self.can_retry());
        [(Button::Port, true), (Button::Expand, true), (Button::Collapse, true), (Button::Edit, text), (Button::Ask, text), (Button::Retry, retry)]
            .into_iter()
            .filter_map(|(button, shown)| shown.then_some(button))
    }
    pub fn title_width(&self) -> f32 {
        (self.frame.w - if self.can_retry() { 193. } else { 163. }).max(0.)
    }
    pub fn text_place(&self) -> Rect {
        let height = if self.is_group() { 55. } else { self.frame.h - 45. };
        Rect::new(2., if self.is_group() { 40. } else { 39. }, (self.frame.w - 4.).max(1.), height.max(1.))
    }

    /// What is at a point of the canvas. A group reacts only at its top, so the cards inside it stay reachable.
    pub fn part_at(&self, x: f32, y: f32) -> Option<Part> {
        if !self.frame.contains(x, y) || self.hidden {
            return None;
        }
        let (x, y) = (x - self.frame.x, y - self.frame.y);
        if !self.is_collapsed() && x >= self.frame.w - CORNER && y >= self.frame.h - CORNER {
            return Some(Part::Corner);
        }
        if self.is_group() && y > 62. {
            return None;
        }
        if let Some(button) = self.buttons().find(|&button| self.button_place(button).contains(x, y)) {
            return Some(Part::Button(button));
        }
        Some(if !self.is_collapsed() && self.text_place().contains(x, y) { Part::Text } else { Part::Handle })
    }

    // MARK: Text

    /// The formatted text. An unfinished answer ends with the reason, which is not part of the card's text.
    pub fn rich(&mut self) -> Arc<Rich> {
        if let Some(rich) = &self.rich {
            return rich.clone();
        }
        let rich = if !self.is_text() {
            Rich::plain(self.raw(), Look::plain(Face::Ui, 15.), 3.)
        } else if self.can_retry() {
            let reason = self.failure.as_deref().unwrap_or("The answer was interrupted.").replace('\n', " ");
            markdown::render(&format!("{}\n\n> {reason}", self.raw()))
        } else {
            markdown::render(self.raw())
        };
        self.rich.insert(Arc::new(rich)).clone()
    }

    /// `reading_size` is the text size from Settings, where 1 is normal.
    pub fn text_zoom(&self, reading_size: f32) -> f32 {
        if self.is_text() { reading_size * integer(self.data.get("mindMapReadingSize")).unwrap_or(100) as f32 / 100. } else { 1. }
    }

    pub fn layout(&mut self, reading_size: f32, system: &WindowTextSystem) -> Arc<TextLayout> {
        let width = self.text_place().w - 2. * TEXT_INSET.0;
        let zoom = self.text_zoom(reading_size);
        if let Some((layout, w, z)) = &self.layout
            && (*w, *z) == (width, zoom)
        {
            return layout.clone();
        }
        let layout = Arc::new(TextLayout::new(self.rich(), width, zoom, system));
        self.layout = Some((layout.clone(), width, zoom));
        layout
    }

    pub fn has_layout(&self) -> bool {
        self.layout.is_some()
    }
    /// The lines of the text, if the card was on screen since the last change.
    pub fn laid_out(&self) -> Option<&TextLayout> {
        self.layout.as_ref().map(|(layout, _, _)| layout.as_ref())
    }

    /// How far down the text the middle of a passage is.
    pub fn passage_middle(&self, quote: &str) -> Option<f32> {
        let layout = self.laid_out().filter(|_| self.editor.is_none() && !self.is_collapsed())?;
        let at = layout.rich.text.find(quote)?;
        Some(layout.middle_of(&(at..at + quote.len())))
    }

    /// Where the linked passages are in the text.
    pub fn passage_ranges(&mut self) -> &[Range<usize>] {
        if self.passage_ranges.is_none() {
            let rich = self.rich();
            let find = |passage: &String| rich.text.find(passage.as_str()).map(|at| at..at + passage.len());
            self.passage_ranges = Some(self.passages.iter().filter_map(find).collect());
        }
        self.passage_ranges.as_deref().unwrap_or_default()
    }

    /// How far the text can scroll. Nothing is known before the text has lines.
    pub fn overflow(&self) -> f32 {
        if self.is_collapsed() {
            return 0.;
        }
        let height = self.layout.as_ref().map_or(0., |(layout, _, _)| layout.height + 2. * TEXT_INSET.1);
        (height - self.text_place().h).max(0.)
    }

    /// Returns whether anything moved.
    pub fn scroll_by(&mut self, distance: f32) -> bool {
        let new = (self.scroll + distance).clamp(0., self.overflow());
        let moved = new != self.scroll;
        self.scroll = new;
        moved
    }

    /// How visible the scroll bar is. It appears while scrolling and then fades.
    pub fn scroll_bar_opacity(&self) -> f32 {
        let Some(at) = self.scrolled_at else { return 0. };
        let after = at.elapsed().saturating_sub(Duration::from_millis(700)).as_secs_f32();
        (1. - after / 0.25).clamp(0., 1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(value: Value) -> Card {
        Card::new(Arc::new(value.as_object().unwrap().clone()))
    }

    #[test]
    fn a_collapsed_card_keeps_its_height_in_the_file() {
        let mut a = card(json!({"id": "a", "type": "text", "x": 0, "y": 0, "width": 333, "height": 222, "text": "# T"}));
        a.set_collapsed(true);
        assert_eq!((a.frame.h, integer(a.data.get("height"))), (HEADER, Some(222)));
        assert_eq!(a.part_at(100., 20.), Some(Part::Handle));
        assert_eq!(a.part_at(100., 60.), None);
        let reopened = Card::new(a.data.clone());
        assert!(reopened.is_collapsed() && reopened.frame.h == HEADER);
        a.set_collapsed(false);
        assert_eq!(a.frame.h, 222.);
        assert!(!a.data.contains_key("mindMapCollapsed"));
    }

    #[test]
    fn parts_of_a_card() {
        let a = card(json!({"id": "a", "type": "text", "x": 100, "y": 100, "width": 400, "height": 300, "text": "# T"}));
        assert_eq!(a.name, "T");
        assert_eq!(a.part_at(110., 110.), Some(Part::Button(Button::Port)));
        assert_eq!(a.part_at(480., 110.), Some(Part::Button(Button::Expand)));
        assert_eq!(a.part_at(450., 110.), Some(Part::Button(Button::Collapse)));
        assert_eq!(a.part_at(250., 110.), Some(Part::Handle));
        assert_eq!(a.part_at(250., 250.), Some(Part::Text));
        assert_eq!(a.part_at(50., 250.), None);
        let group = card(json!({"id": "g", "type": "group", "x": 0, "y": 0, "width": 400, "height": 300}));
        assert_eq!(group.part_at(200., 150.), None);
        assert_eq!(group.part_at(390., 290.), Some(Part::Corner));
        assert_eq!(group.name, "Group");
    }

    #[test]
    fn an_unfinished_answer_shows_why() {
        let mut a = card(json!({"id": "a", "type": "text", "x": 0, "y": 0, "width": 400, "height": 300, "text": "half", "mindMapUnfinished": true}));
        assert!(a.can_retry());
        assert_eq!(a.rich().text, "half\nThe answer was interrupted.");
        assert_eq!(a.raw(), "half");
    }
}
