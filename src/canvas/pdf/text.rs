//! "Create transcription": a model writes the text of a PDF, and the text takes the place of the pages.

use super::CanvasView;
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

pub(super) struct Transcribing {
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
        self.transcribing.contains_key(id)
    }
}

impl CanvasView {
    /// Whether the button for a text version belongs on the bar: nothing was asked about the PDF yet.
    pub(super) fn can_transcribe(&self, card: usize) -> bool {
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
        self.pdfs.reader.check = Some(cx.spawn(async move |canvas_view, cx| {
            let answer = check.await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                canvas_view.pdfs.reader.answer = Some(answer);
                cx.notify();
            });
        }));
    }

    /// The settings may name another model now.
    pub(in crate::canvas) fn forget_page_reader(&mut self) {
        self.pdfs.reader = Reader::default();
    }

    pub(in crate::canvas) fn start_transcription(&mut self, card: usize, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        if !self.can_transcribe(card) || self.pdfs.transcribing.contains_key(&id) {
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
                return self.show_toast_with(reason, "Settings", |canvas_view, window, cx| canvas_view.open_setup(Purpose::Settings, None, window, cx), cx);
            }
        }
        let Some(canvas) = &mut self.canvas else { return };
        let Some(source) = convert::begin(canvas, &id) else { return };
        let (pages, canvas_id) = (source.pages.len(), canvas.id.clone());
        let (sender, mut steps) = futures::channel::mpsc::unbounded();
        let store = self.store.clone();
        let stop = convert::start(self.store.clone(), canvas_id, source, move || settings::transcriber(&store), move |step| drop(sender.unbounded_send(step)));
        let own_id = id.clone();
        let receiving = cx.spawn(async move |canvas_view, cx| {
            while let Some(step) = steps.next().await {
                if canvas_view.update(cx, |canvas_view, cx| canvas_view.text_arrived(&own_id, step, cx)).is_err() {
                    return;
                }
            }
        });
        self.pdfs.transcribing.insert(id, Transcribing { stop, page: 0, pages, _steps: receiving });
        self.cards[card].change(Card::show_transcribing);
        self.save_soon(false, cx);
        cx.notify();
    }

    pub(in crate::canvas) fn text_arrived(&mut self, id: &str, step: Step, cx: &mut Context<Self>) {
        match step {
            Step::Text { text, page } => {
                let (Some(transcribing), Some(canvas)) = (self.pdfs.transcribing.get_mut(id), &mut self.canvas) else { return };
                transcribing.page = page;
                canvas.progress(id, &text, None);
                self.lay_out_soon(id, cx);
                self.save_soon(false, cx);
            }
            Step::End(end) => self.end_transcription(id, end, cx),
        }
        cx.notify();
    }

    /// Shows the finished text, or the pages again.
    fn end_transcription(&mut self, id: &str, end: Result<(), Failure>, cx: &mut Context<Self>) {
        let (Some(_), Some(canvas)) = (self.pdfs.transcribing.remove(id), &mut self.canvas) else { return };
        convert::finish(canvas, id, end.is_ok());
        self.show_pages_again(id);
        self.lay_out_soon(id, cx);
        self.save_soon(false, cx);
        if let Err(failure) = end
            && failure.kind != Kind::Stopped
        {
            self.show_toast(format!("Couldn't create a transcription of this PDF. {}", failure.message), cx);
        }
    }

    /// Makes a card show what its document is now: pages or text.
    pub(in crate::canvas) fn show_pages_again(&mut self, id: &str) {
        let is_pdf = self.canvas.as_ref().and_then(|canvas| canvas.document(id)).and_then(Source::shown).is_some();
        if let Some(card) = self.index_of(id) {
            self.cards[card].change(|card| {
                (card.is_pdf, card.is_transcribing, card.tail) = (is_pdf, false, Tail::None);
                if is_pdf {
                    card.set_text(Arc::default(), Arc::default());
                }
            });
        }
    }

    pub(in crate::canvas) fn stop_transcription(&mut self, card: usize, cx: &mut Context<Self>) {
        let id = self.cards[card].id.clone();
        match self.pdfs.transcribing.get(&id) {
            Some(transcribing) => transcribing.stop.stop(),
            None => self.give_up_agent_text(&id, cx),
        }
    }

    /// Ends every conversion at once, for another document or for the end of the app.
    pub(in crate::canvas) fn stop_transcriptions(&mut self) {
        for (id, transcribing) in std::mem::take(&mut self.pdfs.transcribing) {
            transcribing.stop.stop();
            if let Some(canvas) = &mut self.canvas {
                convert::finish(canvas, &id, false);
                self.is_canvas_changed = true;
            }
            self.show_pages_again(&id);
        }
    }

    /// Gives PDFs their pages back when the app ended while a model was writing.
    pub(in crate::canvas) fn undo_unfinished_texts(&mut self, cx: &mut Context<Self>) {
        let unfinished = self.canvas.as_mut().map(convert::undo_unfinished).unwrap_or_default();
        for id in unfinished {
            self.show_pages_again(&id);
            self.save_soon(false, cx);
        }
    }

    /// The words on the bar while the text is written.
    pub(in crate::canvas) fn transcription_words(&self, card: usize) -> Option<String> {
        if self.cards[card].is_transcribing && !self.pdfs.has_model_at(&self.cards[card].id) {
            return Some(if self.pdfs.agent == Some(false) { "Creating transcription" } else { "Saved, waiting for the agent" }.into());
        }
        let Transcribing { page, pages, .. } = self.pdfs.transcribing.get(&self.cards[card].id)?;
        Some(match *page {
            0 => format!("Creating transcription, {pages} {}", if *pages == 1 { "page" } else { "pages" }),
            page if page < *pages as u64 => format!("Creating transcription, page {page} of {pages}"),
            _ => "Creating transcription".into(),
        })
    }

}
