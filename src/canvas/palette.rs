//! One field for everything: the documents of the canvas, and every command that works at the moment. Shift-Command-P starts with the commands, Command-F with the documents.

use super::{
    CanvasView, Part,
    card::{Card, Tail},
    commands::{Alone, EditAnswer, EditQuestion, Help, LastMark, NewNote, NextMark, Rewrite, RewriteBranch, Source, StopAnswer, ToggleMinimap, ZoomToFit},
    fold,
    keys::{Branch, Delete, Collapse, Left, OpenMark, Right},
    menu::Item,
    note,
    shortcuts::{joined, keys_of},
    toast, versions,
};
use crate::{composer, controls, menu_bar, search, settings::{access::{self, Access, Kind}, questions::Questions}, text::markdown::ParsedText, theme::{MEDIUM, Theme}};
use gpui::{
    Action, AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, HighlightStyle, InteractiveElement, IntoElement, KeyBinding, KeyDownEvent, MenuItem, MouseButton, ParentElement, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, StyledText, Subscription, WeakFocusHandle, Window, actions, div, point, prelude::FluentBuilder, px, svg,
};
use gpui_base::input::{Copy, Cut, Input, InputEvent, InputState, Paste, Redo, SelectAll, Undo};
use std::rc::Rc;

actions!(palette, [Find, Commands, Next, Last, Choose, Close]);

pub(super) fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Palette > Input");
    vec![
        KeyBinding::new("cmd-shift-p", Commands, None),
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("cmd-f", Find, Some("Input")),
        KeyBinding::new("down", Next, FIELD),
        KeyBinding::new("up", Last, FIELD),
        KeyBinding::new("enter", Choose, FIELD),
        KeyBinding::new("escape", Close, FIELD),
    ]
}

/// Commands of one place that are not in the menu bar.
const OF_PLACES: [(&str, &dyn Action); 17] = [
    ("Stop Answer", &StopAnswer),
    ("Ask About Note", &note::Ask),
    ("Edit Note", &note::Edit),
    ("Place Note on Canvas View", &note::Place),
    ("Delete Note", &note::Delete),
    ("Bold", &composer::Bold),
    ("Italic", &composer::Italic),
    ("Open Highlight", &OpenMark),
    ("Next Highlight", &NextMark),
    ("Previous Highlight", &LastMark),
    ("Go to Source", &Source),
    ("Next Document", &Right),
    ("Previous Document", &Left),
    ("Read Alone", &Alone),
    ("New Note", &NewNote),
    ("Toggle Minimap", &ToggleMinimap),
    ("Zoom to Fit", &ZoomToFit),
];

/// What the list starts with.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lead {
    Commands,
    Documents,
}

#[derive(Clone)]
struct Command {
    name: SharedString,
    /// Other words that find it.
    also: &'static str,
    keys: String,
    deletes: bool,
    keeps_editor: bool,
    run: toast::Action,
}

#[derive(Clone)]
enum Found {
    Card(String),
    Command(Command),
}

pub(super) struct Palette {
    lead: Lead,
    field: Entity<InputState>,
    pub(super) words: Vec<String>,
    /// Everything that could be done when the palette was opened.
    commands: Vec<Command>,
    /// What had the keyboard then. The commands are about it.
    pub(super) before: Option<WeakFocusHandle>,
    found: Vec<Found>,
    chosen: usize,
    rows: ScrollHandle,
    _events: Subscription,
}

/// Writes the words of a button as the menu bar of macOS writes its items.
fn titled(label: &str) -> String {
    let word = |word: &str| match word {
        "as" | "on" | "or" | "to" => word.to_string(),
        _ => word[..1].to_uppercase() + &word[1..],
    };
    label.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

impl CanvasView {
    pub(super) fn toggle_palette(&mut self, lead: Lead, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.as_ref().is_some_and(|palette| palette.lead == lead) {
            return self.close_palette(window, cx);
        }
        let hint = match lead {
            Lead::Commands => "Search commands and documents…",
            Lead::Documents => "Search this canvas…",
        };
        if let Some(palette) = &mut self.palette {
            palette.lead = lead;
            palette.field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
            return self.search(cx);
        }
        if self.canvas.is_none() && lead == Lead::Documents {
            return;
        }
        self.close_shortcuts(window, cx);
        let before = window.focused(cx).map(|focus| focus.downgrade());
        let commands = self.commands_now(window, cx);
        self.card_menu = None;
        self.close_versions(window, cx);
        let theme = *cx.global::<Theme>();
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        controls::bare_field(&field, &theme, cx);
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe(&field, |canvas_view, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                canvas_view.search(cx);
            }
        });
        self.palette = Some(Palette { lead, field, words: vec![], commands, before, found: vec![], chosen: 0, rows: ScrollHandle::new(), _events: events });
        self.search(cx);
    }

    /// A letter that is typed where nobody writes starts a search.
    pub(super) fn type_to_search(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (held, typed) = (event.keystroke.modifiers, event.keystroke.key_char.clone().unwrap_or_default());
        if held.platform || held.control || held.alt || held.function || !typed.chars().all(char::is_alphanumeric) || typed.is_empty() {
            return;
        }
        cx.stop_propagation();
        self.toggle_palette(if self.canvas.is_some() { Lead::Documents } else { Lead::Commands }, window, cx);
        if let Some(palette) = &self.palette {
            palette.field.clone().update(cx, |field, cx| field.insert(typed, window, cx));
            self.search(cx);
        }
    }

    pub(super) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(palette) = self.palette.take() {
            self.give_back(palette.before, window, cx);
            cx.notify();
        }
    }

    /// Everything that can be done now: what belongs to the place of the keyboard, then to the card, then to the app.
    fn commands_now(&self, window: &Window, cx: &mut Context<Self>) -> Vec<Command> {
        // Behind a dialog, neither the card nor the canvas view can be used.
        let is_behind = self.is_behind();
        let of_action = |name: SharedString, action: Box<dyn Action>| {
            let is_here = window.is_action_available(&*action, cx);
            // In a field in the canvas view, the commands of the canvas view are still at hand.
            if !is_here && (is_behind || !window.is_action_available_in(&*action, &self.focus, cx)) {
                return None;
            }
            let (keys, is_help) = (joined(&keys_of(&[&*action], cx)), action.partial_eq(&Help));
            let deletes = action.partial_eq(&note::Delete) || action.partial_eq(&Delete);
            // Copy, Select All and Undo can belong to both the field and the canvas view.
            let editing: &[&dyn Action] = &[&composer::Bold, &composer::Italic, &Copy, &Cut, &Paste, &SelectAll, &Undo, &Redo];
            let keeps_editor = is_help || action.partial_eq(&Find) || (is_here && editing.iter().any(|edit| action.partial_eq(*edit)));
            let run = move |canvas_view: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>| {
                if !is_here {
                    window.focus(&canvas_view.focus, cx);
                }
                window.dispatch_action(action.boxed_clone(), cx);
            };
            let also = if is_help { "hotkeys" } else { "" };
            Some(Command { name, also, keys, deletes, keeps_editor, run: Rc::new(run) })
        };
        let of_places = OF_PLACES.iter().filter(|_| !is_behind);
        let mut commands: Vec<Command> = of_places.filter_map(|(name, action)| of_action((*name).into(), action.boxed_clone())).collect();
        if let Some(card) = self.selected_card().filter(|_| !is_behind) {
            commands.extend(self.commands_of_card(card, cx));
        }
        commands.extend(self.commands_about_the_web(cx));
        let mut menus: Vec<_> = menu_bar::menus(&self.shown(cx)).into_iter().collect();
        // The menu with the name of the app has what is needed least.
        menus.rotate_left(1);
        for item in menus.into_iter().flat_map(|menu| menu.items) {
            match item {
                MenuItem::Action { name, action, .. } if !action.partial_eq(&Commands) => commands.extend(of_action(name, action)),
                MenuItem::Submenu(menu) => {
                    let items = menu.items.into_iter().filter_map(|item| if let MenuItem::Action { name, action, .. } = item { Some((name, action)) } else { None });
                    commands.extend(items.filter_map(|(name, action)| of_action(format!("Open {name}").into(), action)));
                }
                _ => {}
            }
        }
        commands
    }

    /// Allows what goes to the web, or lets the app ask again.
    fn commands_about_the_web(&self, cx: &App) -> Vec<Command> {
        let command = |name: &'static str, run: toast::Action| Command { name: name.into(), also: "toggle privacy internet", keys: String::new(), deletes: false, keeps_editor: true, run };
        let access = Access::of(cx);
        let kinds = [
            (Kind::Search, "Allow Web Search Until I Quit", "Ask Before Web Search", "Web search is allowed until you quit.", "Commonplace asks before a web search."),
            (Kind::Images, "Allow Web Images Until I Quit", "Ask Before Web Images", "Web images are allowed until you quit.", "Commonplace asks before it loads web images."),
        ];
        let toggles = kinds.into_iter().map(|(kind, allow, ask, allowed, asks)| {
            let is_allowed = access.allows(kind);
            command(if is_allowed { ask } else { allow }, Rc::new(move |canvas_view: &mut CanvasView, _: &mut Window, cx: &mut Context<CanvasView>| {
                access::set(kind, !is_allowed, cx);
                canvas_view.show_toast(if is_allowed { asks } else { allowed }, cx);
            }))
        });
        toggles.collect()
    }

    /// What the card's menu and its buttons do, by the names they have there.
    fn commands_of_card(&self, card: usize, cx: &App) -> Vec<Command> {
        const BRANCH: &str = "New branch";
        const NOTE: &str = "Edit note";
        const ANSWER: &str = "Edit answer";
        const DOCUMENT: &str = "Edit document";
        let id = self.cards[card].id.clone();
        let command = |name: &str, act: fn(&mut CanvasView, usize, Option<Item>, &mut Window, &mut Context<CanvasView>), item: Option<Item>| {
            let id = id.clone();
            let run = move |canvas_view: &mut CanvasView, window: &mut Window, cx: &mut Context<CanvasView>| {
                if let Some(card) = canvas_view.index_of(&id) {
                    act(canvas_view, card, item, window, cx);
                }
            };
            let key: &[&dyn Action] = match (name, item) {
                (BRANCH, _) => &[&Branch],
                (_, Some(Item::Collapse(fold::Scope::Card))) => &[&Collapse],
                (_, Some(Item::Delete)) => &[&Delete],
                (NOTE, _) | (_, Some(Item::EditQuestion)) => &[&EditQuestion],
                (ANSWER | DOCUMENT, _) => &[&EditAnswer],
                (_, Some(Item::Again(versions::Scope::One))) => &[&Rewrite],
                (_, Some(Item::Again(versions::Scope::Branch))) => &[&RewriteBranch],
                _ => &[],
            };
            Command { name: titled(name).into(), also: "", keys: joined(&keys_of(key, cx)), deletes: item == Some(Item::Delete), keeps_editor: false, run: Rc::new(run) }
        };
        let run_item = |canvas_view: &mut CanvasView, card, item: Option<Item>, window: &mut Window, cx: &mut Context<CanvasView>| canvas_view.run_item(card, item.expect("it is given"), window, cx);
        let mut commands = vec![];
        if self.cards[card].tail_button().is_some() {
            let name = if matches!(self.cards[card].tail, Tail::Lost(_)) { "Select passage again" } else { "Retry answer" };
            commands.push(command(name, |canvas_view, card, _, window, cx| canvas_view.press_button(card, Part::Retry, true, window, cx), None));
        }
        if self.can_edit_text(card) {
            commands.push(command(if self.is_ask(card) { ANSWER } else { DOCUMENT }, |canvas_view, card, _, window, cx| canvas_view.edit_whole_answer(card, window, cx), None));
        }
        if self.reader.is_shown {
            commands.extend(self.question_items(&id).into_iter().chain(self.merge_items(&id)).map(|(item, _, label)| command(label, run_item, Some(item))));
        } else {
            // An open note has a command with this name.
            if self.can_edit_note(card) && self.note.is_none() {
                commands.push(command(NOTE, |canvas_view, card, _, window, cx| canvas_view.edit_own_words(card, window, cx), None));
            }
            commands.push(command(BRANCH, |canvas_view, card, _, window, cx| canvas_view.start_branch(card, window, cx), None));
            if self.cards[card].pin.is_some() {
                commands.push(command("Show card on canvas view", |canvas_view, card, _, window, cx| canvas_view.press_button(card, Part::Locate, true, window, cx), None));
            }
            // The menu bar has Copy Document as Markdown.
            let items = self.menu_items(card).into_iter().flatten().filter(|(item, ..)| *item != Item::Copy);
            commands.extend(items.map(|(item, _, label)| command(label, run_item, Some(item))));
        }
        let sizes = [("Increase text size", Item::Larger), ("Decrease text size", Item::Smaller), ("Reset text size", Item::UsualSize)];
        commands.extend(sizes.map(|(label, item)| command(label, run_item, Some(item))));
        commands
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let is_behind = self.is_behind();
        let Some(palette) = &mut self.palette else { return };
        palette.words = search::words(palette.field.read(cx).value().as_ref());
        let commands = palette.commands.iter().filter(|command| palette.lead == Lead::Commands || !command.deletes);
        let commands = commands.filter(|command| search::has_all(&palette.words, &format!("{} {}", command.name, command.also))).cloned().map(Found::Command);
        // Without words, the commands stand alone.
        let shows_documents = !is_behind && (palette.lead == Lead::Documents || !palette.words.is_empty());
        let documents = self.canvas.iter().filter(|_| shows_documents).flat_map(|canvas| {
            let documents = self.cards.iter().filter_map(|card| canvas.document(&card.id).map(|document| (document, card.words(document))));
            search::find(&palette.words, documents).into_iter().map(|id| Found::Card(id.to_string())).collect::<Vec<_>>()
        });
        palette.found = match palette.lead {
            Lead::Commands => commands.chain(documents).collect(),
            Lead::Documents => documents.chain(commands).collect(),
        };
        palette.chosen = 0;
        palette.rows.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn found_commands(&self) -> Vec<String> {
        let found = self.palette.as_ref().map_or(&[][..], |palette| &palette.found);
        found.iter().filter_map(|found| if let Found::Command(command) = found { Some(command.name.to_string()) } else { None }).collect()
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
        if self.writing.is_some() && !matches!(&found, Found::Command(command) if command.keeps_editor) {
            if !self.dismiss_panels(window, cx) {
                return;
            }
            window.focus(&self.focus, cx);
        } else {
            self.close_palette(window, cx);
        }
        match found {
            Found::Command(command) => (command.run)(self, window, cx),
            Found::Card(id) => {
                self.popup = None;
                self.close_note(window, cx);
                window.focus(&self.focus, cx);
                let Some(card) = self.index_of(&id) else { return };
                if self.cards[card].is_collapsed && !self.cards[card].is_note {
                    self.collapse(card, fold::Scope::Card, cx);
                }
                self.go_to(card, is_keyboard, window, cx);
            }
        }
    }

    /// Shows a card where the person is: in the canvas view or in the reader. A docked note is on the card it is about.
    pub(super) fn go_to(&mut self, card: usize, is_instant: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.parents[card].filter(|_| self.cards[card].is_docked).unwrap_or(card);
        if self.reader.is_shown {
            self.open_in_reader(&self.cards[shown].id.clone(), window, cx);
        } else {
            // A note opens at its dot, so the dot must be there at once.
            self.dive_to(shown, is_instant || shown != card, cx);
            // The next key is about the card that was found.
            self.selected_card = Some(self.cards[shown].id.clone());
        }
        self.engage(shown, cx);
        if shown != card {
            self.open_note(card, true, false, window, cx);
        }
    }

    pub(super) fn palette(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let palette = self.palette.as_ref()?;
        let theme = *cx.global::<Theme>();
        let head = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(15.))
            .py(px(13.))
            .child(svg().path("search").size(px(15.)).flex_shrink_0().text_color(theme.faint))
            .child(div().flex_1().min_w_0().text_size(px(14.)).child(Input::new(&palette.field)))
            .child(controls::key_hint("Esc", 1., &theme));
        let rows = palette.found.iter().enumerate().map(|(at, found)| {
            let is_chosen = at == palette.chosen;
            let row = div().id(("found", at)).role(gpui::Role::ListBoxOption).aria_selected(is_chosen).px(px(10.)).py(px(8.)).rounded(px(8.)).cursor_pointer().when(is_chosen, |row| row.bg(theme.highlight).aria_active_descendant());
            let title = div().flex().items_center().gap(px(7.)).text_size(px(13.)).font_weight(MEDIUM).text_color(theme.heading);
            let name = |name: String| div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name);
            let row = match found {
                Found::Command(command) => {
                    let signs = div().flex_none().font_weight(FontWeight::NORMAL).text_color(theme.dim).child(command.keys.clone());
                    row.aria_label(command.name.clone()).child(title.justify_between().child(name(command.name.to_string())).child(signs))
                }
                Found::Card(id) => {
                    let label = self.title_of(id);
                    let card = self.index_of(id).map(|card| &self.cards[card]);
                    let title = title.when(card.is_some_and(|card| card.is_pending), |title| title.child(div().flex_shrink_0().text_size(px(11.)).text_color(theme.accent).child("writing…")));
                    row.aria_label(label.clone()).child(title.child(name(label)).children(self.badge(id, &theme, cx))).children(card.map(|card| self.snippet(card, &palette.words, &theme)))
                }
            };
            row.on_mouse_move(cx.listener(move |canvas_view, _, _, cx| {
                if let Some(palette) = canvas_view.palette.as_mut().filter(|palette| palette.chosen != at) {
                    palette.chosen = at;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |canvas_view, event: &gpui::ClickEvent, window, cx| {
                if let Some(palette) = &mut canvas_view.palette {
                    palette.chosen = at;
                }
                canvas_view.choose_found(event.is_keyboard(), window, cx);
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
            .when(is_empty, |list| list.child(div().px(px(12.)).pt(px(18.)).pb(px(14.)).text_center().text_size(px(12.)).text_color(theme.dim).child("Nothing matches that.")));
        let width = (f32::from(self.area.size.width) * 0.92).min(560.);
        let panel = div()
            .id("palette")
            .role(gpui::Role::Dialog)
            .aria_label(if palette.lead == Lead::Commands { "Command Palette" } else { "Search this canvas" })
            .key_context("Palette")
            .on_action(cx.listener(|canvas_view, _: &Next, _, cx| canvas_view.step_palette(1, cx)))
            .on_action(cx.listener(|canvas_view, _: &Last, _, cx| canvas_view.step_palette(-1, cx)))
            .on_action(cx.listener(|canvas_view, _: &Choose, window, cx| canvas_view.choose_found(true, window, cx)))
            .on_action(cx.listener(|canvas_view, _: &Close, window, cx| canvas_view.close_palette(window, cx)))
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
        Some(backdrop.on_mouse_down(MouseButton::Left, cx.listener(|canvas_view, _, window, cx| canvas_view.close_palette(window, cx))).child(panel).into_any_element())
    }

    /// The name of the quick question that a document answers.
    fn badge(&self, id: &str, theme: &Theme, cx: &Context<Self>) -> Option<gpui::Div> {
        let document = self.canvas.as_ref()?.document(id)?;
        let key = document.origin["lens"].as_str().filter(|key| !key.is_empty())?;
        let label = cx.global::<Questions>().find(!document.is_followup(), key).map_or(key.to_string(), |question| question.label.clone());
        let pill = div().flex_shrink_0().px(px(8.)).py(px(1.5)).rounded_full().border_1().border_color(theme.accent.opacity(0.3)).bg(theme.accent.opacity(0.07));
        Some(pill.text_size(px(10.)).line_height(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.accent).child(label.to_uppercase()))
    }

    fn snippet(&self, card: &Card, words: &[String], theme: &Theme) -> gpui::Div {
        let text = (!card.is_pdf).then(|| in_one_line(&card.parsed));
        let parts = self.canvas.as_ref().and_then(|canvas| canvas.document(&card.id)).map(|document| search::snippet(words, document, text.as_deref().unwrap_or(&document.markdown))).unwrap_or_default();
        let (mut text, mut marks) = (String::new(), vec![]);
        for (part, is_match) in parts {
            let start = text.len();
            text += &part.replace(['\n', '\r'], " ");
            marks.extend(is_match.then(|| (start..text.len(), HighlightStyle { color: Some(theme.heading), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() })));
        }
        div().mt(px(3.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(theme.dim).child(StyledText::new(text).with_highlights(marks))
    }
}

/// `Document::text` has nothing between two paragraphs, so their words would run together.
fn in_one_line(parsed: &ParsedText) -> String {
    super::selected_text(parsed, &(0..parsed.text.len())).replace("\n\n", " ")
}

#[test]
fn the_paragraphs_of_a_found_document_stay_apart() {
    assert_eq!(in_one_line(&crate::text::markdown::parse("# River\n\nIt flows.\n\n- slow\n- fast")), "River It flows. slow fast");
}
