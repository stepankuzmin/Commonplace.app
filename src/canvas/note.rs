//! A note that stays with its text: reading and changing it beside its dot, and giving it a place of its own.

use super::{CanvasView, Flight, camera::Camera, card::{EM, em_for}, paint::TextPainter};
use crate::{
    composer::{self, Composer, Pictures, Purpose},
    controls::{self, popover, press},
    book::Update,
    text::{
        layout::{Room, TextLayout, lay_out},
        markdown, source,
    },
    theme::{MEDIUM, Theme},
};
use gpui::{
    Anchor, AnyElement, App, AppContext, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, ScrollHandle,
    StatefulInteractiveElement, Styled, Subscription, Window, actions, anchored, canvas, div, point, prelude::FluentBuilder, px,
};
use serde_json::json;
use std::{sync::Arc, time::Instant};

actions!(note, [Close, Edit, Ask, Place, Delete]);

pub(super) fn keys() -> Vec<KeyBinding> {
    const NOTE: Option<&str> = Some("Note");
    vec![
        KeyBinding::new("escape", Close, NOTE),
        KeyBinding::new("enter", Edit, NOTE),
        KeyBinding::new("f2", Edit, NOTE),
        KeyBinding::new("cmd-enter", Ask, NOTE),
        KeyBinding::new("cmd-shift-enter", Place, NOTE),
        KeyBinding::new("backspace", Delete, NOTE),
        KeyBinding::new("delete", Delete, NOTE),
    ]
}

const WIDTH: f32 = 304.;
const TEXT_WIDTH: f32 = WIDTH - 2. - 2. * 16.;

/// The open note.
pub(super) struct NotePanel {
    note: String,
    /// Whether it was opened from its dot. Otherwise it stands at its passage.
    is_at_dot: bool,
    layout: Arc<TextLayout>,
    scroll: ScrollHandle,
    /// The link under the pointer.
    pointed: Option<u32>,
    field: Option<(Entity<Composer>, Subscription)>,
    focus: FocusHandle,
    opened_at: Instant,
    /// It goes away when the canvas view moves, or when the person goes to the reader or back.
    camera: Camera,
    is_in_reader: bool,
}

impl NotePanel {
    pub(super) fn focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn is_editing(&self) -> bool {
        self.field.is_some()
    }

    /// The note and the words in its field.
    pub(super) fn typed(&self, cx: &App) -> Option<(String, String)> {
        self.field.as_ref().map(|(field, _)| (self.note.clone(), field.read(cx).draft(cx)))
    }

    pub(super) fn is_about(&self, note: &str) -> bool {
        self.note == note
    }
}

impl CanvasView {
    /// Opens a note that stays with its text.
    pub(super) fn open_note(&mut self, note: usize, is_at_dot: bool, edits: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.close_note(window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.glide = None;
        self.note = Some(NotePanel {
            note: self.cards[note].id.clone(),
            is_at_dot,
            layout: Arc::new(lay_out(self.cards[note].parsed.clone(), self.note_room(note), window.text_system())),
            scroll: ScrollHandle::new(),
            pointed: None,
            field: None,
            focus,
            opened_at: Instant::now(),
            camera: self.camera,
            is_in_reader: self.reader.is_shown,
        });
        if edits {
            self.edit_note(window, cx);
        }
        cx.notify();
    }

    pub(super) fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = self.note.take() else { return };
        if let (Some((field, _)), Some(note)) = (&open.field, self.index_of(&open.note)) {
            self.write_note(note, &field.read(cx).draft(cx), cx);
        }
        let has_field = open.field.is_some_and(|(field, _)| field.focus_handle(cx).contains_focused(window, cx));
        if has_field || open.focus.contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    /// A note goes away with the place it stands at.
    pub(super) fn close_moved_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &self.note
            && (open.camera != self.camera || open.is_in_reader != self.reader.is_shown || self.index_of(&open.note).is_none_or(|note| !self.cards[note].is_docked))
        {
            self.close_note(window, cx);
        }
    }

    fn edit_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.note else { return };
        if let Some((field, _)) = &open.field {
            return window.focus(&field.focus_handle(cx), cx);
        }
        let Some((text, can_ask)) = self.canvas.as_ref().and_then(|canvas| Some((canvas.document(&open.note)?.markdown.clone(), canvas.can_become_question(&open.note)))) else { return };
        let Some(note) = self.index_of(&open.note) else { return };
        let letters = em_for(EM, self.cards[note].text_scale) / EM;
        let field = cx.new(|cx| Composer::with_words(&text, 10, Purpose::Note { can_ask }, Pictures::Ignored, window, cx));
        field.update(cx, |field, cx| field.set_size(1., letters, cx));
        let events = cx.subscribe_in(&field, window, |canvas_view, _, event, window, cx| canvas_view.note_event(event, window, cx));
        window.focus(&field.focus_handle(cx), cx);
        self.note.as_mut().expect("it is open").field = Some((field, events));
        cx.notify();
    }

    fn note_event(&mut self, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(note) = self.note.as_ref().and_then(|open| self.index_of(&open.note)) else { return };
        match event {
            composer::Event::Note { text, is_placed } => {
                self.write_note(note, text, cx);
                self.end_edit(window, cx);
                if *is_placed {
                    self.place_note(note, window, cx);
                }
            }
            composer::Event::Ask(text) => {
                self.write_note(note, text, cx);
                self.ask_note(note, window, cx);
            }
            composer::Event::Close => self.end_edit(window, cx),
            _ => {}
        }
    }

    /// Takes over the words that someone still writes in the open note, and leaves it open.
    pub(super) fn keep_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((text, note)) = self.note.as_ref().and_then(|open| Some((open.field.as_ref()?.0.read(cx).draft(cx), self.index_of(&open.note)?))) else { return };
        self.write_note(note, &text, cx);
        self.end_edit(window, cx);
    }

    /// Shows the note as it is saved. The keyboard stays with the note, or with a search or Settings over it.
    fn end_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = &mut self.note {
            if open.field.take().is_some_and(|(field, _)| field.focus_handle(cx).contains_focused(window, cx)) {
                window.focus(&open.focus, cx);
            }
            cx.notify();
        }
    }

    /// Changes the words of a note. An empty note keeps the words it had.
    pub(super) fn write_note(&mut self, note: usize, text: &str, cx: &mut Context<Self>) {
        let (id, text) = (self.cards[note].id.clone(), text.trim());
        let Some(canvas) = &mut self.canvas else { return };
        if text.is_empty() || canvas.document(&id).is_none_or(|document| document.markdown == text) {
            return;
        }
        let before = canvas.documents[&id].clone();
        canvas.update(&id, Update { markdown: Some(text.to_string()), ..Default::default() });
        self.delete_unused(&before, cx);
        let system = self.system(cx);
        // Notes are short, so the new words can be shown in the next frame.
        let parsed = Arc::new(markdown::parse_document(self.canvas.as_ref().and_then(|canvas| canvas.document(&id)).expect("the note was just written"), &self.loads));
        let is_rough = parsed.is_rough;
        self.cards[note].change(|card| card.set_parsed(parsed.clone(), &system));
        if self.note.as_ref().is_some_and(|open| open.note == id) {
            self.fit_open_note(cx);
        }
        if is_rough {
            self.lay_out_soon(&id, cx);
        }
        self.find_anchors_in(note);
        self.save_soon(false, cx);
        cx.notify();
    }

    fn note_room(&self, note: usize) -> Room<'_> {
        Room { width: TEXT_WIDTH, em: em_for(EM, self.cards[note].text_scale), sizes: Some(&self.content.pictures.sizes), resized: None }
    }

    /// Lays out the open note again after its words or the sizes of its figures have changed.
    pub(super) fn fit_open_note(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.note.as_ref().and_then(|open| self.index_of(&open.note)) else { return };
        let layout = Arc::new(lay_out(self.cards[card].parsed.clone(), self.note_room(card), &self.system(cx)));
        let open = self.note.as_mut().expect("it is open");
        (open.layout, open.pointed) = (layout, None);
    }

    pub(super) fn open_note_text(&self) -> Option<Arc<TextLayout>> {
        self.note.as_ref().map(|open| open.layout.clone())
    }

    /// Gives a docked note a place beside its document.
    fn place_note(&mut self, note: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(parent) = self.parents[note].filter(|_| self.cards[note].is_docked) else { return };
        let from = self.place_of_note(note, true);
        let id = self.cards[note].id.clone();
        let place = self.place_child(parent, !self.cards[note].is_about_a_part());
        let Some(canvas) = &mut self.canvas else { return };
        canvas.set_extension(&id, "note", json!({}));
        canvas.update(&id, Update { position: Some(place), ..Default::default() });
        self.close_note(window, cx);
        self.show_again(&id, cx);
        self.fly(note, from, cx);
    }

    fn ask_note(&mut self, note: usize, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.place_of_note(note, true);
        self.close_note(window, cx);
        if self.turn_into_question(note, None, window, cx) {
            self.fly(note, from, cx);
        }
    }

    /// Moves a card from where its note was to its own place.
    pub(super) fn fly(&mut self, card: usize, from: Option<Bounds<Pixels>>, cx: &mut Context<Self>) {
        self.flash = Some((card, Instant::now()));
        if let Some(from) = from.filter(|_| !self.reader.is_shown && !cx.reduce_motion()) {
            self.flight = Some(Flight { card, from, since: Instant::now() });
        }
        cx.notify();
    }

    pub(super) fn note_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let open = self.note.as_ref()?;
        let note = self.index_of(&open.note)?;
        let theme = *cx.global::<Theme>();
        let opened_at = open.opened_at;
        let place = self.place_of_note(note, open.is_at_dot);
        let is_shown = place.is_some();
        let can_ask = self.canvas.as_ref().is_some_and(|canvas| canvas.can_become_question(&open.note));
        let panel = popover(&theme)
            .id("note")
            .role(gpui::Role::Dialog)
            .aria_label("Note")
            .key_context(if open.field.is_some() { "NoteField" } else { "Note" })
            .track_focus(&open.focus)
            .on_action(cx.listener(|canvas_view, _: &Close, window, cx| canvas_view.close_note(window, cx)))
            .on_action(cx.listener(|canvas_view, _: &Edit, window, cx| canvas_view.edit_note(window, cx)))
            .when(can_ask, |panel| panel.on_action(cx.listener(move |canvas_view, _: &Ask, window, cx| canvas_view.ask_note(note, window, cx))))
            .on_action(cx.listener(move |canvas_view, _: &Place, window, cx| canvas_view.place_note(note, window, cx)))
            .on_action(cx.listener(move |canvas_view, _: &Delete, window, cx| canvas_view.delete_note(note, window, cx)))
            // The press may be on the dot of this note, which opens it again.
            .on_mouse_down_out(cx.listener(move |canvas_view, _, window, cx| {
                // A panel over the window can still have a command for this note.
                if canvas_view.palette.is_some() || canvas_view.shortcuts.is_some() {
                    return;
                }
                cx.defer_in(window, move |canvas_view, window, cx| {
                    if canvas_view.note.as_ref().is_some_and(|open| open.opened_at == opened_at) {
                        canvas_view.close_note(window, cx);
                    }
                })
            }))
            .w(px(WIDTH))
            .overflow_hidden()
            .when(!is_shown, |panel| panel.invisible());
        let panel = match &open.field {
            Some((field, _)) => panel.border_0().bg(theme.bar.opacity(0.)).child(field.clone()),
            None => panel.child(self.note_text(open, cx)).children(self.note_sources(&open.note, &theme, cx)).child(self.note_buttons(note, &theme, cx)),
        };
        let area = self.area;
        let place = place.unwrap_or(area);
        let (corner, own) = if open.is_at_dot { (Anchor::BottomRight, Anchor::TopRight) } else { (Anchor::BottomLeft, Anchor::TopLeft) };
        Some(anchored().attach(place, corner).anchor(own).offset(point(px(0.), px(8.))).snap_to_window_with_margin(px(12.)).child(panel).into_any_element())
    }

    fn note_text(&self, open: &NotePanel, cx: &mut Context<Self>) -> AnyElement {
        let layout = open.layout.clone();
        let (painted, pressed, pointed) = (layout.clone(), layout.clone(), layout.clone());
        let words = open.pointed.and_then(|link| layout.parsed.words_of_link(link)).unwrap_or_else(|| "Double-click to edit".into());
        // The place of a point of the window in the text.
        let scroll = open.scroll.clone();
        let to_text = move |at: gpui::Point<Pixels>| at - scroll.bounds().origin - scroll.offset() - point(px(16.), px(14.));
        let from_window = to_text.clone();
        let canvas_view = cx.entity();
        let text = canvas(|_, _, _| {}, move |area, _, window, cx: &mut App| {
            let theme = *cx.global::<Theme>();
            let canvas_view = canvas_view.read(cx);
            let painter = TextPainter { layout: &painted, origin: area.origin, scale: 1., letters: Some(1.), shifts: &[], pictures: Some(&canvas_view.content.pictures), theme: &theme };
            painter.paint_shapes(area, window);
            painter.paint(area, window);
        });
        div()
            .id("note-text")
            .max_h(px(264.))
            .overflow_y_scroll()
            .track_scroll(&open.scroll)
            .px(px(16.))
            .py(px(14.))
            // With another name for each link, its words do not stay when the pointer goes on.
            .child(div().id(("note-words", open.pointed.map_or(0, |link| link as usize + 1))).debug_selector(|| "note-words".into()).tooltip(controls::tip(words)).h(px(layout.height)).w(px(TEXT_WIDTH)).child(text.size_full()))
            .on_mouse_move(cx.listener(move |canvas_view, event: &gpui::MouseMoveEvent, _, cx| {
                let at = from_window(event.position);
                let link = pointed.link_index_at(at.x.into(), at.y.into(), &[]);
                if let Some(open) = canvas_view.note.as_mut().filter(|open| open.pointed != link) {
                    open.pointed = link;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |canvas_view, event: &ClickEvent, window, cx| {
                let at = to_text(event.position());
                if event.click_count() == 2 {
                    canvas_view.edit_note(window, cx);
                    let open = canvas_view.note.as_ref().and_then(|open| Some((open.field.as_ref()?.0.clone(), canvas_view.canvas.as_ref()?.document(&open.note)?)));
                    if let Some((field, document)) = open {
                        let place = source::place_of(&document.markdown, &pressed.parsed.text, pressed.index_at(at.x.into(), at.y.into(), &[]));
                        field.update(cx, |field, cx| field.set_caret(place, cx));
                    }
                    return;
                }
                if let Some(allow) = pressed.allow_at(at.x.into(), at.y.into())
                    && let Some(card) = canvas_view.note.as_ref().and_then(|open| canvas_view.index_of(&open.note))
                {
                    return canvas_view.allow(card, allow, cx);
                }
                if let Some(link) = pressed.link_at(at.x.into(), at.y.into(), &[]).filter(|link| link.contains(':')) {
                    cx.open_url(link);
                }
            }))
            .into_any_element()
    }

    /// The cards that a finding was made from. Each one leads to its card and says whether it has changed since.
    fn note_sources(&self, id: &str, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sources = self.canvas.as_ref()?.sources(id);
        let is_outdated = sources.iter().any(|source| source.is_outdated);
        let links = sources.iter().enumerate().map(|(at, source)| {
            let words = if source.is_outdated { format!("{} (changed since)", source.title) } else { source.title.clone() };
            let (id, bold) = (source.id.clone(), theme.heading);
            press(("source", at), words.clone(), theme)
                .rounded(px(4.))
                .text_color(if source.is_outdated { theme.warn } else { theme.note_ink })
                .hover(move |style| style.text_color(bold))
                .child(words)
                .on_click(cx.listener(move |canvas_view, event: &ClickEvent, window, cx| canvas_view.open_source(&id, event.is_keyboard(), window, cx)))
        });
        let words = if is_outdated { "This finding is outdated. Made from" } else { "Made from" };
        let row = div().flex().flex_wrap().gap(px(8.)).px(px(16.)).pb(px(12.)).text_size(px(11.)).text_color(theme.dim).child(words).children(links);
        (!sources.is_empty()).then(|| row.into_any_element())
    }

    pub(super) fn open_source(&mut self, id: &str, is_keyboard: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.index_of(id) else { return self.show_toast("This card is not on the canvas any more.", cx) };
        self.close_note(window, cx);
        self.go_to(card, is_keyboard, window, cx);
    }

    fn note_buttons(&self, note: usize, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let (wash, bold, warn) = (theme.highlight, theme.heading, theme.warn);
        let button = |id: &'static str, label: &'static str| press(id, label, theme).justify_center().gap(px(5.)).h(px(28.)).px(px(9.)).rounded(px(8.));
        let verb = |id, label| button(id, label).text_color(theme.note_ink).hover(move |style| style.bg(wash).text_color(bold)).child(label);
        let can_ask = self.canvas.as_ref().is_some_and(|canvas| canvas.can_become_question(&self.cards[note].id));
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .p(px(5.))
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.text.opacity(0.025))
            .text_size(px(11.))
            .font_weight(MEDIUM)
            .child(
                button("delete-note", "Delete note")
                    .text_color(theme.dim)
                    .hover(move |style| style.text_color(warn))
                    .tooltip(controls::tip("Delete note"))
                    .child(controls::icon("delete", 16., theme.dim))
                    .on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.delete_note(note, window, cx))),
            )
            .child(div().flex_1())
            .when(can_ask, |row| {
                row.child(verb("ask-note", "Ask").child(controls::key_hint("⌘↵", 1., theme)).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.ask_note(note, window, cx)))).child(div().w(px(1.)).h(px(16.)).bg(theme.border))
            })
            .child(verb("place-note", "Place on canvas view").child(controls::key_hint("⇧⌘↵", 1., theme)).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.place_note(note, window, cx))))
            .into_any_element()
    }

    fn delete_note(&mut self, note: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_note(window, cx);
        self.remove_branch(note, window, cx);
    }
}

#[gpui::test]
fn an_open_note_has_the_text_size_of_its_card(cx: &mut gpui::TestAppContext) {
    let (canvas_view, cx) = super::tests::open(cx);
    let em = em_for(EM, 1.5);
    canvas_view.update_in(cx, |canvas_view, window, cx| {
        let note = canvas_view.index_of("docked").unwrap();
        canvas_view.cards[note].text_scale = 1.5;
        canvas_view.open_note(note, true, true, window, cx);
    });
    canvas_view.read_with(cx, |canvas_view, cx| {
        let open = canvas_view.note.as_ref().unwrap();
        assert_eq!(open.layout.spans[0].size, em);
        assert_eq!(open.field.as_ref().unwrap().0.read(cx).letters, em / EM);
    });
}
