//! Gets answers from AI providers.

pub mod agents;
pub mod client;
pub mod ollama;
pub mod openai;
pub mod prompts;
pub mod sign_in;
pub mod title;
pub mod tools;
pub mod web;

use agents::Agent;
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use title::TitleReader;

/// Why there is no answer. The kind decides which help the app offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The key is missing or wrong.
    Key,
    /// The provider does not take the key.
    Refused,
    /// Something else in the settings has to change.
    Settings,
    Network,
    /// The provider refused or failed.
    Provider,
    /// The command-line tool is not installed.
    Missing,
    SignedOut,
    Model,
    /// The question is too long, or its pictures are too large.
    TooLarge,
    /// The model cannot look at pictures.
    NoImages,
    /// The person stopped it.
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub kind: Kind,
    pub message: String,
}

impl Failure {
    pub fn new(kind: Kind, message: impl Into<String>) -> Failure {
        Failure { kind, message: message.into() }
    }
}

/// Who answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Provider {
    Server(openai::Server),
    Agent {
        agent: Agent,
        model: String,
        reasoning: String,
        /// Where Codex keeps the settings that this app gives it.
        home: PathBuf,
    },
}

/// What arrives while an answer is written.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Title(String),
    Text(String),
    /// The model that answered, or the reason the answer failed.
    End(Result<String, Failure>),
}

/// Stops an answer from any thread. Dropping it changes nothing.
#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    is_stopped: bool,
    cancel: Option<Box<dyn Fn() + Send>>,
}

impl Stop {
    pub fn stop(&self) {
        let mut state = self.0.lock().expect("no thread panics with it");
        state.is_stopped = true;
        if let Some(cancel) = state.cancel.take() {
            cancel();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.0.lock().expect("no thread panics with it").is_stopped
    }

    pub(crate) fn set(&self, cancel: impl Fn() + Send + 'static) {
        let mut state = self.0.lock().expect("no thread panics with it");
        if state.is_stopped { cancel() } else { state.cancel = Some(Box::new(cancel)) }
    }
}

/// Asks on a thread of its own and hands every part to `receive`. With a fallback title, the first line may be `TITLE: …`.
/// `provider` and `messages` run on that thread too, because the Keychain takes 30 ms to hand out a key, and pictures have to be read.
pub fn ask(provider: impl FnOnce() -> Result<Provider, Failure> + Send + 'static, messages: impl FnOnce() -> Value + Send + 'static, temperature: f64, fallback_title: Option<String>, tools: Option<tools::Tools>, receive: impl Fn(Part) + Send + 'static) -> Stop {
    let stop = Stop::default();
    let stopping = stop.clone();
    std::thread::Builder::new().name("answer".into()).spawn(move || {
        let provider = match provider() {
            Ok(provider) => provider,
            Err(failure) => return receive(Part::End(Err(failure))),
        };
        let messages = messages();
        let mut title = fallback_title.as_deref().map(TitleReader::new);
        let mut has_title = false;
        let mut push = |title: &mut Option<TitleReader>, piece: Option<&str>| {
            let text = match (title.as_mut(), piece) {
                (Some(title), Some(piece)) => title.push(piece),
                (Some(title), None) => title.finish(),
                (None, piece) => piece.unwrap_or_default().to_string(),
            };
            if let Some(found) = title.as_ref().and_then(|title| title.title.clone()).filter(|_| !std::mem::replace(&mut has_title, title.as_ref().is_some_and(|title| title.title.is_some()))) {
                receive(Part::Title(found));
            }
            if !text.is_empty() {
                receive(Part::Text(text));
            }
        };
        let result = {
            let text = |piece: &str| push(&mut title, Some(piece));
            match &provider {
                Provider::Server(server) => openai::stream(server, &messages, temperature, tools.as_ref(), |cancel| stopping.set(move || cancel.cancel()), text),
                Provider::Agent { agent, model, reasoning, home } => agents::stream(*agent, agents::Turn { model, reasoning, messages: &messages, home, tools: tools.as_ref() }, |cancel| stopping.set(move || cancel.cancel()), text),
            }
        };
        if result.is_ok() {
            push(&mut title, None);
        }
        // A stopped request ends with an error of its own, which means nothing to the person who stopped it.
        receive(Part::End(if stopping.is_stopped() { Err(Failure::new(Kind::Stopped, "Stopped.")) } else { result }));
    }).expect("a thread can start");
    stop
}

#[cfg(test)]
pub(crate) mod tests;
