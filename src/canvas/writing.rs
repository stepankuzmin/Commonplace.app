//! Writing on the canvas itself: a new note where the person clicked twice, and a note that is changed on its card.

use super::{BUTTONS, Canvas, camera::Rect, card::HEAD};
use crate::{
    composer::{self, Composer, Pictures},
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

pub(super) struct Writing {
    /// The card that is changed, or the place of a new note.
    card: Result<String, (f32, f32)>,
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
            self.write(Err(place), "", 15, true, Pictures::Below, window, cx);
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
        self.write(Ok(id), &text, 40, can_ask, Pictures::InText, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, card: Result<String, (f32, f32)>, text: &str, rows: usize, can_ask: bool, pictures: Pictures, window: &mut Window, cx: &mut Context<Self>) {
        self.glide = None;
        let field = cx.new(|cx| Composer::for_note(text, rows, can_ask, pictures, window, cx));
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe_in(&field, window, |canvas, field, event, window, cx| canvas.writing_event(field.clone(), event, window, cx));
        self.writing = Some(Writing { card, field, saved: vec![], _events: events });
        cx.notify();
    }

    pub(super) fn writing_event(&mut self, field: Entity<Composer>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        // A field that was replaced has nothing more to say.
        if self.writing.as_ref().is_none_or(|writing| writing.field != field) {
            return;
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
        if let Ok(id) = &writing.card {
            let unused: Vec<String> = writing.saved.iter().filter(|name| !assets::images_in(text).contains(*name)).cloned().collect();
            let card = self.index_of(id);
            self.end_writing(window, cx);
            self.delete_assets(&unused);
            if let Some(card) = card
                && !(asks && self.turn_into_question(card, Some(text), window, cx))
            {
                self.write_note(card, text, cx);
            }
            return;
        }
        let Err((x, y)) = writing.card else { return };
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
        self.writing.as_ref().is_some_and(|writing| writing.card.as_deref() == Ok(id))
    }

    /// The note that is written, where it stands on the canvas.
    pub(super) fn writing_field(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let writing = self.writing.as_ref().filter(|_| !self.reader.is_shown)?;
        let theme = *cx.global::<Theme>();
        let (camera, area, letters) = match &writing.card {
            Ok(id) => {
                let card = self.index_of(id)?;
                (self.camera_of(card), self.cards[card].live().frame(), self.cards[card].live().text_scale as f32)
            }
            Err((x, y)) => (self.camera, Rect { x: *x, y: *y, w: NEW.0, h: 0. }, 1.),
        };
        let scale = camera.scale;
        let can_ask = self.book.as_ref().is_some_and(|book| book.nodes.is_empty() || book.node(&book.root_id).is_some_and(|root| !root.is_pending));
        let is_new = writing.card.is_err();
        writing.field.update(cx, |field, cx| {
            field.scale = scale;
            field.letters = letters;
            field.least = if is_new { 80. } else { area.h - HEAD };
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
