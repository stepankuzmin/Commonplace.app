//! Lets a model write the text of a PDF from pictures of its pages, five at a time.

use super::{Source, draw::PdfFile, page::Page};
use crate::{
    ai::{self, Failure, Kind, Part, Provider, Stop, openai::{self, Model}, prompts},
    book::Canvas,
    settings::{self, Choice},
    store::Store,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use regex::Regex;
use serde_json::Value;
use std::{
    sync::{
        LazyLock,
        mpsc::{Receiver, RecvTimeoutError, channel},
    },
    time::Duration,
};

const BATCH: usize = 5;
/// The longest side of the picture of a page, and of a figure that is cut out of it.
const PAGE_EDGE: f64 = 2400.;
const FIGURE_EDGE: f64 = 2048.;
/// All figures of a document together.
const FIGURES: usize = 2 * 1024 * 1024;
const FILES: usize = 200;

/// What arrives while the text is written.
#[derive(Debug)]
pub enum Step {
    /// The whole text so far, and the last page in it.
    Text { text: String, page: u64 },
    End(Result<(), Failure>),
}

struct Job {
    provider: Provider,
    pdf_file: PdfFile,
    source: Source,
    store: Store,
    canvas: String,
    stop: Stop,
}

/// Writes the text on a thread of its own. `provider` runs there too.
pub fn start(store: Store, canvas: String, source: Source, provider: impl FnOnce() -> Result<Provider, Failure> + Send + 'static, receive: impl Fn(Step) + Send + 'static) -> Stop {
    let stop = Stop::default();
    let own = stop.clone();
    std::thread::Builder::new().name("pdf to text".into()).spawn(move || {
        let run = || {
            let pdf_file = store.asset(&canvas, &source.asset).and_then(|path| PdfFile::open(&path)).map_err(unreadable)?;
            Job { provider: provider()?, pdf_file, source, store, canvas, stop: own }.run(&receive)
        };
        receive(Step::End(run()));
    }).expect("a thread can start");
    stop
}

fn unreadable(error: anyhow::Error) -> Failure {
    Failure::new(Kind::Provider, error.to_string())
}

impl Job {
    fn run(&self, receive: &impl Fn(Step)) -> Result<(), Failure> {
        let batches: Vec<&[Page]> = self.source.pages.chunks(BATCH).collect();
        let (mut text, mut spent) = (String::new(), 0);
        // The next pages are asked about while the figures of these are cut out.
        let mut waiting = self.ask(batches[0], "")?;
        for (index, batch) in batches.iter().enumerate() {
            let tail_before = text.clone();
            let part = match self.answer(&waiting) {
                Err(failure) if failure.kind == Kind::TooLarge && batch.len() > 1 => self.halves(batch, &tail_before)?,
                answer => answer?,
            };
            if let Some(next) = batches.get(index + 1) {
                waiting = self.ask(next, &format!("{text}{part}"))?;
            }
            let part = with_figures(&self.pdf_file, &self.source, &self.store, &self.canvas, &part, index, &mut spent);
            if !text.is_empty() && !part.is_empty() {
                text += "\n\n";
            }
            text += &part;
            receive(Step::Text { text: text.clone(), page: batch.last().expect("a batch has a page").number });
        }
        Ok(())
    }

    /// Asks again with half of the pages when all of them were too much at once.
    fn halves(&self, batch: &[Page], tail: &str) -> Result<String, Failure> {
        let (first, second) = batch.split_at(batch.len().div_ceil(2));
        let first = self.answer(&self.ask(first, tail)?)?;
        let gap = |a: &str, b: &str| if a.is_empty() || b.is_empty() { "" } else { "\n\n" };
        let second = self.answer(&self.ask(second, &format!("{tail}{}{first}", gap(tail, &first)))?)?;
        Ok(format!("{first}{}{second}", gap(&first, &second)))
    }

    fn ask(&self, pages: &[Page], tail: &str) -> Result<(Stop, Receiver<Part>), Failure> {
        let encode = |page: &Page| Ok((page.number, format!("data:image/png;base64,{}", BASE64.encode(picture(&self.pdf_file, page)?))));
        let pictures = pages.iter().map(encode).collect::<Result<Vec<_>>>().map_err(unreadable)?;
        let (messages, provider) = (prompts::transcribe(&pictures, tail), self.provider.clone());
        let (sender, parts) = channel();
        Ok((ai::ask(move || Ok(provider), move || messages, 0.1, None, None, move |part| drop(sender.send(part))), parts))
    }

    fn answer(&self, (stop, parts): &(Stop, Receiver<Part>)) -> Result<String, Failure> {
        let mut text = String::new();
        loop {
            if self.stop.is_stopped() {
                stop.stop();
                return Err(Failure::new(Kind::Stopped, "Stopped."));
            }
            match parts.recv_timeout(Duration::from_millis(100)) {
                Ok(Part::Text(part)) => text += &part,
                Ok(Part::End(end)) => return end.map(|_| text.trim().to_string()),
                Ok(Part::Title(_)) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err(Failure::new(Kind::Provider, "The provider did not answer.")),
            }
        }
    }
}

/// Cuts out the figures that the model points at. A figure that cannot be cut out leaves its caption.
/// `batch` makes the names of the files different, and `spent` counts the bytes of all figures so far.
pub fn with_figures(pdf_file: &PdfFile, source: &Source, store: &Store, canvas: &str, text: &str, batch: usize, spent: &mut usize) -> String {
    static FIGURE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[([^\]\n]*)\]\(figure:page-(\d{1,6}):([^\s)]+)\)").expect("the pattern is right"));
    let mut count = 0;
    let replaced = FIGURE.replace_all(text, |found: &regex::Captures| {
        let caption = &found[1];
        let mut cut = || {
            let page = source.pages.iter().find(|page| found[2].parse() == Ok(page.number)).context("There is no such page.")?;
            let share = share(&found[3]).context("There is no such place.")?;
            ensure!(*spent < FIGURES && store.files(canvas)?.len() < FILES, "There are too many figures.");
            count += 1;
            let name = format!("fig-p{:03}-{}.png", page.number, batch * 20 + count);
            let picture = pdf_file.crop(page, page.share(share), 0., FIGURE_EDGE)?;
            ensure!(*spent + picture.len() <= FIGURES, "The figures are too large.");
            store.replace_asset(canvas, &name, &picture)?;
            *spent += picture.len();
            Ok(name)
        };
        match cut() {
            Ok::<String, anyhow::Error>(name) => format!("![{caption}](asset:{name})"),
            Err(_) => format!("*{}*", if caption.is_empty() { "Figure" } else { caption }),
        }
    });
    replaced.into_owned()
}

/// A picture of a whole page.
pub fn picture(pdf_file: &PdfFile, page: &Page) -> Result<Vec<u8>> {
    pdf_file.crop(page, page.view, 0., PAGE_EDGE)
}

/// `x,y,w,h` as shares of the page. As in JavaScript, nothing between two commas is a zero.
fn share(text: &str) -> Option<[f64; 4]> {
    let numbers: Vec<f64> = text.split(',').map(|part| if part.is_empty() { Some(0.) } else { part.parse().ok().filter(|n: &f64| n.is_finite()) }).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// Notes in the document that the model starts to write its text. The text of the PDF waits there in case it fails.
pub fn begin(canvas: &mut Canvas, id: &str) -> Option<Source> {
    let document = canvas.document(id)?;
    let (source, original) = (Source::of(document)?, document.markdown.clone());
    let mut pdf = document.extension("pdf").clone();
    (pdf["converting"], pdf["converted"], pdf["original_markdown"]) = (true.into(), false.into(), original.into());
    canvas.set_extension(id, "pdf", pdf);
    Some(source)
}

/// The text is complete, or the PDF gets its own text back.
pub fn finish(canvas: &mut Canvas, id: &str, is_complete: bool) {
    let Some(document) = canvas.document(id) else { return };
    let (mut pdf, text) = (document.extension("pdf").clone(), document.markdown.clone());
    (pdf["converting"], pdf["converted"]) = (false.into(), is_complete.into());
    if is_complete {
        canvas.answer(id, None, Some(&text), None);
    } else if let Some(original) = pdf["original_markdown"].as_str() {
        canvas.progress(id, original, None);
    }
    canvas.set_extension(id, "pdf", pdf);
}

/// Gives PDFs their own text back when the app ended while a model was writing. An agent goes on with its work by itself.
pub fn undo_unfinished(canvas: &mut Canvas) -> Vec<String> {
    let is_unfinished = |pdf: &Value| pdf["version"] == 2 && pdf["converting"] == true && pdf["convert_request"] != true;
    let unfinished: Vec<String> = canvas.documents.values().filter(|document| is_unfinished(document.extension("pdf"))).map(|document| document.id.clone()).collect();
    unfinished.iter().for_each(|id| finish(canvas, id, false));
    unfinished
}

/// Whether the chosen model can read pictures of pages, or what to do about it. It may ask a local server, so it belongs on another thread.
pub fn can_read(store: &Store) -> Result<(), String> {
    let choice = settings::chosen(store);
    let model = settings::setting(store, choice, "transcribe-model");
    if choice != Choice::Ollama {
        let has_model = choice.agent().is_some() || !model.trim().is_empty();
        return if has_model { Ok(()) } else { Err("Choose a PDF transcription model in Model settings.".into()) };
    }
    let Ok(models) = openai::models(&settings::setting(store, choice, "address"), None) else {
        return Err("PDF transcription is disabled because Commonplace couldn't verify a local vision model. Check the local endpoint in Model settings.".into());
    };
    can_see(&models, model.trim()).map_err(str::to_string)
}

fn can_see(models: &[Model], chosen: &str) -> Result<(), &'static str> {
    let sees = |model: &&Model| model.sees == Some(true);
    match models.iter().find(sees) {
        _ if models.is_empty() => Err("PDF transcription is disabled because no local models are installed."),
        None if models.iter().any(|model| model.sees.is_none()) => Err("PDF transcription is disabled because Commonplace couldn't confirm that an installed local model supports vision."),
        None => Err("Install a local model that supports vision to enable PDF transcription."),
        Some(_) if models.iter().filter(sees).any(|model| model.id == chosen) => Ok(()),
        Some(_) => Err("Choose an installed vision model for PDF transcription in Model settings."),
    }
}

#[test]
fn only_an_installed_model_that_sees_can_read_pages() {
    let model = |id: &str, sees| Model { id: id.into(), name: id.into(), sees, acts: Some(true), reasoning: vec![], default_reasoning: String::new(), price: None };
    let (blind, seeing, unknown) = (model("a", Some(false)), model("b", Some(true)), model("c", None));
    assert_eq!(can_see(&[blind.clone(), seeing.clone()], "b"), Ok(()));
    assert!(can_see(&[blind.clone(), seeing], "a").unwrap_err().starts_with("Choose an installed vision model"));
    assert!(can_see(&[blind.clone(), unknown], "a").unwrap_err().contains("couldn't confirm"));
    assert!(can_see(&[blind], "a").unwrap_err().starts_with("Install a local model"));
    assert!(can_see(&[], "a").unwrap_err().contains("no local models"));
}
