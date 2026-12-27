//! The field in which a person writes a question or a note, with the buttons below it.

use crate::{hole::LENSES, theme::Theme};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Window, actions, canvas, div, prelude::FluentBuilder, px,
};
use gpui_base::input::{InputEditorStyle, InputEvent, Textarea, TextareaState};

actions!(composer, [PlaceNote, Close, First, Second, Third]);

/// Keys that mean something else in this field than in other fields. Bound after the ones of `gpui_base`, they come first.
pub fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Composer > Input");
    vec![
        KeyBinding::new("cmd-shift-enter", PlaceNote, FIELD),
        KeyBinding::new("escape", Close, Some("Composer")),
        KeyBinding::new("1", First, FIELD),
        KeyBinding::new("2", Second, FIELD),
        KeyBinding::new("3", Third, FIELD),
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Ask(String),
    /// A note on the text, or beside the card when it is placed.
    Note { text: String, is_placed: bool },
    /// A quick question by its key, with what the person wrote.
    Quick(&'static str, String),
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
        Self { text, scale: 1., can_ask: true, height: px(0.), _events: events }
    }

    pub fn draft(&self, cx: &App) -> String {
        self.text.read(cx).value().trim().to_string()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.set_value("", window, cx));
    }

    pub fn set_can_ask(&mut self, can_ask: bool, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.can_ask, can_ask) != can_ask {
            let hint = if can_ask { "Ask or note…" } else { "This answer is still being written…" };
            self.text.update(cx, |text, cx| text.set_placeholder(hint, window, cx));
        }
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let draft = self.draft(cx);
        if self.can_ask && !draft.is_empty() {
            cx.emit(Event::Ask(draft));
        }
    }

    fn note(&mut self, is_placed: bool, cx: &mut Context<Self>) {
        let text = self.draft(cx);
        if !text.is_empty() {
            cx.emit(Event::Note { text, is_placed });
        }
    }

    fn quick(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.can_ask {
            cx.emit(Event::Quick(LENSES[index].0, self.draft(cx)));
        }
    }

    /// A number asks a quick question while the field is empty. Otherwise it is a character like any other.
    fn number(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.text.read(cx).value().is_empty() { self.quick(index, cx) } else { cx.propagate() }
    }

    fn button(&self, id: &'static str, label: &'static str, key: &'static str, is_on: bool, theme: &Theme) -> gpui::Stateful<gpui::Div> {
        let scale = self.scale;
        let (hover, press, bold) = (theme.highlight, theme.highlight_strong, theme.heading);
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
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
        let buttons = if has_draft {
            buttons
                .child(self.button("note", "Note", "↵", true, &theme).flex_1().on_click(cx.listener(|composer, _, _, cx| composer.note(false, cx))))
                .child(self.button("ask", "Ask", "⌘↵", self.can_ask, &theme).flex_1().on_click(cx.listener(|composer, _, _, cx| composer.ask(cx))))
        } else {
            buttons.justify_between().children(LENSES.iter().enumerate().map(|(index, (key, label, _))| {
                self.button(key, label, ["1", "2", "3"][index], self.can_ask, &theme).on_click(cx.listener(move |composer, _, _, cx| composer.quick(index, cx)))
            }))
        };
        let this = cx.entity();
        div()
            .relative()
            .w_full()
            .occlude()
            .key_context("Composer")
            .on_action(cx.listener(|composer, _: &PlaceNote, _, cx| composer.note(true, cx)))
            .on_action(cx.listener(|_, _: &Close, _, cx| cx.emit(Event::Close)))
            .on_action(cx.listener(|composer, _: &First, _, cx| composer.number(0, cx)))
            .on_action(cx.listener(|composer, _: &Second, _, cx| composer.number(1, cx)))
            .on_action(cx.listener(|composer, _: &Third, _, cx| composer.number(2, cx)))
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
