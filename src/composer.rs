//! The field in which a person writes a question or a note, with the buttons below it.

use crate::{settings::questions::{Questions, THUMBS}, theme::Theme};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, actions, canvas, div, prelude::FluentBuilder, px,
};
use gpui_base::input::{InputEditorStyle, InputEvent, Textarea, TextareaState};

actions!(composer, [PlaceNote, Close, First, Second, Third, ThumbsUp, ThumbsDown]);

/// Keys that mean something else in this field than in other fields. Bound after the ones of `gpui_base`, they come first.
pub fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Composer > Input");
    vec![
        KeyBinding::new("cmd-shift-enter", PlaceNote, FIELD),
        KeyBinding::new("escape", Close, Some("Composer")),
        KeyBinding::new("1", First, FIELD),
        KeyBinding::new("2", Second, FIELD),
        KeyBinding::new("3", Third, FIELD),
        KeyBinding::new("up", ThumbsUp, Some("Passage > Input")),
        KeyBinding::new("down", ThumbsDown, Some("Passage > Input")),
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ask(String),
    /// A note on the text, or beside the card when it is placed.
    Note { text: String, is_placed: bool },
    /// A quick question by its key, with what the person wrote.
    Quick(&'static str, String),
    Reaction(&'static str),
    Close,
    /// The keyboard went elsewhere.
    Left,
}

pub struct Composer {
    text: Entity<TextareaState>,
    /// Everything is this much larger, to match the zoom of the canvas.
    pub scale: f32,
    /// Whether the document is complete, so that questions about it make sense.
    can_ask: bool,
    pub selection: bool,
    /// Whether it holds a note and not a question about something. Then it offers only to keep the note, or to ask it if `has_ask`.
    is_note: bool,
    has_ask: bool,
    /// How tall it was when it was last shown.
    pub height: Pixels,
    _events: Subscription,
}

impl EventEmitter<Event> for Composer {}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.text.focus_handle(cx)
    }
}

impl Composer {
    pub fn new(rows: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, rows).submit_on_enter(true).placeholder("Ask or note…"));
        let events = cx.subscribe(&text, |composer: &mut Self, _, event, cx| match event {
            InputEvent::PressEnter { shift: true, .. } => {}
            InputEvent::PressEnter { secondary: true, .. } => composer.ask(cx),
            InputEvent::PressEnter { .. } => composer.note(false, cx),
            InputEvent::Change => cx.notify(),
            InputEvent::Blur => cx.emit(Event::Left),
            InputEvent::Focus => {}
        });
        Self { text, scale: 1., can_ask: true, selection: false, is_note: false, has_ask: true, height: px(0.), _events: events }
    }

    /// A field that holds the words of a note.
    pub fn for_note(text: &str, rows: usize, has_ask: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut composer = Composer::new(rows, window, cx);
        (composer.is_note, composer.has_ask) = (true, has_ask);
        composer.set_draft(text, window, cx);
        composer.text.update(cx, |field, cx| field.set_selected_range(text.len()..text.len(), cx));
        composer
    }

    pub fn draft(&self, cx: &App) -> String {
        self.text.read(cx).value().trim().to_string()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_draft("", window, cx);
    }

    pub fn set_draft(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |field, cx| field.set_value(text.to_owned(), window, cx));
    }

    pub fn set_can_ask(&mut self, can_ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.can_ask, can_ask) != can_ask {
            let hint = if can_ask { "Ask or note…" } else { "This answer is still being written…" };
            self.text.update(cx, |text, cx| text.set_placeholder(hint, window, cx));
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if self.can_ask && self.has_ask && !draft.is_empty() {
            cx.emit(Event::Ask(draft));
        }
    }

    fn note(&mut self, is_placed: bool, cx: &mut Context<Self>) {
        let text = self.draft(cx);
        if !text.is_empty() && !(self.is_note && is_placed) {
            cx.emit(Event::Note { text, is_placed });
        }
    }

    fn quick(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.is_note {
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
        if self.selection && self.text.read(cx).value().is_empty() {
            cx.emit(Event::Reaction(key));
        } else {
            cx.propagate();
        }
    }

    /// A number asks a quick question while the field is empty. Otherwise it is a character like any other.
    fn number(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.text.read(cx).value().is_empty() { self.quick(index, cx) } else { cx.propagate() }
    }

    fn button(&self, id: &'static str, label: impl Into<SharedString>, key: &'static str, is_on: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
        let label = label.into();
        let scale = self.scale;
        let (hover, press, bold) = (theme.highlight, theme.highlight_strong, theme.heading);
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label.clone())
            .flex()
            .items_center()
            .justify_center()
            .gap(px(5. * scale))
            .px(px(9. * scale))
            .h(px(28. * scale))
            .rounded(px(8. * scale))
            .text_size(px(11. * scale))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.dim)
            .map(|button| if is_on { button.cursor_pointer().hover(move |style| style.bg(hover).text_color(bold)).active(move |style| style.bg(press)) } else { button.opacity(0.5) })
            .child(label)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .min_w(px(16. * scale))
                    .h(px(16. * scale))
                    .px(px(4. * scale))
                    .rounded(px(4. * scale))
                    .bg(theme.text.opacity(0.08))
                    .text_size(px(9. * scale))
                    .text_color(theme.faint)
                    .child(key),
            )
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<Theme>();
        let scale = self.scale;
        let has_draft = !self.draft(cx).is_empty();
        let is_focused = self.focus_handle(cx).contains_focused(window, cx);
        self.text.update(cx, |text, _| {
            text.set_editor_style(InputEditorStyle { foreground: theme.text, muted_foreground: theme.faint, selection: theme.highlight_strong, caret: theme.heading, ..Default::default() })
        });
        let buttons = div().flex().gap(px(2. * scale)).p(px(5. * scale)).border_t(px(scale)).border_color(theme.border).bg(theme.text.opacity(0.025));
        let buttons = if has_draft || self.is_note {
            buttons
                .child(self.button("note", "Note", "↵", has_draft, &theme).flex_1().on_click(cx.listener(|composer, _, _, cx| composer.note(false, cx))))
                .when(self.has_ask, |buttons| buttons.child(self.button("ask", "Ask", "⌘↵", self.can_ask && has_draft, &theme).flex_1().on_click(cx.listener(|composer, _, _, cx| composer.ask(cx)))))
        } else {
            let presets = cx.global::<Questions>();
            buttons.flex_wrap().justify_between().children(presets.visible(self.selection).enumerate().map(|(index, preset)| {
                let key = preset.key;
                self.button(key, preset.label.clone(), ["1", "2", "3"][index], self.can_ask, &theme)
                    .max_w_full().overflow_hidden().on_click(cx.listener(move |composer, _, _, cx| composer.quick(index, cx)))
            })).when(self.selection, |buttons| buttons.children(THUMBS.map(|(key,glyph,_)| {
                self.button(key, glyph, if key=="up" {"↑"} else {"↓"}, true, &theme)
                    .aria_label(if key=="up" {"Thumbs up"} else {"Thumbs down"})
                    .on_click(cx.listener(move |composer, _, _, cx| composer.react(key, cx)))
            })))
        };
        let this = cx.entity();
        div()
            .relative()
            .w_full()
            .occlude()
            .key_context(if self.selection { "Composer Passage" } else { "Composer" })
            .on_action(cx.listener(|composer, _: &PlaceNote, _, cx| composer.note(true, cx)))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(Event::Close)))
            .on_action(cx.listener(|composer, _: &First, _, cx| composer.number(0, cx)))
            .on_action(cx.listener(|composer, _: &Second, _, cx| composer.number(1, cx)))
            .on_action(cx.listener(|composer, _: &Third, _, cx| composer.number(2, cx)))
            .on_action(cx.listener(|composer, _: &ThumbsUp, _, cx| composer.react("up", cx)))
            .on_action(cx.listener(|composer, _: &ThumbsDown, _, cx| composer.react("down", cx)))
            .bg(theme.bar)
            .border(px(scale))
            .border_color(if is_focused { theme.focus } else { theme.border })
            .rounded(px(12. * scale))
            .overflow_hidden()
            .font_family(SharedString::from(".SystemUIFont"))
            .child(div().px(px(14. * scale)).py(px(11. * scale)).text_size(px(13. * scale)).line_height(px(19.5 * scale)).text_color(theme.text).child(Textarea::new(&self.text)))
            .child(buttons)
            .child(canvas(move |area, _, cx| this.update(cx, |composer, _| composer.height = area.size.height), |_, _, _, _| {}).absolute().size_full())
    }
}
