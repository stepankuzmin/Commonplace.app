//! "Create text version": a model writes the text of a PDF, and the text takes the place of the pages.

use super::Canvas;
use crate::{
    ai::{Failure, Kind, Stop},
    canvas::card::{Card, Tail},
    pdf::{Source, convert::{self, Step}},
    settings,
    settings_sheet::Purpose,
};
use futures::StreamExt;
use gpui::{AppContext, Context, Task};
use std::sync::Arc;

pub(super) struct Converting {
    stop: Stop,
    /// The last page that is written, and how many there are.
    page: u64,
    pages: usize,
    _steps: Task<()>,
}

/// Whether a model can read pictures of pages, or why not. None while it is being found out.
#[derive(Default)]
pub(super) struct Reader {
    answer: Option<Result<(), String>>,
    check: Option<Task<()>>,
}

impl super::Pdfs {
    /// Whether the chosen model writes the text of this document now.
    pub fn has_model_at(&self, id: &str) -> bool {
        self.converting.contains_key(id)
    }
}

impl Canvas {
    /// Whether the button for a text version belongs on the bar: nothing was asked about the PDF yet.
    pub(super) fn can_convert(&self, card: usize) -> bool {
        self.cards[card].is_pdf && self.children[card].iter().all(|child| self.cards[*child].is_note)
    }

    /// Whether the button can be pressed. Until it is known, it looks as if it cannot.
    pub(super) fn has_page_reader(&self) -> bool {
        self.pdfs.agent.is_some() || matches!(self.pdfs.reader.answer, Some(Ok(())))
    }

    /// Finds out on another thread whether a model can read pages, because it may ask a local server.
    pub(super) fn check_page_reader(&mut self, cx: &mut Context<Self>) {
        if self.pdfs.reader.check.is_some() {
            return;
        }
        let store = self.store.clone();
        let check = cx.background_spawn(async move { convert::can_read(&store) });
        self.pdfs.reader.check = Some(cx.spawn(async move |canvas, cx| {
            let answer = check.await;
            let _ = canvas.update(cx, |canvas, cx| {
                canvas.pdfs.reader.answer = Some(answer);
                cx.notify();
            });
        }));
    }

    /// The settings may name another model now.
    pub(in crate::canvas) fn forget_page_reader(&mut self) {
        self.pdfs.reader = Reader::default();
    }

    pub(in crate::canvas) fn start_text_version(&mut self, card: usize, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        if !self.can_convert(card) || self.pdfs.converting.contains_key(&id) {
            return;
        }
        if self.ask_agent_for_text(&id, cx) {
            return;
        }
        match self.pdfs.reader.answer.clone() {
            Some(Ok(())) => {}
            reason => {
                self.forget_page_reader();
                self.check_page_reader(cx);
                let reason = reason.and_then(Result::err).unwrap_or_else(|| "Checking which models can read PDF pages…".into());
                return self.show_toast_with(reason, "Settings", |canvas, window, cx| canvas.open_setup(Purpose::Settings, None, window, cx), cx);
            }
        }
        let Some(book) = &mut self.book else { return };
        let Some(source) = convert::begin(book, &id) else { return };
        let (pages, book_id) = (source.pages.len(), book.id.clone());
        let (sender, mut steps) = futures::channel::mpsc::unbounded();
        let store = self.store.clone();
        let stop = convert::start(self.store.clone(), book_id, source, move || settings::transcriber(&store), move |step| drop(sender.unbounded_send(step)));
        let own_id = id.clone();
        let receiving = cx.spawn(async move |canvas, cx| {
            while let Some(step) = steps.next().await {
                if canvas.update(cx, |canvas, cx| canvas.text_arrived(&own_id, step, cx)).is_err() {
                    return;
                }
            }
        });
        self.pdfs.converting.insert(id, Converting { stop, page: 0, pages, _steps: receiving });
        self.cards[card].change(Card::show_converting);
        self.save_soon(false, cx);
        cx.notify();
    }

    pub(in crate::canvas) fn text_arrived(&mut self, id: &str, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Text { text, page } => {
                let (Some(converting), Some(book)) = (self.pdfs.converting.get_mut(id), &mut self.book) else { return };
                converting.page = page;
                book.progress(id, &text, None);
                self.lay_out_soon(id, cx);
                self.save_soon(false, cx);
            }
            Step::End(end) => self.end_text_version(id, end, cx),
        }
        cx.notify();
    }

    /// Shows the finished text, or the pages again.
    fn end_text_version(&mut self, id: &str, end: Result<(), Failure>, cx: &mut Context<Self>) {
        let (Some(_), Some(book)) = (self.pdfs.converting.remove(id), &mut self.book) else { return };
        convert::finish(book, id, end.is_ok());
        self.show_pages_again(id);
        self.lay_out_soon(id, cx);
        self.save_soon(false, cx);
        if let Err(failure) = end
            && failure.kind != Kind::Stopped
        {
            self.show_toast(format!("Couldn't create a text version of this PDF. {}", failure.message), cx);
        }
    }

    /// Makes a card show what its document is now: pages or text.
    pub(in crate::canvas) fn show_pages_again(&mut self, id: &str) {
        let is_pdf = self.book.as_ref().and_then(|book| book.node(id)).and_then(Source::shown).is_some();
        if let Some(card) = self.index_of(id) {
            self.cards[card].change(|card| {
                (card.is_pdf, card.is_converting, card.tail) = (is_pdf, false, Tail::None);
                if is_pdf {
                    card.set_text(Arc::default(), Arc::default());
                }
            });
        }
    }

    pub(in crate::canvas) fn stop_text_version(&mut self, card: usize, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        match self.pdfs.converting.get(&id) {
            Some(converting) => converting.stop.stop(),
            None => self.give_up_agent_text(&id, cx),
        }
    }

    /// Ends every conversion at once, for another document or for the end of the app.
    pub(in crate::canvas) fn stop_text_versions(&mut self) {
        for (id, converting) in std::mem::take(&mut self.pdfs.converting) {
            converting.stop.stop();
            if let Some(book) = &mut self.book {
                convert::finish(book, &id, false);
                self.is_document_changed = true;
            }
            self.show_pages_again(&id);
        }
    }

    /// Gives PDFs their pages back when the app ended while a model was writing.
    pub(in crate::canvas) fn undo_unfinished_texts(&mut self, cx: &mut Context<Self>) {
        let unfinished = self.book.as_mut().map(convert::undo_unfinished).unwrap_or_default();
        for id in unfinished {
            self.show_pages_again(&id);
            self.save_soon(false, cx);
        }
    }

    /// The words on the bar while the text is written.
    pub(in crate::canvas) fn text_version_words(&self, card: usize) -> Option<String> {
        if self.cards[card].is_converting && !self.pdfs.has_model_at(&self.cards[card].id) {
            return Some(if self.pdfs.agent == Some(false) { "Creating text version" } else { "Saved — waiting for the agent" }.into());
        }
        let Converting { page, pages, .. } = self.pdfs.converting.get(&self.cards[card].id)?;
        Some(match *page {
            0 => format!("Creating text version — {pages} {}", if *pages == 1 { "page" } else { "pages" }),
            page if page < *pages as u64 => format!("Creating text version — page {page} of {pages}"),
            _ => "Creating text version".into(),
        })
    }

}
