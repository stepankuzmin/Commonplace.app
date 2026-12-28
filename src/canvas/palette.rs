//! The search over all documents of a book, with commands for the canvas. Command-F and Command-K open and close it everywhere.

use super::{Canvas, card::Card, fold};
use crate::{controls, search, settings::questions::Questions, theme::Theme};
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, HighlightStyle, InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, ScrollHandle, StatefulInteractiveElement,
    Styled, StyledText, Subscription, Window, actions, div, point, prelude::FluentBuilder, px, svg,
};
use gpui_base::input::{Input, InputEvent, InputState};

actions!(palette, [Toggle, Next, Last, Choose, Close]);

pub(super) fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Palette > Input");
    vec![
        KeyBinding::new("cmd-f", Toggle, None),
        KeyBinding::new("cmd-f", Toggle, Some("Input")),
        KeyBinding::new("cmd-k", Toggle, None),
        KeyBinding::new("cmd-k", Toggle, Some("Input")),
        KeyBinding::new("ctrl-k", Toggle, None),
        KeyBinding::new("ctrl-k", Toggle, Some("Input")),
        KeyBinding::new("down", Next, FIELD),
        KeyBinding::new("up", Last, FIELD),
        KeyBinding::new("enter", Choose, FIELD),
        KeyBinding::new("escape", Close, FIELD),
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum Command {
    Note,
    Fit,
    Tidy,
    Settings,
}

#[derive(Clone)]
enum Found {
    Card(String),
    Command(Command, &'static str, Option<&'static str>),
}

pub(super) struct Palette {
    field: Entity<InputState>,
    words: Vec<String>,
    found: Vec<Found>,
    chosen: usize,
    rows: ScrollHandle,
    _events: Subscription,
}

impl Canvas {
    pub(super) fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return self.close_palette(window, cx);
        }
        if self.book.is_none() {
            return;
        }
        (self.popup, self.card_menu) = (None, None);
        self.close_note(true, window, cx);
        let theme = *cx.global::<Theme>();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder("Search this book…"));
        controls::bare_field(&field, &theme, cx);
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe(&field, |canvas, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                canvas.search(cx);
            }
        });
        self.palette = Some(Palette { field, words: vec![], found: vec![], chosen: 0, rows: ScrollHandle::new(), _events: events });
        self.search(cx);
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let (Some(palette), Some(book)) = (&mut self.palette, &self.book) else { return };
        palette.words = search::words(palette.field.read(cx).value().as_ref());
        let documents = self.cards.iter().filter_map(|card| book.node(&card.id).map(|node| (node, card.words(node))));
        palette.found = search::find(&palette.words, documents).into_iter().map(|id| Found::Card(id.to_string())).collect();
        let canvas = [(Command::Note, "New note", None), (Command::Fit, "Zoom to fit", None), (Command::Tidy, "Tidy up layout", Some("T"))];
        let commands = canvas.into_iter().filter(|_| !self.reader.is_shown).chain([(Command::Settings, "Open settings", None)]);
        palette.found.extend(commands.filter(|(_, name, _)| search::has_all(&palette.words, name)).map(|(command, name, key)| Found::Command(command, name, key)));
        palette.chosen = 0;
        palette.rows.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn found_cards(&self) -> Vec<&str> {
        let found = self.palette.as_ref().map_or(&[][..], |palette| &palette.found);
        found.iter().filter_map(|found| if let Found::Card(id) = found { Some(id.as_str()) } else { None }).collect()
    }

    fn step_palette(&mut self, by: isize, cx: &mut Context<Self>) {
        let Some(palette) = &mut self.palette else { return };
        palette.chosen = palette.chosen.saturating_add_signed(by).min(palette.found.len().saturating_sub(1));
        palette.rows.scroll_to_item(palette.chosen);
        cx.notify();
    }

    fn choose_found(&mut self, is_keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.palette.as_ref().and_then(|palette| palette.found.get(palette.chosen)).cloned() else { return };
        self.close_palette(window, cx);
        match found {
            Found::Command(Command::Note, ..) => self.start_note_in_the_middle(window, cx),
            Found::Command(Command::Fit, ..) => self.show_all(true, cx),
            Found::Command(Command::Tidy, ..) => self.tidy(true, cx),
            Found::Command(Command::Settings, ..) => self.toggle_settings(window, cx),
            Found::Card(id) => {
                let Some(card) = self.index_of(&id) else { return };
                if self.cards[card].is_collapsed && !self.cards[card].is_note {
                    self.fold(card, fold::Scope::Card, cx);
                }
                self.go_to(card, is_keyboard, window, cx);
            }
        }
    }

    /// Shows a card where the person is: on the canvas or in the reader. A docked note is on the card it is about.
    fn go_to(&mut self, card: usize, is_instant: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.parents[card].filter(|_| self.cards[card].is_docked).unwrap_or(card);
        if self.reader.is_shown {
            self.open_in_reader(&self.cards[shown].id.clone(), window, cx);
        } else {
            // A note opens at its dot, so the dot must be there at once.
            self.dive_to(shown, is_instant || shown != card, cx);
        }
        self.engage(shown, cx);
        if shown != card {
            self.open_note(card, true, false, window, cx);
        }
    }

    pub(super) fn palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let theme = *cx.global::<Theme>();
        let key = |key: &'static str| div().flex_shrink_0().px(px(6.)).py(px(2.)).rounded(px(4.)).bg(theme.text.opacity(0.08)).text_size(px(9.5)).font_weight(FontWeight::MEDIUM).text_color(theme.faint).child(key);
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(15.))
            .py(px(13.))
            .child(svg().path("search").size(px(15.)).flex_shrink_0().text_color(theme.faint))
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(Input::new(&palette.field)))
            .child(key("esc"));
        let rows = palette.found.iter().enumerate().map(|(at, found)| {
            let is_chosen = at == palette.chosen;
            let row = div().id(("found", at)).role(gpui::Role::ListBoxOption).aria_selected(is_chosen).px(px(10.)).py(px(8.)).rounded(px(8.)).cursor_pointer().when(is_chosen, |row| row.bg(theme.highlight).aria_active_descendant());
            let title = div().flex().items_center().gap(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).text_color(theme.heading);
            let name = |name: String| div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name);
            let row = match found {
                Found::Command(_, label, shortcut) => row.aria_label(*label).child(title.justify_between().child(name(label.to_string())).children(shortcut.map(key))),
                Found::Card(id) => {
                    let label = self.title_of(id);
                    let card = self.index_of(id).map(|card| &self.cards[card]);
                    let title = title.when(card.is_some_and(|card| card.is_pending), |title| title.child(div().flex_shrink_0().text_size(px(10.5)).text_color(theme.accent).child("writing…")));
                    row.aria_label(label.clone()).child(title.child(name(label)).children(self.badge(id, &theme, cx))).children(card.map(|card| self.snippet(card, &palette.words, &theme)))
                }
            };
            row.on_mouse_move(cx.listener(move |canvas, _, _, cx| {
                if let Some(palette) = canvas.palette.as_mut().filter(|palette| palette.chosen != at) {
                    palette.chosen = at;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |canvas, event: &gpui::ClickEvent, window, cx| {
                if let Some(palette) = &mut canvas.palette {
                    palette.chosen = at;
                }
                canvas.choose_found(event.is_keyboard(), window, cx);
            }))
        });
        let is_empty = palette.found.is_empty();
        let list = div()
            .id("found")
            .role(gpui::Role::ListBox)
            .aria_label("Search results")
            .track_scroll(&palette.rows)
            .overflow_y_scroll()
            .max_h(px(340.))
            .p(px(6.))
            .border_t_1()
            .border_color(theme.border)
            .children(rows)
            .when(is_empty, |list| list.child(div().px(px(12.)).pt(px(18.)).pb(px(14.)).text_center().text_size(px(12.)).text_color(theme.faint).child("Nothing in this book matches that.")));
        let width = (f32::from(self.area.size.width) * 0.92).min(560.);
        let panel = div()
            .id("palette")
            .role(gpui::Role::Dialog)
            .aria_label("Search this book")
            .key_context("Palette")
            .on_action(cx.listener(|canvas, _: &Next, _, cx| canvas.step_palette(1, cx)))
            .on_action(cx.listener(|canvas, _: &Last, _, cx| canvas.step_palette(-1, cx)))
            .on_action(cx.listener(|canvas, _: &Choose, window, cx| canvas.choose_found(true, window, cx)))
            .on_action(cx.listener(|canvas, _: &Close, window, cx| canvas.close_palette(window, cx)))
            .occlude()
            .w(px(width))
            .mt(self.area.size.height * 0.13)
            .bg(theme.bar)
            .border_1()
            .border_color(theme.border)
            .rounded(px(12.))
            .shadow_xl()
            .overflow_hidden()
            .text_color(theme.text)
            .font_family(".SystemUIFont")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(head)
            .child(list);
        let backdrop = div().absolute().inset_0().occlude().flex().justify_center().items_start().bg(theme.background.opacity(0.35));
        Some(backdrop.on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_palette(window, cx))).child(panel).into_any_element())
    }

    /// The name of the quick question that a document answers.
    fn badge(&self, id: &str, theme: &Theme, cx: &Context<Self>) -> Option<gpui::Div> {
        let node = self.book.as_ref()?.node(id)?;
        let key = node.origin["lens"].as_str().filter(|key| !key.is_empty())?;
        let label = cx.global::<Questions>().find(!node.is_followup(), key).map_or(key.to_string(), |question| question.label.clone());
        let pill = div().flex_shrink_0().px(px(8.)).py(px(1.5)).rounded_full().border_1().border_color(theme.accent.opacity(0.3)).bg(theme.accent.opacity(0.07));
        Some(pill.text_size(px(9.5)).line_height(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.accent).child(label.to_uppercase()))
    }

    fn snippet(&self, card: &Card, words: &[String], theme: &Theme) -> gpui::Div {
        let parts = self.book.as_ref().and_then(|book| book.node(&card.id)).map(|node| search::snippet(words, node, card.words(node))).unwrap_or_default();
        let (mut text, mut marks) = (String::new(), vec![]);
        for (part, is_match) in parts {
            let start = text.len();
            text += &part.replace(['\n', '\r'], " ");
            marks.extend(is_match.then(|| (start..text.len(), HighlightStyle { color: Some(theme.heading), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() })));
        }
        div().mt(px(3.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(theme.dim).child(StyledText::new(text).with_highlights(marks))
    }
}
