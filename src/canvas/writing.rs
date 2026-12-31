//! Writing where the text stands: a new note where the person clicked twice, and a note, an answer or a question that is changed.

use super::{
    BUTTONS, CanvasView,
    asking::floating,
    camera::Rect,
    card::{self, Card, CHILD_SIZE, EM, FOOT, HEAD, RADIUS, text_width},
    reader::{self, BAR, strip_place},
    fold,
    versions::Scope,
};
use crate::{
    composer::{self, Composer, Copied, HINT, Pictures, Place, Purpose, QUESTION},
    book::{Ask, Canvas, Document, New, Update, assets, ids, state::Saved, versions::Field},
    pictures::Picture,
    text::markdown::PLAIN_LINE,
    theme::Theme,
};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Point, Styled, Subscription, Window, div, px,
};
use std::time::Duration;

/// A new note is this wide. It grows with its text, but not without end.
const NEW: (f32, f32) = (300., 180.);
const TALLEST: f32 = 460.;
/// The most that a card in the empty canvas view takes until someone resizes it.
pub(super) const FREE: (f32, f32) = (NEW.0, TALLEST);
/// Below this zoom, nobody could read what they type in a new branch.
const READABLE: f32 = 0.6;

/// The space around the words in a field, with its line.
const INSET: (f32, f32) = (17., 15.);

/// What is written, and where.
#[derive(Clone, PartialEq)]
enum What {
    /// A new note at a place of the canvas view.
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

/// The part of a card that someone changes.
enum Open {
    Title(String),
    Note(String),
    Answer(String),
    Question(String),
}

pub(super) struct Writing {
    what: What,
    /// The card that a new one branches from.
    parent: Option<String>,
    field: Entity<Composer>,
    /// Files that were saved for pictures in the text.
    saved: Vec<String>,
    _events: Subscription,
}

/// How tall a note in the canvas view is for its words.
pub(super) fn note_height(card: &Card) -> f32 {
    card.full_height().clamp(NEW.1, TALLEST).round()
}

impl CanvasView {
    /// Starts a note in the empty canvas view.
    pub(super) fn start_note(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.canvas.is_some() {
            let place = self.to_canvas_view(at);
            self.write(What::New(place), "", 15, Pictures::Below, window, cx);
            self.writing.as_ref().expect("it is open").field.update(cx, |field, _| field.has_source = false);
        }
    }

    pub(super) fn start_note_in_the_middle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ((x, y), scale) = (self.clear_area().center(), self.camera.scale);
        self.start_note(gpui::point(px(x - NEW.0 * scale / 2.), px(y - NEW.1 * scale / 2.)), window, cx);
    }

    /// Starts a new card that branches from another, with the keyboard in it.
    pub(super) fn start_branch(&mut self, parent: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.make_readable(cx);
        let (x, y) = self.place_child(parent, true);
        let place = (x as f32, y as f32);
        self.bring_into_view(Rect { x: place.0, y: place.1, w: CHILD_SIZE.0, h: NEW.1 }, cx);
        let id = self.cards[parent].id.clone();
        let unsent = self.canvas.as_ref().map(|canvas| canvas.unsent(Field::Below(&id)).to_string()).unwrap_or_default();
        self.write(What::New(place), &unsent, 15, Pictures::Ignored, window, cx);
        self.writing.as_mut().expect("it is open").parent = Some(id);
    }

    fn make_readable(&mut self, cx: &mut Context<Self>) {
        if self.camera.scale < READABLE {
            self.zoom(self.area.center(), 1. / self.camera.scale, cx);
        }
    }

    /// Opens a card in the canvas view and brings it close enough that its words can be changed. In the reader they can be read already.
    fn bring_close(&mut self, card: usize, cx: &mut Context<Self>) {
        if self.reader.is_shown {
            return;
        }
        if self.cards[card].is_collapsed {
            self.collapse(card, fold::Scope::Card, cx);
        }
        if self.cards[card].pin.is_none() {
            self.make_readable(cx);
            self.bring_into_view(self.cards[card].frame(), cx);
        }
    }

    /// Changes the words that the person wrote: a question, or a note in the canvas view.
    pub(super) fn edit_own_words(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_close(card, cx);
        if !self.edit_question(card, window, cx) && self.can_edit_note(card) {
            self.write_on_card(card, window, cx);
        }
    }

    pub(super) fn edit_whole_answer(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.bring_close(card, cx);
        self.edit_answer(card, window, cx);
    }

    /// Notes are only changed in the canvas view.
    pub(super) fn can_edit_note(&self, card: usize) -> bool {
        self.cards[card].is_note && !self.reader.is_shown
    }

    /// Tab on a card starts a branch. On a button it goes to the next one.
    pub(super) fn branch_or_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_on_card(window) {
            return self.step_stop(false, window, cx);
        }
        self.with_selected(Self::start_branch, window, cx);
    }

    /// The card being edited or the source of the open branch field.
    pub(super) fn card_in_writing(&self) -> Option<String> {
        let writing = self.writing.as_ref()?;
        writing.what.card().or(writing.parent.as_deref()).map(str::to_string)
    }

    /// Where a new branch comes from, and where it is written.
    pub(super) fn branch_in_writing(&self) -> Option<(Rect, Rect)> {
        let writing = self.writing.as_ref()?;
        let (Some(parent), What::New((x, y))) = (self.index_of(writing.parent.as_ref()?), &writing.what) else { return None };
        Some((self.cards[parent].frame(), Rect { x: *x, y: *y, w: CHILD_SIZE.0, h: NEW.1 }))
    }

    /// Changes a note on its card.
    pub(super) fn write_on_card(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        let Some(text) = self.canvas.as_ref().and_then(|canvas| canvas.document(&id)).map(|document| document.markdown.clone()) else { return };
        self.selection = None;
        self.write(What::Note(id), &text, self.edit_rows(card), Pictures::InText, window, cx);
    }

    /// On a low card the field grows past the card, as far as a new note does. It has the size that a person gave the card.
    fn edit_rows(&self, index: usize) -> usize {
        let card = self.cards[index].live();
        let tallest = if card.is_fixed { card.max_h } else { card.max_h.max(TALLEST) };
        let room = tallest - HEAD - FOOT - 2. * INSET.1;
        let letters = card::em_for(EM, card.text_scale) / EM;
        (room / (composer::EDIT_LINE * letters)).max(1.) as usize
    }

    /// Changes an answer where it stands.
    pub(super) fn write_answer(&mut self, id: String, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = None;
        // In the reader the field has the height of the pane at most, and its text scrolls.
        let pane = self.reader.index_of(&id).filter(|_| self.reader.is_shown).map(|pane| &self.reader.panes[pane]);
        let rows = if let Some(pane) = pane {
            let room = f32::from(self.reader_area().size.height) - BAR - FOOT - 3. * INSET.1;
            (room / (composer::EDIT_LINE * pane.em / EM)).max(3.) as usize
        } else if let Some(card) = self.index_of(&id) {
            self.edit_rows(card)
        } else {
            return;
        };
        self.write(What::Answer(id), text, rows, Pictures::InText, window, cx);
    }

    /// Changes a question where it stands.
    pub(super) fn write_question(&mut self, id: String, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = None;
        let mut rows = 10;
        if let Some(card) = self.index_of(&id).filter(|_| !self.reader.is_shown) {
            if self.cards[card].is_collapsed {
                self.collapse(card, fold::Scope::Card, cx);
            }
            // All of the question is in sight, however low the card is.
            let live = self.cards[card].live_mut();
            live.scroll = 0.;
            rows = ((live.max_h - HEAD - FOOT - 2. * card::INSET.2) / (QUESTION * PLAIN_LINE * card::em_for(EM, live.text_scale) / EM)).clamp(1., 10.) as usize;
        }
        self.write(What::Question(id), text, rows, Pictures::Ignored, window, cx);
    }

    /// Gives the question that is changed on its card as much room as its words need. The answer moves down.
    pub(super) fn make_room_for_question(&mut self, cx: &mut Context<Self>) {
        let writing = self.writing.as_ref().filter(|_| !self.reader.is_shown).and_then(|writing| match &writing.what {
            What::Question(id) => Some((self.index_of(id)?, f32::from(writing.field.read(cx).height) / writing.field.read(cx).scale)),
            _ => None,
        });
        for (index, card) in self.cards.iter_mut().enumerate() {
            let card = card.live_mut();
            let height = writing.filter(|(on, _)| *on == index).map(|(_, height)| {
                // Before the field was shown, the words are as tall as they were.
                if height > 0. { height } else { card.question.as_ref().map_or(QUESTION * PLAIN_LINE * card::em_for(EM, card.text_scale) / EM, |question| question.height) }
            });
            if std::mem::replace(&mut card.writing, height) != height {
                card.scroll_by(0.);
            }
        }
    }

    /// Waits for the pictures in the open field.
    pub(super) fn finish_pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.writing_in() else { return };
        for picture in field.update(cx, |field, _| field.finish_pictures()) {
            self.writing_event(field.clone(), &composer::Event::Picture(picture), window, cx);
        }
    }

    fn write(&mut self, what: What, text: &str, rows: usize, pictures: Pictures, window: &mut Window, cx: &mut Context<Self>) {
        self.glide = None;
        let purpose = match what {
            What::New(_) => Purpose::New,
            What::Note(ref id) => Purpose::Note { can_ask: self.canvas.as_ref().is_some_and(|canvas| canvas.can_become_question(id)) },
            What::Answer(ref id) if self.canvas.as_ref().and_then(|canvas| canvas.document(id)).is_some_and(|document| document.is_ask()) => Purpose::Answer,
            What::Answer(_) => Purpose::Document,
            What::Question(_) => Purpose::Question,
        };
        let field = cx.new(|cx| Composer::with_words(text, rows, purpose, pictures, window, cx));
        window.focus(&field.focus_handle(cx), cx);
        let events = cx.subscribe_in(&field, window, |canvas_view, field, event, window, cx| {
            // A panel borrows the keyboard. An explicit save must still be able to finish the edit.
            if matches!(event, composer::Event::Left) && (canvas_view.palette.is_some() || canvas_view.shortcuts.is_some()) {
                return;
            }
            canvas_view.writing_event(field.clone(), event, window, cx);
        });
        self.writing = Some(Writing { what, parent: None, field, saved: vec![], _events: events });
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
                cx.spawn_in(window, async move |canvas_view, cx| {
                    cx.background_executor().timer(Duration::from_millis(25)).await;
                    let _ = canvas_view.update_in(cx, |canvas_view, window, cx| canvas_view.writing_event(field, &composer::Event::Left, window, cx));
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
            composer::Event::Quick(key, text) => {
                if let Some(parent) = self.parent_in_writing() {
                    self.end_branch(|canvas_view, window, cx| canvas_view.ask(parent, None, text, Some(key), window, cx), window, cx);
                }
            }
            composer::Event::Typed => {
                if let Some(parent) = self.writing.as_ref().and_then(|writing| writing.parent.clone()) {
                    let words = field.read(cx).draft(cx);
                    self.keep_unsent(Field::Below(&parent), &words, cx);
                }
            }
            composer::Event::Reaction(_) => {}
        }
    }

    /// The card that a new one branches from, if it is still there.
    fn parent_in_writing(&self) -> Option<usize> {
        self.index_of(self.writing.as_ref()?.parent.as_ref()?)
    }

    /// Closes the field and makes a branch from it. The new card is selected, so that the next key goes on from it.
    fn end_branch(&mut self, make: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>), window: &mut Window, cx: &mut Context<Self>) {
        let has_keyboard = self.writing.as_ref().is_some_and(|writing| writing.field.focus_handle(cx).contains_focused(window, cx));
        self.end_writing(window, cx);
        let count = self.cards.len();
        make(self, window, cx);
        if has_keyboard && self.cards.len() > count {
            self.reach(count, window, cx);
        }
    }

    /// A question is asked again, or its changed words wait for the next time. Escape takes them back.
    fn question_event(&mut self, id: &str, field: &Entity<Composer>, event: &composer::Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            composer::Event::Ask(text) if self.is_question(id, text) => {
                self.keep_draft(id, Some(text), cx);
                self.end_writing(window, cx);
                self.rewrite(id, Scope::One, cx);
            }
            composer::Event::Close => {
                self.keep_draft(id, None, cx);
                self.end_writing(window, cx);
            }
            // A window that goes behind another one leaves the question open.
            composer::Event::Left if !field.focus_handle(cx).contains_focused(window, cx) => {
                let text = field.read(cx).draft(cx);
                self.keep_draft(id, Some(&text), cx);
                self.end_writing(window, cx);
            }
            _ => {}
        }
    }

    /// Saves pictures with the canvas. Returns whether all of them are saved.
    pub(super) fn save_pictures(&mut self, pictures: &[Picture], cx: &mut Context<Self>) -> bool {
        let Some(canvas) = &self.canvas else { return false };
        let mut saved = vec![];
        for picture in pictures {
            if let Err(error) = self.store.put_asset(&canvas.id, &picture.name, &picture.bytes) {
                self.delete_assets(&saved);
                self.show_toast(format!("Couldn't save those images. {error:#}"), cx);
                return false;
            }
            saved.push(picture.name.clone());
        }
        true
    }

    /// Deletes the pictures that the person took out of a text, unless something can still bring them back. In doubt a picture stays.
    pub(super) fn delete_unused(&mut self, before: &Document, cx: &App) {
        let shown = |document: &Document| assets::images_in(&document.markdown);
        let now = self.canvas.as_ref().and_then(|canvas| canvas.document(&before.id)).map(shown).unwrap_or_default();
        let mut names: Vec<String> = shown(before).difference(&now).cloned().collect();
        if names.is_empty() {
            return;
        }
        // Everything that is saved with the canvas: other documents, versions, words that were not sent, and changes of agents that wait or can be undone.
        let mut words = vec![];
        self.with_removed(|canvas| {
            words.push(Saved::of(canvas, &canvas.updated_at).into_copy().to_string());
            // An answer that is still arriving is not saved.
            words.extend(canvas.documents.values().filter(|document| document.is_pending).map(|document| format!("{}{}", document.markdown, document.origin)));
        });
        words.extend(self.writing_in().map(|field| field.read(cx).draft(cx)));
        words.extend(self.note.as_ref().and_then(|note| note.typed(cx)).map(|(_, words)| words));
        words.extend(self.conversions.values().map(|note| note.markdown.clone()));
        words.extend(cx.try_global::<Copied>().map(|copied| copied.0.clone()));
        names.retain(|name| !words.iter().any(|words| words.contains(name)));
        self.delete_assets(&names);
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
            } else if let Some(card) = card {
                self.write_note(card, text, cx);
                if asks {
                    self.turn_into_question(card, None, window, cx);
                }
            }
            return;
        }
        // Without the card it came from, a branch becomes a card of its own in the same place.
        if let Some(parent) = self.parent_in_writing() {
            let make = |canvas_view: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                if asks && !canvas_view.cards[parent].is_busy() { canvas_view.ask(parent, None, text, None, window, cx) } else { canvas_view.add_note(parent, None, text, true, cx) }
            };
            return self.end_branch(make, window, cx);
        }
        let What::New((x, y)) = writing.what else { return };
        let pictures = writing.field.read(cx).pictures.clone();
        if !self.save_pictures(&pictures, cx) {
            return;
        }
        let names: Vec<String> = pictures.into_iter().map(|picture| picture.name).collect();
        self.end_writing(window, cx);
        let (id, position, size) = (ids::uuid(), (x.into(), y.into()), Some((FREE.0.into(), FREE.1.into())));
        let Some(canvas) = &mut self.canvas else { return };
        let made = if asks {
            canvas.ask(Ask { document_id: id.clone(), question: text.to_string(), attachments: names, position, size, ..Default::default() }, &ids::now())
        } else {
            let parts: Vec<String> = Some(text.to_string()).filter(|text| !text.is_empty()).into_iter().chain(names.iter().map(|name| shown_in_text(name))).collect();
            canvas.create(New { id: id.clone(), markdown: parts.join("\n\n"), is_note: true, position, size, ..Default::default() }, &ids::now())
        };
        if let Err(error) = made {
            return self.show_toast(error.to_string(), cx);
        }
        self.add_card(&id, cx);
        if let Some(card) = self.index_of(&id) {
            // The letters on a card are larger than those in the field, so only the card knows how tall it has to be.
            let height = note_height(&self.cards[card]);
            self.cards[card].change(|card| card.max_h = height);
            self.cards[card].settled = Some(self.cards[card].open_height());
            if let Some(canvas) = &mut self.canvas {
                canvas.update(&id, Update { size: Some((NEW.0.into(), height.into())), ..Default::default() });
            }
        }
        // The first card of an empty canvas.
        if self.current.is_empty() {
            self.set_current(&id, window, cx);
        }
        if asks {
            self.start_answer(&id, cx);
        }
    }

    /// Changes the canvas in a way that can take cards off the canvas view. Words that someone still writes on such a card go with it.
    /// So do words on a card that gives way to the same card of another version. Otherwise they wait for the end of the edit, because Escape takes them back.
    pub(super) fn change_cards<T>(&mut self, change: impl Fn(&mut Canvas) -> T, cx: &App) -> Option<T> {
        let words = self.open_words(cx);
        let canvas = self.canvas.as_mut()?;
        if words.is_empty() {
            return Some(change(canvas));
        }
        let mut with_words = canvas.clone();
        for (what, text) in &words {
            match what {
                Open::Title(id) => with_words.update(id, Update { title: Some(text.clone()), ..Default::default() }),
                Open::Note(id) => with_words.update(id, Update { markdown: Some(text.clone()), ..Default::default() }),
                Open::Question(id) if with_words.document(id).is_some_and(|document| document.whole_question() == *text) => {}
                Open::Question(id) => with_words.set_draft(id, Some(text)),
                Open::Answer(id) => drop(with_words.edit_answer(id, text, &ids::now())),
            }
        }
        let read = |canvas: &Canvas| -> Vec<_> {
            let card = |(Open::Title(id) | Open::Note(id) | Open::Question(id) | Open::Answer(id), _): &(Open, String)| {
                let document = canvas.document(id)?;
                Some((document.title.clone(), document.markdown.clone(), canvas.draft(id).map(str::to_string)))
            };
            words.iter().map(card).collect()
        };
        let written = read(&with_words);
        let result = change(&mut with_words);
        if read(&with_words) == written {
            return Some(change(canvas));
        }
        // The document has these words now. A field that stayed open would put them into the other version too.
        *canvas = with_words;
        (self.writing, self.note, self.renaming) = (None, None, None);
        Some(result)
    }

    /// What someone writes on cards at the moment.
    fn open_words(&self, cx: &App) -> Vec<(Open, String)> {
        let writing = self.writing.as_ref().and_then(|writing| {
            let what = match writing.what.clone() {
                What::New(_) => return None,
                What::Note(id) => Open::Note(id),
                What::Answer(id) => Open::Answer(id),
                What::Question(id) => Open::Question(id),
            };
            Some((what, writing.field.read(cx).draft(cx)))
        });
        let note = self.note.as_ref().and_then(|note| note.typed(cx)).map(|(id, text)| (Open::Note(id), text));
        let title = self.renaming.as_ref().map(|renaming| renaming.typed(cx)).map(|(id, text)| (Open::Title(id), text));
        [writing, note, title].into_iter().flatten().collect()
    }

    /// Takes nothing over.
    fn drop_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.writing.as_mut().map(|writing| std::mem::take(&mut writing.saved)).unwrap_or_default();
        self.end_writing(window, cx);
        self.delete_assets(&saved);
    }

    fn end_writing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(writing) = self.writing.take() {
            if let Some(parent) = &writing.parent {
                self.keep_unsent(Field::Below(parent), "", cx);
            }
            // Saving can end the edit while a panel still offers commands for it.
            if self.palette.is_some() || self.shortcuts.is_some() || writing.field.focus_handle(cx).contains_focused(window, cx) {
                self.palette = None;
                self.shortcuts = None;
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// The field in which someone writes in the canvas view.
    pub(super) fn writing_in(&self) -> Option<Entity<Composer>> {
        self.writing.as_ref().map(|writing| writing.field.clone())
    }

    pub(super) fn is_writing_on(&self, id: &str) -> bool {
        self.writing.as_ref().is_some_and(|writing| writing.what.card() == Some(id))
    }

    /// The field in the reader, over the words that are changed. Notes are only changed in the canvas view.
    fn writing_in_pane(&self, writing: &Writing, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pane = self.reader.index_of(writing.what.card()?).filter(|_| !matches!(writing.what, What::Note(_)))?;
        let (view, shown) = (self.pane_view(pane), &self.reader.panes[pane]);
        let is_answer = matches!(writing.what, What::Answer(_));
        let top = strip_place(shown, &view).filter(|_| !is_answer).map_or(view.origin.y, |(strip, _)| strip.top());
        writing.field.update(cx, |field, cx| {
            (field.least, field.place) = (0., Place::Alone);
            field.set_size(1., shown.em / if is_answer { EM } else { reader::EM }, cx);
        });
        // It never reaches over the bar or below the window, however far the text is scrolled.
        let (first, last) = (view.clip.top() + px(BAR), view.clip.bottom() - writing.field.read(cx).height - px(INSET.1));
        let field = div().absolute().left(view.origin.x - px(INSET.0)).top((top - px(INSET.1)).min(last).max(first)).w(px(shown.layout_width() + 2. * INSET.0));
        Some(field.occlude().shadow_md().rounded(px(12.)).child(writing.field.clone()).into_any_element())
    }

    /// The field for a new card, in the place of that card. It looks like the field at selected text.
    fn new_field(&self, writing: &Writing, (x, y): (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scale = self.camera.scale;
        // A question in the empty canvas view is about the whole canvas, so the starting document has to be there. In an empty canvas the question starts it.
        let is_complete = self.canvas.as_ref().is_some_and(|canvas| canvas.documents.is_empty() || canvas.document(&canvas.root_id).is_some_and(|root| !root.is_pending));
        let can_ask = if writing.parent.is_some() { self.parent_in_writing().is_some_and(|parent| !self.cards[parent].is_busy()) } else { is_complete };
        let hint = self.field_hint(cx);
        writing.field.update(cx, |field, cx| {
            field.set_size(scale, 1., cx);
            field.set_can_ask(can_ask, hint, window, cx);
        });
        let width = if writing.parent.is_some() { CHILD_SIZE.0 } else { NEW.0 };
        floating(&writing.field, self.place(x, y), width, scale).into_any_element()
    }

    /// What is written, where it stands.
    pub(super) fn writing_field(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let writing = self.writing.as_ref()?;
        if self.reader.is_shown {
            return self.writing_in_pane(writing, cx);
        }
        let theme = *cx.global::<Theme>();
        let (camera, area, letters, (edge, line), question) = match &writing.what {
            What::New(at) => return (self.camera.scale >= BUTTONS / 2.).then(|| self.new_field(writing, *at, window, cx)),
            What::Note(id) | What::Answer(id) | What::Question(id) => {
                let card = self.index_of(id)?;
                let (camera, live) = (self.camera_of(card), self.cards[card].live());
                (camera, live.frame(), card::em_for(EM, live.text_scale) / EM, self.edge_of(card, live, camera.scale, &theme), live.writing.map(|_| live.question_origin()))
            }
        };
        let scale = camera.scale;
        // The field ends on the same pixels as the card that is painted behind it.
        let frame = camera.place_rect(area);
        let frame = Bounds::from_corners(window.pixel_snap_point(frame.origin), window.pixel_snap_point(frame.bottom_right()));
        let below = window.pixel_snap(camera.place(area.x, area.y + HEAD).y);
        let room = f32::from(frame.bottom() - below) / scale;
        let radius = px(RADIUS * scale);
        let place = match question {
            Some((x, y)) => Place::Question { left: camera.place(x, y).x - frame.left() - line, top: camera.place(x, y).y - below, width: px((text_width(area.w) - card::BAR) * scale), radius: radius - line },
            None => Place::Card { edge, line, radius },
        };
        writing.field.update(cx, |field, cx| {
            field.place = place;
            field.set_size(scale, letters, cx);
            field.least = room;
            field.set_can_ask(true, HINT, window, cx);
        });
        let field = writing.field.clone();
        let place = div().absolute().left(frame.left()).w(frame.size.width);
        let place = if question.is_some() {
            // Between its words and its buttons the card can be used, and the edge of the card stays free.
            place.left(frame.left() + line).w(frame.size.width - line * 2.).top(below).h(frame.bottom() - below - line).child(field)
        } else {
            place.top(below).occlude().child(field)
        };
        (scale >= BUTTONS / 2.).then(|| place.into_any_element())
    }
}

fn shown_in_text(name: &str) -> String {
    format!("![Pasted image](asset:{name})")
}
