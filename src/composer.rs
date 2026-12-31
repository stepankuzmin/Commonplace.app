//! The field in which a person writes a question or a note, with the buttons below it.

use crate::{
    controls::{key_hint, tip},
    book::assets::MOST_ATTACHMENTS,
    pictures::{self, Picture, Raw},
    settings::questions::{Questions, THUMBS},
    text::{
        layout::WRITING_FONT,
        markdown::PLAIN_LINE,
        source::{Look, Part, looks},
    },
    theme::{MEDIUM, Theme},
};
use gpui::{
    Div, ExternalPaths, ObjectFit, StyledImage, img, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontStyle, FontWeight, Global, HighlightStyle, Hsla, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, StrikethroughStyle, Styled, Subscription, Window, actions, canvas, div, prelude::FluentBuilder, px,
};
use gpui_base::input::{Copy, Cut, InputAccessibility, InputEditorStyle, InputEvent, Paste, TextDecoration, Textarea, TextareaState};
use std::{ops::Range, sync::Arc};

actions!(composer, [Bold, Italic, PlaceNote, Close, First, Second, Third, ThumbsUp, ThumbsDown]);

/// Keys that mean something else in this field than in other fields. Bound after the ones of `gpui_base`, they come first.
pub fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Composer > Input");
    vec![
        KeyBinding::new("cmd-shift-enter", PlaceNote, FIELD),
        KeyBinding::new("escape", Close, Some("Composer")),
        KeyBinding::new("cmd-b", Bold, FIELD),
        KeyBinding::new("cmd-i", Italic, FIELD),
        KeyBinding::new("1", First, FIELD),
        KeyBinding::new("2", Second, FIELD),
        KeyBinding::new("3", Third, FIELD),
        KeyBinding::new("up", ThumbsUp, Some("Passage > Input")),
        KeyBinding::new("down", ThumbsDown, Some("Passage > Input")),
    ]
}

#[derive(Clone)]
pub enum Event {
    Ask(String),
    /// A note on the text, or beside the card when it is placed.
    Note { text: String, is_placed: bool },
    /// A quick question by its key, with what the person wrote.
    Quick(&'static str, String),
    Reaction(&'static str),
    Close,
    /// The person changed the words.
    Typed,
    /// The keyboard went elsewhere.
    Left,
    /// A picture was put into a text that shows its pictures.
    Picture(Picture),
    /// Something the person should know.
    Say(&'static str),
}

/// The words that were copied or cut out last in this app. A picture in them can still be pasted.
#[derive(Default)]
pub struct Copied(pub String);

impl Global for Copied {}

/// What a field does with pasted pictures.
#[derive(Clone, Copy, PartialEq)]
pub enum Pictures {
    Ignored,
    /// They stand below the text until the note or the question is sent.
    Below,
    /// They become part of the text. Someone else saves them.
    InText,
}

/// What the words in a field are.
#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    /// Something new about a document.
    New,
    /// The words of a note, which can also be asked.
    Note { can_ask: bool },
    /// An answer that the person changes.
    Answer,
    /// A document that is no answer. It has no versions.
    Document,
    /// A question that is asked again.
    Question,
}

impl Purpose {
    fn is_text(self) -> bool {
        matches!(self, Purpose::Note { .. } | Purpose::Answer | Purpose::Document)
    }
}

/// The size of the letters of a question on its card, at the usual text size.
pub const QUESTION: f32 = 12.;
/// The height of a line of a note or an answer while it is changed, at the usual text size.
pub const EDIT_LINE: f32 = 21.;

/// Where a field stands.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    /// By itself, with an edge of its own.
    Alone,
    /// Under the head of a card, instead of all that is there. It continues the edge of the card.
    Card { edge: Hsla, line: Pixels, radius: Pixels },
    /// In the text of a card. The words are where the question stands, the buttons are at the lower edge, and between them the card is free.
    Question { left: Pixels, top: Pixels, width: Pixels, radius: Pixels },
}

pub struct Composer {
    text: Entity<TextareaState>,
    /// Whether the text was styled for the dark theme. None after the text has changed.
    styled: Option<bool>,
    /// Everything is this much larger, to match the zoom of the canvas view. `set_size` changes it.
    pub scale: f32,
    /// Whether the document is complete, so that questions about it make sense.
    can_ask: bool,
    /// What the empty field says.
    hint: &'static str,
    pub selection: bool,
    /// Whether there is a document that a quick question can be about.
    pub has_source: bool,
    /// Words in a diagram or a page can only be asked about.
    pub can_note: bool,
    purpose: Purpose,
    /// The least height, in the units of the canvas view. A note that is written on its card covers the card and has its paper.
    pub least: f32,
    pub place: Place,
    /// How much larger the text of a note, an answer or a question is than usual.
    pub letters: f32,
    takes: Pictures,
    pub pictures: Vec<Picture>,
    /// The pictures that are still being made ready.
    waiting: Vec<Arc<Raw>>,
    /// Whether scrolling over it moves the document below it.
    pub passes_scroll: bool,
    /// How tall it was when it was last shown. Of a question on its card, only the words count.
    pub height: Pixels,
    _events: Subscription,
}

/// The line breaks that a new paragraph needs between the text above and below it.
fn between(above: &str, below: &str) -> (&'static str, &'static str) {
    let missing = |is_empty: bool, has_two: bool, has_one: bool| if is_empty || has_two { "" } else if has_one { "\n" } else { "\n\n" };
    (missing(above.trim().is_empty(), above.ends_with("\n\n"), above.ends_with('\n')), missing(below.trim().is_empty(), below.starts_with("\n\n"), below.starts_with('\n')))
}

#[test]
fn a_picture_in_a_text_gets_its_own_paragraph() {
    assert_eq!([between("", ""), between("a", "b"), between("a\n", "\n\nb"), between("a\n\n", "\nb")], [("", ""), ("\n\n", "\n\n"), ("\n", ""), ("", "\n")]);
}

#[gpui::test]
fn the_same_lines_stay_in_sight_when_the_letters_change_their_size(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::light());
        cx.set_global(Questions::default());
        gpui_base::init(cx);
    });
    let (field, cx) = cx.add_window_view(|window, cx| Composer::with_words(&["A line."; 300].join("\n"), 5, Purpose::Answer, Pictures::Ignored, window, cx));
    cx.run_until_parked();
    field.update(cx, |field, cx| field.text.update(cx, |text, cx| text.set_scroll_offset(gpui::point(px(0.), px(-10. * EDIT_LINE)), cx)));
    cx.run_until_parked();
    for (scale, letters) in [(0.8, 1.), (0.5, 1.5), (1.5, 0.8)] {
        field.update(cx, |field, cx| {
            field.set_size(scale, letters, cx);
            cx.notify();
        });
        cx.run_until_parked();
        let above = field.read_with(cx, |field, cx| -f32::from(field.text.read(cx).scroll_offset().y) / (EDIT_LINE * scale * letters));
        assert!((above - 10.).abs() < 0.1, "{above} lines are above the field at {scale} and {letters}");
    }
}

#[gpui::test]
fn a_long_quick_question_leaves_room_for_its_key(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        cx.set_global(Theme::light());
        let mut questions = Questions::default();
        questions.edit(true, "explain", &"Compare with everything else about rivers ".repeat(9), "Compare.");
        cx.set_global(questions);
        gpui_base::init(cx);
    });
    let (field, cx) = cx.add_window_view(|window, cx| Composer::new(5, window, cx));
    field.update(cx, |field, cx| {
        field.selection = true;
        cx.notify();
    });
    cx.simulate_resize(gpui::size(px(360.), px(300.)));
    cx.run_until_parked();
    let key = cx.debug_bounds("key: 1").expect("it is there");
    assert!(key.right() <= px(360.) && key.size.width >= px(16.), "{key:?}");
}

pub const HINT: &str = "Ask or note…";

impl EventEmitter<Event> for Composer {}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Composer {
    pub fn new(rows: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Composer::with_purpose(Purpose::New, rows, window, cx)
    }

    fn with_purpose(purpose: Purpose, rows: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A question is only asked again with Command, so Enter alone is a line break in it.
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, rows).submit_on_enter(purpose != Purpose::Question).placeholder(HINT));
        let label = match purpose {
            Purpose::Answer => "Answer",
            Purpose::Document => "Document",
            Purpose::Question => "Question",
            Purpose::New | Purpose::Note { .. } => "Ask or note",
        };
        text.update(cx, |text, _| text.set_accessibility(InputAccessibility::new(Some(gpui::Role::MultilineTextInput)).with_label(Some(label.into()))));
        let events = cx.subscribe(&text, |composer: &mut Self, _, event, cx| match event {
            InputEvent::PressEnter { shift: true, .. } => {}
            InputEvent::PressEnter { secondary: true, .. } => composer.ask(cx),
            InputEvent::PressEnter { .. } if composer.purpose == Purpose::Question => {}
            InputEvent::PressEnter { .. } => composer.note(false, cx),
            InputEvent::Change => {
                composer.styled = None;
                cx.emit(Event::Typed);
                cx.notify();
            }
            InputEvent::Blur => cx.emit(Event::Left),
            InputEvent::Focus => {}
        });
        Self { text, styled: None, scale: 1., can_ask: true, hint: HINT, selection: false, has_source: true, can_note: true, purpose, least: 0., place: Place::Alone, letters: 1., takes: Pictures::Ignored, pictures: vec![], waiting: vec![], passes_scroll: false, height: px(0.), _events: events }
    }

    /// A field that holds the words of a note, an answer or a question.
    pub fn with_words(text: &str, rows: usize, purpose: Purpose, takes: Pictures, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut composer = Composer::with_purpose(purpose, rows, window, cx);
        composer.takes = takes;
        composer.go_on_with(text, window, cx);
        composer
    }

    /// Whether there is something to keep or to ask.
    pub fn has_content(&self, cx: &App) -> bool {
        !self.pictures.is_empty() || !self.draft(cx).is_empty()
    }

    /// Follows the zoom of the canvas view and the text size of the card. A field that grows with its text keeps its scroll in pixels, so it is scaled too.
    pub fn set_size(&mut self, scale: f32, letters: f32, cx: &mut Context<Self>) {
        let ratio = scale * letters / (self.scale * self.letters);
        (self.scale, self.letters) = (scale, letters);
        let scroll = self.text.read(cx).scroll_offset();
        if ratio != 1. && scroll.y != px(0.) {
            self.text.update(cx, |text, cx| text.set_scroll_offset(scroll * ratio, cx));
        }
    }

    pub fn is_busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Puts something at the caret as a paragraph of its own.
    pub fn insert_paragraph(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| {
            let (all, place) = (field.value().to_string(), field.selected_range());
            let (above, below) = between(&all[..place.start], &all[place.end..]);
            field.insert(format!("{above}{text}{below}"), window, cx);
        });
        self.styled = None;
    }

    /// Makes pictures ready on another thread.
    fn take_pictures(&mut self, raw: Vec<Raw>, cx: &mut Context<Self>) {
        let room = MOST_ATTACHMENTS.saturating_sub(self.pictures.len() + self.waiting.len());
        if raw.len() > room {
            cx.emit(Event::Say(pictures::TOO_MANY));
        }
        for raw in raw.into_iter().take(room) {
            let raw = Arc::new(raw);
            self.waiting.push(raw.clone());
            let own = raw.clone();
            let work = cx.background_spawn(async move { pictures::prepare(&own) });
            cx.spawn(async move |composer, cx| {
                let picture = work.await;
                let _ = composer.update(cx, |composer, cx| {
                    // The field may have been in a hurry and have it already.
                    let Some(at) = composer.waiting.iter().position(|waiting| Arc::ptr_eq(waiting, &raw)) else { return };
                    composer.waiting.remove(at);
                    match picture {
                        Ok(picture) if composer.takes == Pictures::InText => cx.emit(Event::Picture(picture)),
                        Ok(picture) => composer.pictures.push(picture),
                        Err(error) if error.to_string() == pictures::TOO_LARGE => cx.emit(Event::Say(pictures::TOO_LARGE)),
                        Err(_) => cx.emit(Event::Say("Couldn't paste that image.")),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    /// Makes the pictures ready that are not, and returns when that is done. It is slow, and only for a field that goes away now.
    /// Returns the pictures that belong into the text.
    pub fn finish_pictures(&mut self) -> Vec<Picture> {
        let ready: Vec<Picture> = std::mem::take(&mut self.waiting).iter().filter_map(|raw| pictures::prepare(raw).ok()).collect();
        if self.takes == Pictures::InText {
            return ready;
        }
        self.pictures.extend(ready);
        vec![]
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let raw = if self.takes == Pictures::Ignored { vec![] } else { cx.read_from_clipboard().map(|item| pictures::in_clipboard(&item)).unwrap_or_default() };
        if !raw.is_empty() {
            cx.stop_propagation();
            self.take_pictures(raw, cx);
        }
    }

    fn remember_copied(&self, cx: &mut Context<Self>) {
        let words = self.text.read(cx).selected_value().to_string();
        if !words.is_empty() {
            cx.set_global(Copied(words));
        }
    }

    /// Puts two or four stars around the selected text.
    fn mark(&mut self, sign: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| {
            let range = field.selected_range();
            let selected = field.selected_value();
            field.replace(format!("{sign}{selected}{sign}"), window, cx);
            let start = range.start + sign.len();
            field.set_selected_range(start..start + selected.len(), cx);
        });
    }

    /// Makes the signs of Markdown quiet, and shows words as they will look.
    fn style(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        if self.styled.replace(theme.is_dark) == Some(theme.is_dark) {
            return;
        }
        let decorate = |(range, look): (Range<usize>, Look)| {
            let style = HighlightStyle {
                color: match look.part {
                    Part::Words => None,
                    Part::Code => Some(theme.heading),
                    Part::Sign => Some(theme.dim),
                    Part::Link => Some(theme.accent),
                },
                font_weight: look.is_bold.then_some(FontWeight::BOLD),
                font_style: look.is_italic.then_some(FontStyle::Italic),
                strikethrough: look.is_struck.then(|| StrikethroughStyle { thickness: px(1.), color: None }),
                ..Default::default()
            };
            TextDecoration::new(range, style)
        };
        self.text.update(cx, |field, cx| {
            let decorations = looks(&field.value()).into_iter().map(decorate).collect();
            field.set_decorations(decorations, cx);
        });
    }

    pub fn draft(&self, cx: &App) -> String {
        self.text.read(cx).value().trim().to_string()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_draft("", window, cx);
    }

    /// Puts the caret at a place in the text. The field scrolls there.
    pub fn set_caret(&mut self, at: usize, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| field.set_selected_range(at..at, cx));
    }

    /// Shows words that were not sent the last time.
    pub fn go_on_with(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_draft(text, window, cx);
        self.text.update(cx, |field, cx| field.set_selected_range(text.len()..text.len(), cx));
    }

    pub fn set_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
        self.styled = None;
    }

    pub fn set_can_ask(&mut self, can_ask: bool, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.can_ask = can_ask;
        self.set_hint(if can_ask || self.purpose != Purpose::New { hint } else { "This answer is still being written…" }, window, cx);
    }

    /// Changes what the empty field says.
    pub fn set_hint(&mut self, hint: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.hint, hint) != hint {
            self.text.update(cx, |text, cx| text.set_placeholder(hint, window, cx));
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        let has_ask = !matches!(self.purpose, Purpose::Answer | Purpose::Document | Purpose::Note { can_ask: false });
        // Selected text is a question by itself. A question that is asked again may be about one.
        if self.can_ask && has_ask && (self.selection || self.purpose == Purpose::Question || self.has_content(cx)) && !self.is_busy() {
            cx.emit(Event::Ask(draft));
        }
    }

    fn note(&mut self, is_placed: bool, cx: &mut Context<Self>) {
        let text = self.draft(cx);
        if self.can_note && self.has_content(cx) && !self.is_busy() && !(is_placed && matches!(self.purpose, Purpose::Answer | Purpose::Document | Purpose::Question)) {
            cx.emit(Event::Note { text, is_placed });
        }
    }

    fn quick(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.purpose != Purpose::New || !self.has_source {
            return cx.propagate();
        }
        let key = cx.global::<Questions>().visible(self.selection).nth(index).map(|p| p.key);
        if let Some(key) = key {
            if self.can_ask {
                cx.emit(Event::Quick(key, self.draft(cx)));
            }
        } else {
            cx.propagate();
        }
    }

    fn react(&mut self, key: &'static str, cx: &mut Context<Self>) {
        if self.selection && self.can_note && self.text.read(cx).value().is_empty() {
            cx.emit(Event::Reaction(key));
        } else {
            cx.propagate();
        }
    }

    /// A number asks a quick question while the field is empty. Otherwise it is a character like any other.
    fn number(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.text.read(cx).value().is_empty() { self.quick(index, cx) } else { cx.propagate() }
    }

    /// `is_main` is what most people want next. It is darker than the others. The accent color would make it look like a link.
    fn button(&self, id: &'static str, label: impl Into<SharedString>, key: &'static str, (is_on, is_main): (bool, bool), theme: &Theme) -> gpui::Stateful<gpui::Div> {
        let label = label.into();
        let scale = self.scale;
        let (hover, press, bold) = (theme.highlight, theme.highlight_strong, theme.heading);
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .debug_selector(|| label.to_string())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5. * scale))
            .px(px(9. * scale))
            .h(px(28. * scale))
            .rounded(px(8. * scale))
            .text_size(px(11. * scale))
            .font_weight(MEDIUM)
            .text_color(if is_main && is_on { theme.heading } else { theme.dim })
            .map(|button| if is_on { button.cursor_pointer().hover(move |style| style.bg(hover).text_color(bold)).active(move |style| style.bg(press)) } else { button.opacity(0.5) })
            .child(div().min_w_0().truncate().child(label))
            .child(key_hint(key, scale, theme).debug_selector(|| format!("key: {key}")))
    }
}

impl Composer {
    /// The pictures below the text, each with a button that takes it away.
    fn strip(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<Div> {
        let scale = self.scale;
        let picture = |(index, picture): (usize, &Picture)| {
            let remove = div()
                .id(("remove-picture", index))
                .role(gpui::Role::Button)
                .aria_label("Remove pasted image")
                .absolute()
                .top(px(-5. * scale))
                .right(px(-5. * scale))
                .size(px(20. * scale))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.card_head)
                .border_1()
                .border_color(theme.border_strong)
                .cursor_pointer()
                .child(crate::controls::icon("close", 10. * scale, theme.heading))
                .on_click(cx.listener(move |composer, _, _, cx| {
                    composer.pictures.remove(index);
                    cx.notify();
                }));
            let shown = img(picture.preview.clone()).size_full().object_fit(ObjectFit::Cover).rounded(px(8. * scale));
            div().relative().flex_none().w(px(58. * scale)).h(px(50. * scale)).rounded(px(8. * scale)).border_1().border_color(theme.border).child(shown).child(remove)
        };
        (!self.pictures.is_empty()).then(|| div().flex().gap(px(8. * scale)).px(px(16. * scale)).pt(px(6. * scale)).pb(px(8. * scale)).children(self.pictures.iter().enumerate().map(picture)))
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<Theme>();
        self.style(&theme, cx);
        let scale = self.scale;
        let has_draft = self.has_content(cx) || self.is_busy();
        let is_focused = self.focus_handle(cx).contains_focused(window, cx);
        self.text.update(cx, |text, _| {
            text.set_editor_style(InputEditorStyle { foreground: theme.text, muted_foreground: theme.dim, selection: theme.highlight_strong, caret: theme.accent, ..Default::default() })
        });
        let (edge, line, radius) = match self.place {
            Place::Alone => (if is_focused { theme.focus } else { theme.border }, px(scale), px(12. * scale)),
            Place::Card { edge, line, radius } => (edge, line, radius),
            Place::Question { radius, .. } => (theme.border, px(0.), radius),
        };
        // Clipping leaves the corners square, so the buttons have round ones that fit inside the edge.
        let buttons = div().rounded_b((radius - line).max(px(0.))).flex().gap(px(2. * scale)).p(px(5. * scale)).border_t(px(scale)).border_color(theme.border).bg(theme.text.opacity(0.025));
        let is_new = self.purpose == Purpose::New;
        let offers_quick = is_new && !has_draft && (self.selection || self.has_source && cx.global::<Questions>().visible(false).next().is_some());
        let can_keep = has_draft && !self.is_busy();
        // Quick questions start at the left, under the text. What sends the text stands at the right, however wide the field is.
        let buttons = if offers_quick {
            let quick = cx.global::<Questions>().visible(self.selection).enumerate().map(|(index, preset)| {
                self.button(preset.key, preset.label.clone(), ["1", "2", "3"][index], (self.can_ask, false), &theme)
                    .max_w_full()
                    .overflow_hidden()
                    .tooltip(tip(preset.instruction.clone()))
                    .on_click(cx.listener(move |composer, _, _, cx| composer.quick(index, cx)))
            });
            let thumb = |(key, glyph, _): (&'static str, &'static str, _)| {
                let (arrow, name) = if key == "up" { ("↑", "Thumbs up") } else { ("↓", "Thumbs down") };
                self.button(key, glyph, arrow, (self.can_note, false), &theme).aria_label(name).on_click(cx.listener(move |composer, _, _, cx| composer.react(key, cx)))
            };
            buttons.flex_wrap().children(quick).when(self.selection, |buttons| buttons.child(div().ml_auto().flex().gap(px(2. * scale)).children(THUMBS.map(thumb))))
        } else {
            let note = |label: &'static str, is_on: bool, is_main: bool, hint: &'static str| self.button("note", label, "↵", (is_on, is_main), &theme).tooltip(tip(hint)).on_click(cx.listener(|composer, _, _, cx| composer.note(false, cx)));
            let ask = |label: &'static str, is_on: bool, is_main: bool, hint: &'static str| self.button("ask", label, "⌘↵", (is_on, is_main), &theme).tooltip(tip(hint)).on_click(cx.listener(|composer, _, _, cx| composer.ask(cx)));
            let buttons = buttons.justify_end();
            match self.purpose {
                Purpose::Question => buttons.child(ask("Rewrite", self.can_ask, true, "Rewrite the answer (Command+Enter)")),
                Purpose::Answer => buttons.child(note("Save", can_keep, true, "Save as a new version (Enter)")),
                Purpose::Document => buttons.child(note("Save", can_keep, true, "Save document (Enter)")),
                Purpose::Note { can_ask } => {
                    let save = note("Save", can_keep, true, "Save note (Enter)");
                    buttons.when(can_ask, |buttons| buttons.child(ask("Ask", self.can_ask && can_keep, false, "Ask (Command+Enter)"))).child(save)
                }
                Purpose::New => {
                    let hint = if self.can_note { "Save note (Enter)" } else { "You can ask about this selection, but you can't add a note." };
                    buttons.child(note("Note", can_keep && self.can_note, false, hint)).child(ask("Ask", self.can_ask && can_keep, true, "Ask (Command+Enter)"))
                }
            }
        };
        let this = cx.entity();
        let editor = gpui::font(WRITING_FONT.name());
        let text = div().flex_1().font(editor.clone()).text_color(theme.text).child(Textarea::new(&self.text));
        let text = if self.purpose.is_text() {
            text.px(px(16. * scale)).py(px(14. * scale)).text_size(px(13. * scale * self.letters)).line_height(px(EDIT_LINE * scale * self.letters))
        } else {
            text.px(px(14. * scale)).py(px(11. * scale)).text_size(px(13. * scale * self.letters)).line_height(px(19.5 * scale * self.letters))
        };
        let field = div()
            .relative()
            .w_full()
            .key_context(if self.selection { "Composer Passage" } else { "Composer" })
            .on_action(cx.listener(|composer, _: &PlaceNote, _, cx| composer.note(true, cx)))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(Event::Close)))
            .capture_action(cx.listener(Self::paste))
            .capture_action(cx.listener(|composer, _: &Copy, _, cx| composer.remember_copied(cx)))
            .capture_action(cx.listener(|composer, _: &Cut, _, cx| composer.remember_copied(cx)))
            .when(self.takes != Pictures::Ignored, |field| {
                field.on_drop(cx.listener(|composer, paths: &ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    composer.take_pictures(pictures::in_files(paths.paths()), cx);
                }))
            })
            .when(self.purpose != Purpose::Question, |field| {
                field.on_action(cx.listener(|composer, _: &Bold, window, cx| composer.mark("**", window, cx))).on_action(cx.listener(|composer, _: &Italic, window, cx| composer.mark("*", window, cx)))
            })
            .on_action(cx.listener(|composer, _: &First, _, cx| composer.number(0, cx)))
            .on_action(cx.listener(|composer, _: &Second, _, cx| composer.number(1, cx)))
            .on_action(cx.listener(|composer, _: &Third, _, cx| composer.number(2, cx)))
            .on_action(cx.listener(|composer, _: &ThumbsUp, _, cx| composer.react("up", cx)))
            .on_action(cx.listener(|composer, _: &ThumbsDown, _, cx| composer.react("down", cx)))
            .font_family(SharedString::from(".SystemUIFont"));
        let measure = canvas(
            move |area, window, cx| {
                // What stands around the field depends on its height, so a new one needs another frame.
                if this.update(cx, |composer, _| std::mem::replace(&mut composer.height, area.size.height)) != area.size.height {
                    window.request_animation_frame();
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        if let Place::Question { left, top, width, .. } = self.place {
            let words = div()
                .absolute()
                .left(left)
                .top(top)
                .w(width)
                .block_mouse_except_scroll()
                .font(editor)
                .text_size(px(QUESTION * scale * self.letters))
                .line_height(px(QUESTION * PLAIN_LINE * scale * self.letters))
                .text_color(theme.text)
                .child(Textarea::new(&self.text))
                .child(measure);
            return field.h_full().overflow_hidden().child(words).child(div().absolute().bottom_0().w_full().occlude().bg(theme.card).rounded_b(radius).child(buttons));
        }
        field
            .map(|field| if self.passes_scroll { field.block_mouse_except_scroll() } else { field.occlude() })
            .bg(if matches!(self.purpose, Purpose::Answer | Purpose::Document) { theme.card } else if self.least > 0. { theme.note } else { theme.bar })
            .border(line)
            .border_color(edge)
            .map(|field| if self.place == Place::Alone { field.rounded(radius) } else { field.border_t(px(0.)).rounded_b(radius) })
            .overflow_hidden()
            .min_h(px(self.least * scale))
            .flex()
            .flex_col()
            .child(text)
            .children(self.strip(&theme, cx))
            .child(buttons)
            .child(measure)
    }
}
