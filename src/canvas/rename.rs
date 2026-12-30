//! Changes the title of a card where it stands.

use super::Canvas;
use crate::{book::Update, theme::Theme};
use gpui::{AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, Point, Pixels, Styled, Subscription, Window, actions, div, px};
use gpui_base::input::{Input, InputEditorStyle, InputEvent, InputState};

actions!(rename, [KeepTitle]);

pub(super) fn keys() -> Vec<KeyBinding> {
    vec![KeyBinding::new("escape", KeepTitle, Some("Title"))]
}

pub(super) struct Rename {
    card: String,
    field: Entity<InputState>,
    _events: Subscription,
}

impl Rename {
    pub(super) fn card(&self) -> &str {
        &self.card
    }

    /// The card and the words in its title.
    pub(super) fn typed(&self, cx: &App) -> (String, String) {
        (self.card.clone(), self.field.read(cx).value().to_string())
    }
}

impl Canvas {
    /// Whether a point of the window is on the words of a title, and not beside them.
    pub(super) fn is_on_title(&self, card: usize, at: Point<Pixels>) -> bool {
        let (x, y) = self.camera_of(card).to_canvas(at.x.into(), at.y.into());
        let card = self.cards[card].live();
        let (title, left, top) = (&card.title, card.x + card.title_left(), card.y + 9.);
        (left..left + title.lines.first().map_or(0., |line| line.width)).contains(&x) && (top..top + title.height).contains(&y)
    }

    pub(super) fn rename(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let card = &self.cards[card];
        let title = self.book.as_ref().and_then(|book| book.node(&card.id)).map(|node| node.title.clone()).unwrap_or_default();
        let field = cx.new(|cx| InputState::new(window, cx).default_value(title));
        field.update(cx, |field, cx| field.select_all(window, cx));
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe_in(&field, window, |canvas, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                canvas.end_rename(true, window, cx);
            }
        });
        self.renaming = Some(Rename { card: card.id.clone(), field, _events: events });
        cx.notify();
    }

    pub(super) fn end_rename(&mut self, saves: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Rename { card, field, .. }) = self.renaming.take() else { return };
        if field.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
        let title = field.read(cx).value().trim().to_string();
        let system = self.system(cx);
        let (Some(index), Some(book)) = (self.index_of(&card), &mut self.book) else { return };
        if saves && !title.is_empty() && book.node(&card).is_some_and(|node| node.title != title) {
            book.update(&card, Update { title: Some(title.clone()), ..Default::default() });
            self.cards[index].change(|card| card.set_title(&title, &system));
            self.save_soon(false, cx);
        }
    }

    pub(super) fn title_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let renaming = self.renaming.as_ref().filter(|_| !self.reader.is_shown)?;
        let index = self.index_of(&renaming.card)?;
        let (card, camera) = (self.cards[index].live(), self.camera_of(index));
        let theme = *cx.global::<Theme>();
        let scale = camera.scale;
        renaming.field.update(cx, |field, _| {
            field.set_editor_style(InputEditorStyle { foreground: theme.heading, muted_foreground: theme.faint, selection: theme.highlight_strong, caret: theme.heading, ..Default::default() })
        });
        let at = camera.place(card.x + card.title_left() - 1., card.y + 6.);
        let field = div()
            .absolute()
            .left(at.x)
            .top(at.y)
            .w(px((card.w - card.title_left() - 96.) * scale))
            .h(px(23. * scale))
            .occlude()
            .key_context("Title")
            .on_action(cx.listener(|canvas, _: &KeepTitle, window, cx| canvas.end_rename(false, window, cx)))
            .bg(if card.is_note { theme.note_head } else { theme.card_head })
            .font_family(".SystemUIFont")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(11.5 * scale))
            .line_height(px(23. * scale))
            .text_color(theme.heading)
            .child(Input::new(&renaming.field));
        Some(field.into_any_element())
    }
}
