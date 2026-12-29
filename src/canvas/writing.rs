//! Writing where the text stands: a new note where the person clicked twice, and a note, an answer or a question that is changed.

use super::{
    BUTTONS, Canvas,
    camera::Rect,
    card::{EM, HEAD},
    reader::{BAR, strip_place},
    versions::Scope,
};
use crate::{
    composer::{self, Composer, Pictures, Purpose},
    book::{Ask, New, assets, ids},
    pictures::Picture,
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Styled, Subscription, Window, div, px,
};
use std::time::Duration;

/// A new note is this wide. It grows with its text, but not without end.
const NEW: (f32, f32) = (300., 180.);
const TALLEST: f32 = 460.;

/// The space around the words in a field, with its line.
const INSET: (f32, f32) = (17., 15.);
/// The height of the buttons in a field, and of a line in it.
const FOOT: f32 = 40.;
const LINE: f32 = 24.;

/// What is written, and where.
#[derive(Clone, PartialEq)]
enum What {
    /// A new note at a place of the canvas.
    New((f32, f32)),
    /// The rest is about a card.
    Note(String),
    Answer(String),
    Question(String),
}

impl What {
    fn card(&self) -> Option<&str> {
        match self {
            What::New(_) => None,
            What::Note(id) | What::Answer(id) | What::Question(id) => Some(id),
        }
    }
}

pub(super) struct Writing {
    what: What,
    field: Entity<Composer>,
    /// Files that were saved for pictures in the text.
    saved: Vec<String>,
    _events: Subscription,
}

impl Canvas {
    /// Starts a note on the empty canvas.
    pub(super) fn start_note(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.book.is_some() {
            let place = self.to_canvas(at);
            self.write(What::New(place), "", 15, true, Pictures::Below, window, cx);
        }
    }

    pub(super) fn start_note_in_the_middle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ((x, y), scale) = (self.clear_area().center(), self.camera.scale);
        self.start_note(gpui::point(px(x - NEW.0 * scale / 2.), px(y - NEW.1 * scale / 2.)), window, cx);
    }

    /// Changes a note on its card.
    pub(super) fn write_on_card(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        let Some((text, can_ask)) = self.book.as_ref().and_then(|book| Some((book.node(&id)?.markdown.clone(), book.can_become_question(&id)))) else { return };
        self.selection = None;
        self.write(What::Note(id), &text, 40, can_ask, Pictures::InText, window, cx);
    }

    /// Changes an answer where it stands.
    pub(super) fn write_answer(&mut self, id: String, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = None;
        // In the reader the field has the height of the pane at most, and its text scrolls.
        let pane = self.reader.index_of(&id).filter(|_| self.reader.is_shown).map(|pane| &self.reader.panes[pane]);
        let rows = pane.map_or(40, |pane| ((f32::from(self.reader_area().size.height) - BAR - FOOT - 3. * INSET.1) / (LINE * pane.em / EM)).max(3.) as usize);
        self.write(What::Answer(id), text, rows, false, Pictures::InText, window, cx);
    }

    /// Changes a question where it stands.
    pub(super) fn write_question(&mut self, id: String, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = None;
        self.write(What::Question(id), text, 10, true, Pictures::Ignored, window, cx);
    }

    /// Keeps the words of a question that someone still writes when the book goes away.
    pub(super) fn keep_open_question(&mut self, cx: &mut Context<Self>) {
        if let Some((What::Question(id), text)) = self.writing.as_ref().map(|writing| (writing.what.clone(), writing.field.read(cx).draft(cx))) {
            self.keep_draft(&id, Some(&text), cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, what: What, text: &str, rows: usize, can_ask: bool, pictures: Pictures, window: &mut Window, cx: &mut Context<Self>) {
        self.glide = None;
        let purpose = match what {
            What::New(_) | What::Note(_) => Purpose::Note { can_ask },
            What::Answer(_) => Purpose::Answer,
            What::Question(_) => Purpose::Question,
        };
        let field = cx.new(|cx| Composer::with_words(text, rows, purpose, pictures, window, cx));
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe_in(&field, window, |canvas, field, event, window, cx| canvas.writing_event(field.clone(), event, window, cx));
        self.writing = Some(Writing { what, field, saved: vec![], _events: events });
        cx.notify();
    }

    pub(super) fn writing_event(&mut self, field: Entity<Composer>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        // A field that was replaced has nothing more to say.
        let Some(what) = self.writing.as_ref().filter(|writing| writing.field == field).map(|writing| writing.what.clone()) else { return };
        if let What::Question(id) = what {
            return self.question_event(&id, &field, event, window, cx);
        }
        match event {
            composer::Event::Note { text, .. } => self.keep_writing(text, false, window, cx),
            composer::Event::Ask(text) => self.keep_writing(text, true, window, cx),
            composer::Event::Close => self.drop_writing(window, cx),
            // A window that goes behind another one leaves the note open.
            composer::Event::Left if field.focus_handle(cx).contains_focused(window, cx) => {}
            composer::Event::Left if field.read(cx).is_busy() => {
                cx.spawn_in(window, async move |canvas, cx| {
                    cx.background_executor().timer(Duration::from_millis(25)).await;
                    let _ = canvas.update_in(cx, |canvas, window, cx| canvas.writing_event(field, &composer::Event::Left, window, cx));
                })
                .detach();
            }
            composer::Event::Left if field.read(cx).has_content(cx) => {
                let text = field.read(cx).draft(cx);
                self.keep_writing(&text, false, window, cx);
            }
            composer::Event::Left => self.drop_writing(window, cx),
            composer::Event::Picture(picture) => {
                if self.save_pictures(std::slice::from_ref(picture), cx) {
                    self.writing.as_mut().expect("it is open").saved.push(picture.name.clone());
                    field.update(cx, |field, cx| field.insert_paragraph(&shown_in_text(&picture.name), window, cx));
                }
            }
            composer::Event::Say(message) => self.show_toast(*message, cx),
            composer::Event::Quick(..) | composer::Event::Reaction(_) => {}
        }
    }

    /// A question is asked again, or its changed words wait for the next time. Escape takes them back.
    fn question_event(&mut self, id: &str, field: &Entity<Composer>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            composer::Event::Ask(text) if self.is_question(id, text) => {
                self.keep_draft(id, Some(text), cx);
                self.end_writing(window, cx);
                self.regenerate(id, Scope::One, cx);
            }
            composer::Event::Close => {
                self.keep_draft(id, None, cx);
                self.end_writing(window, cx);
            }
            // A window that goes behind another one leaves the question open.
            composer::Event::Left if !field.focus_handle(cx).contains_focused(window, cx) => {
                self.keep_open_question(cx);
                self.end_writing(window, cx);
            }
            _ => {}
        }
    }

    /// Saves pictures with the document. Returns whether all of them are saved.
    fn save_pictures(&mut self, pictures: &[Picture], cx: &mut Context<Self>) -> bool {
        let Some(book) = &self.book else { return false };
        let saved: Vec<bool> = pictures.iter().map(|picture| self.store.put_asset(&book.id, &picture.name, &picture.bytes).is_ok()).collect();
        if saved.contains(&false) {
            let names: Vec<String> = pictures.iter().zip(saved).filter(|(_, is_saved)| *is_saved).map(|(picture, _)| picture.name.clone()).collect();
            self.delete_assets(&names);
            self.show_toast("Couldn't save those images — try again.", cx);
            return false;
        }
        true
    }

    fn keep_writing(&mut self, text: &str, asks: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(writing) = &self.writing else { return };
        if let Some(id) = writing.what.card() {
            let unused: Vec<String> = writing.saved.iter().filter(|name| !assets::images_in(text).contains(*name)).cloned().collect();
            let (id, card, is_answer) = (id.to_string(), self.index_of(id), matches!(writing.what, What::Answer(_)));
            self.end_writing(window, cx);
            self.delete_assets(&unused);
            if is_answer {
                self.keep_answer(&id, text, cx);
            } else if let Some(card) = card
                && !(asks && self.turn_into_question(card, Some(text), window, cx))
            {
                self.write_note(card, text, cx);
            }
            return;
        }
        let What::New((x, y)) = writing.what else { return };
        let composer = writing.field.read(cx);
        let (pictures, height) = (composer.pictures.clone(), f32::from(composer.height) / composer.scale + HEAD);
        if !self.save_pictures(&pictures, cx) {
            return;
        }
        let names: Vec<String> = pictures.into_iter().map(|picture| picture.name).collect();
        self.end_writing(window, cx);
        let (id, position, size) = (ids::uuid(), (x.into(), y.into()), Some((NEW.0.into(), height.clamp(NEW.1, TALLEST).round().into())));
        let Some(book) = &mut self.book else { return };
        let made = if asks {
            book.ask(Ask { node_id: id.clone(), question: text.to_string(), attachments: names, position, size, ..Default::default() }, &ids::now())
        } else {
            let parts: Vec<String> = Some(text.to_string()).filter(|text| !text.is_empty()).into_iter().chain(names.iter().map(|name| shown_in_text(name))).collect();
            book.create(New { id: id.clone(), markdown: parts.join("\n\n"), is_note: true, position, size, ..Default::default() }, &ids::now())
        };
        if let Err(error) = made {
            return self.show_toast(error.to_string(), cx);
        }
        self.add_card(&id, cx);
        // The first card of an empty book.
        if self.current.is_empty() {
            self.set_current(&id, window, cx);
        }
        if asks {
            self.start_answer(&id, cx);
        }
    }

    /// Takes nothing over.
    fn drop_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.writing.as_mut().map(|writing| std::mem::take(&mut writing.saved)).unwrap_or_default();
        self.end_writing(window, cx);
        self.delete_assets(&saved);
    }

    fn end_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(writing) = self.writing.take() {
            if writing.field.focus_handle(cx).contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// The field in which someone writes on the canvas.
    pub(super) fn writing_in(&self) -> Option<Entity<Composer>> {
        self.writing.as_ref().map(|writing| writing.field.clone())
    }

    pub(super) fn is_writing_on(&self, id: &str) -> bool {
        self.writing.as_ref().is_some_and(|writing| writing.what.card() == Some(id))
    }

    /// The field in the reader, over the words that are changed. Notes are only changed on the canvas.
    fn writing_in_pane(&self, writing: &Writing, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.reader.index_of(writing.what.card()?).filter(|_| !matches!(writing.what, What::Note(_)))?;
        let (view, shown) = (self.pane_view(pane), &self.reader.panes[pane]);
        let is_answer = matches!(writing.what, What::Answer(_));
        let top = strip_place(shown, &view).filter(|_| !is_answer).map_or(view.origin.y, |(strip, _)| strip.top());
        let letters = if is_answer { shown.em / EM } else { 1. };
        writing.field.update(cx, |field, _| (field.scale, field.letters, field.least) = (1., letters, 0.));
        // It never reaches over the bar or below the window, however far the text is scrolled.
        let (first, last) = (view.clip.top() + px(BAR), view.clip.bottom() - writing.field.read(cx).height - px(INSET.1));
        let field = div().absolute().left(view.origin.x - px(INSET.0)).top((top - px(INSET.1)).min(last).max(first)).w(px(shown.layout_width() + 2. * INSET.0));
        Some(field.occlude().shadow_md().rounded(px(12.)).child(writing.field.clone()).into_any_element())
    }

    /// What is written, where it stands.
    pub(super) fn writing_field(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let writing = self.writing.as_ref()?;
        if self.reader.is_shown {
            return self.writing_in_pane(writing, cx);
        }
        let theme = *cx.global::<Theme>();
        let (camera, area, letters) = match &writing.what {
            What::New((x, y)) => (self.camera, Rect { x: *x, y: *y, w: NEW.0, h: 0. }, 1.),
            What::Note(id) | What::Answer(id) | What::Question(id) => {
                let card = self.index_of(id)?;
                (self.camera_of(card), self.cards[card].live().frame(), self.cards[card].live().text_scale as f32)
            }
        };
        let scale = camera.scale;
        let can_ask = self.book.as_ref().is_some_and(|book| book.nodes.is_empty() || book.node(&book.root_id).is_some_and(|root| !root.is_pending));
        let (is_new, is_question) = (writing.what.card().is_none(), matches!(writing.what, What::Question(_)));
        writing.field.update(cx, |field, cx| {
            field.scale = scale;
            field.letters = letters;
            // A question leaves its answer in sight.
            field.least = if is_new { 80. } else if is_question { 0. } else { area.h - HEAD };
            // A question on the canvas is about the whole book, so the first document has to be there. In an empty book the question starts it.
            field.set_can_ask(!is_new || can_ask, window, cx);
        });
        let at = camera.place(area.x, area.y);
        let head = div()
            .h(px(HEAD * scale))
            .px(px(13. * scale))
            .flex()
            .items_center()
            .bg(theme.note_head)
            .border(px(scale.max(0.5)))
            .border_color(theme.note_border)
            .rounded_t(px(10. * scale))
            .font_family(".SystemUIFont")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(11.5 * scale))
            .text_color(theme.heading)
            .child("Note");
        let place = div().absolute().left(at.x).w(px(area.w * scale));
        let place = if is_new { place.top(at.y).shadow_md().rounded(px(10. * scale)).child(head) } else { place.top(at.y + px((HEAD - 1.) * scale)) };
        Some(place.occlude().child(writing.field.clone()).into_any_element()).filter(|_| scale >= BUTTONS / 2.)
    }
}

fn shown_in_text(name: &str) -> String {
    format!("![Pasted image](asset:{name})")
}
