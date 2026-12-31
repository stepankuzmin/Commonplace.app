//! Who answers: the five providers, each with what it needs to work.

use super::{Event, Sheet, picker::Picker};
use crate::{
    ai::{
        Failure, Kind, agents,
        ollama::{self, Progress},
        openai::{self, Model},
        web::Cancel,
    },
    controls::{self, press, primary, quiet_as, text_action},
    settings::{self, CHOICES, Choice, key},
    store::Store,
    theme::Theme,
};
use futures::StreamExt;
use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Div, Entity, Focusable, FontWeight, Hsla, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, div, prelude::FluentBuilder, px, relative,
};
use gpui_base::input::{Input, InputEvent, InputState};
use std::{sync::Arc, time::Duration};

const KEYS_PAGE: &str = "https://openrouter.ai/keys";
/// The field for the key waits this long for the next letter.
const TYPING: Duration = Duration::from_millis(350);

/// Why the settings of the model are open.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    Settings,
    Setup,
    /// Something failed. The person reads what, and the question is asked again afterwards.
    Recovery(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Use {
    Answers,
    Pages,
}

impl Use {
    pub fn setting(self) -> &'static str {
        match self {
            Use::Answers => "model",
            Use::Pages => "transcribe-model",
        }
    }
}

/// What the provider has said about itself.
#[derive(Clone)]
pub(super) enum Look {
    Idle,
    Looking,
    Found(Arc<Vec<Model>>),
    Failed(Failure),
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Idle,
    Busy,
    Good,
    Bad,
}

pub(super) struct Pane {
    pub choice: Choice,
    purpose: Purpose,
    pub is_ready: bool,
    pub look: Look,
    _look: Option<Task<()>>,
    pub picker: Option<Picker>,
    key: Entity<InputState>,
    is_key_shown: bool,
    /// Whether the Keychain has a key for this provider. The key itself is never shown again.
    pub has_key: bool,
    /// The last key that was checked, so that leaving the field does not check it again.
    checked: String,
    key_status: (String, Tone),
    _key: Option<Task<()>>,
    address: Entity<InputState>,
    is_connection_open: bool,
    is_copied: bool,
    download: Option<(Progress, Option<Cancel>)>,
    download_problem: String,
    /// What came of the test of a model that the person typed.
    trial: Option<(String, Tone)>,
    _trial: Option<Task<()>>,
    _download: Option<Task<()>>,
    _events: [Subscription; 2],
}

fn key_hint(choice: Choice) -> String {
    match choice {
        Choice::Custom => "Optional. Stored only in your Keychain, sent only to your endpoint.".into(),
        _ => format!("Stored only in your Keychain, sent directly to {}.", choice.name()),
    }
}

impl Pane {
    pub fn new(store: &Store, purpose: Purpose, window: &mut Window, cx: &mut Context<Sheet>) -> Pane {
        let choice = settings::chosen(store);
        let key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(if choice == Choice::OpenRouter { "sk-or-v1-…" } else { "API key" }));
        let hint = if choice == Choice::Ollama { "http://localhost:11434/v1" } else { "https://api.example.com/v1" };
        let address = cx.new(|cx| InputState::new(window, cx).default_value(settings::setting(store, choice, "address")).placeholder(hint));
        let events = [
            cx.subscribe_in(&key, window, |sheet, _, event, window, cx| match event {
                InputEvent::Change => sheet.check_key_soon(window, cx),
                InputEvent::Blur => sheet.check_key(window, cx),
                InputEvent::PressEnter { .. } => {
                    sheet.check_key(window, cx);
                    window.focus(&sheet.focus, cx);
                }
                InputEvent::Focus => {}
            }),
            cx.subscribe_in(&address, window, |sheet, _, event, window, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    sheet.take_address(window, cx);
                }
            }),
        ];
        Pane {
            choice,
            purpose,
            is_ready: true,
            look: Look::Idle,
            _look: None,
            picker: None,
            key,
            is_key_shown: false,
            has_key: false,
            checked: String::new(),
            key_status: (key_hint(choice), Tone::Idle),
            _key: None,
            address,
            is_connection_open: false,
            is_copied: false,
            download: None,
            download_problem: String::new(),
            trial: None,
            _trial: None,
            _download: None,
            _events: events,
        }
    }

    pub fn focus_key(&self, window: &mut Window, cx: &mut App) {
        if self.choice.has_key() {
            window.focus(&self.key.focus_handle(cx), cx);
        }
    }

    #[cfg(test)]
    pub fn trial_words(&self) -> &str {
        self.trial.as_ref().map_or("", |(words, _)| words)
    }

    #[cfg(test)]
    pub fn address_field(&self) -> Entity<InputState> {
        self.address.clone()
    }

    pub(super) fn models(&self) -> &[Model] {
        if let Look::Found(models) = &self.look { models } else { &[] }
    }
}

/// What the thread of a download says.
enum Step {
    Started(Cancel),
    Progress(Progress),
    Failed(String),
}

/// The model that answers, how hard it thinks, and the model that reads pages.
#[derive(Clone, Debug, PartialEq)]
struct Picks {
    model: String,
    reasoning: String,
    reader: String,
}

/// The models that can answer. One that cannot use tools could not work with the books.
pub(super) fn acting(models: &[Model]) -> impl Iterator<Item = &Model> {
    models.iter().filter(|model| model.acts == Some(true))
}

/// Keeps what the person has picked as long as the provider offers it, and picks something that works otherwise.
fn settle(choice: Choice, picks: Picks, models: &[Model], is_ready: bool) -> Picks {
    let Some(first) = acting(models).next() else { return picks };
    let Picks { mut model, mut reasoning, mut reader } = picks;
    let has = |id: &str| acting(models).any(|model| model.id == id);
    let seeing = || models.iter().filter(|model| model.sees == Some(true));
    // A server that the person has set up may know models that it does not list.
    if !has(&model) && (choice.agent().is_some() || !is_ready) {
        model = first.id.clone();
    }
    if choice.agent().is_some() {
        let picked = models.iter().find(|other| other.id == model).unwrap_or(first);
        if !picked.reasoning.contains(&reasoning) {
            reasoning = picked.default_reasoning.clone();
        }
        if !seeing().any(|other| other.id == reader) {
            reader = seeing().next().map(|model| model.id.clone()).unwrap_or_default();
        }
    } else if choice == Choice::Ollama {
        if seeing().next().is_some() && !seeing().any(|other| other.id == reader) {
            reader = seeing().find(|other| other.id == model).or(seeing().next()).map(|model| model.id.clone()).unwrap_or_default();
        }
    } else if reader.trim().is_empty() {
        // Nothing here can tell which model sees pictures, so the one that answers reads pages too.
        reader = model.clone();
    }
    Picks { model, reasoning, reader }
}

/// Adds what this app found out about models of which the server says nothing.
fn with_known(mut models: Vec<Model>, known: &[String]) -> Vec<Model> {
    for id in known {
        match models.iter_mut().find(|model| model.id == *id) {
            Some(model) => model.acts = Some(true),
            None => models.push(Model { id: id.clone(), name: id.clone(), sees: None, acts: Some(true), reasoning: vec![], default_reasoning: String::new(), price: None }),
        }
    }
    models
}

/// Why the endpoint of the person did not list its models.
fn endpoint_problem(failure: &Failure, address: &str, has_key: bool) -> String {
    let host = url::Url::parse(address).ok().and_then(|url| Some(format!("{}{}", url.host_str()?, url.port().map(|port| format!(":{port}")).unwrap_or_default()))).unwrap_or("that endpoint".into());
    match failure.kind {
        Kind::Key if has_key => "This endpoint rejected the key.".into(),
        Kind::Key => "This endpoint needs an API key.".into(),
        Kind::Network => format!("Couldn't reach {host}. Check the address, and that the server is running."),
        _ => failure.message.clone(),
    }
}

fn reasoning_name(effort: &str) -> String {
    match effort {
        "xhigh" => "X-High".into(),
        _ => effort.chars().next().map(|first| first.to_uppercase().collect::<String>() + &effort[first.len_utf8()..]).unwrap_or_default(),
    }
}

fn plural(count: usize) -> String {
    format!("{count} {}", if count == 1 { "model" } else { "models" })
}

impl Sheet {
    fn choose_provider(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.choice == choice {
            return;
        }
        let result = settings::choose(&self.store, choice);
        let purpose = match self.model.purpose {
            // What failed was the other provider, but the question still waits.
            Purpose::Recovery(_) => Purpose::Recovery(String::new()),
            ref purpose => purpose.clone(),
        };
        self.model = Pane::new(&self.store, purpose, window, cx);
        self.keep(result, cx);
        cx.emit(Event::Provider);
        self.look_up(window, cx);
    }

    /// Asks the provider what it offers and whether it can answer at all.
    pub(super) fn look_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.model.choice;
        // While a tool is missing or signed out, it is asked again and again, and the words stay until something changes.
        if !matches!((&self.model.look, choice.agent()), (Look::Failed(_), Some(_))) {
            self.model.look = Look::Looking;
        }
        self.model.download_problem.clear();
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            let address = settings::setting(&store, choice, "address");
            let key = settings::key(&store, choice);
            let is_ready = settings::is_ready(&store);
            let mut words = None;
            let look = match choice {
                Choice::OpenRouter => {
                    words = key.as_ref().map(|key| key::check(&address, key));
                    Look::Idle
                }
                Choice::Custom if address.trim().is_empty() => Look::Idle,
                Choice::Custom => match settings::check_address(&address) {
                    Ok(()) => openai::models(&address, key.as_deref()).map(|models| Arc::new(with_known(models, &settings::known_to_act(&store, choice)))).map_or_else(Look::Failed, Look::Found),
                    Err(error) => Look::Failed(Failure::new(Kind::Settings, error.to_string())),
                },
                Choice::Ollama => ollama::models(&address).map(Arc::new).map_or_else(Look::Failed, Look::Found),
                Choice::Claude | Choice::Codex => {
                    let agent = choice.agent().expect("these two are tools");
                    agents::models(agent, &store.folder().join("codex")).map(Arc::new).map_or_else(Look::Failed, Look::Found)
                }
            };
            (look, key.is_some(), is_ready, words)
        });
        self.model._look = Some(cx.spawn_in(window, async move |sheet, cx| {
            let (look, has_key, is_ready, words) = work.await;
            let again = match (&look, choice.agent()) {
                (Look::Failed(failure), Some(_)) => Some(Duration::from_secs(if failure.kind == Kind::Missing { 3 } else { 10 })),
                _ => None,
            };
            let _ = sheet.update_in(cx, |sheet, window, cx| sheet.has_looked(look, has_key, is_ready, words, window, cx));
            if let Some(pause) = again {
                cx.background_executor().timer(pause).await;
                let _ = sheet.update_in(cx, |sheet, window, cx| sheet.look_up(window, cx));
            }
        }));
        cx.notify();
    }

    fn has_looked(&mut self, look: Look, has_key: bool, is_ready: bool, words: Option<anyhow::Result<String>>, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.model.choice;
        // An endpoint that wants a key gets one next.
        if !has_key && choice == Choice::Custom && matches!(&look, Look::Failed(failure) if failure.kind == Kind::Key) {
            self.focus_key(window, cx);
        }
        (self.model.look, self.model.has_key, self.model.is_ready) = (look, has_key, is_ready);
        if has_key && self.model.key_status.1 == Tone::Idle {
            self.model.key_status = match words {
                Some(Ok(words)) => (words, Tone::Good),
                Some(Err(error)) => (error.to_string(), Tone::Bad),
                None => ("The key is in your Keychain.".into(), Tone::Good),
            };
        }
        let setting = |name: &str| settings::setting(&self.store, choice, name);
        let before = Picks { model: setting("model"), reasoning: setting("reasoning"), reader: setting("transcribe-model") };
        let picks = settle(choice, before.clone(), self.model.models(), is_ready);
        for (name, before, after) in [("model", before.model, picks.model), ("reasoning", before.reasoning, picks.reasoning), ("transcribe-model", before.reader, picks.reader)] {
            if before != after {
                self.set_provider(choice, name, &after, cx);
            }
        }
        // A tool that is there and signed in again needs nothing more, and the question that waits goes on.
        let waits_for_tool = choice.agent().is_some() && matches!(&self.model.purpose, Purpose::Recovery(reason) if !reason.is_empty());
        if waits_for_tool && self.works() {
            self.finish(cx);
        }
        cx.notify();
    }

    /// Takes a model that nobody knows to use tools, if it uses one when it is asked to.
    pub(super) fn try_model(&mut self, id: String, cx: &mut Context<Self>) {
        let choice = self.model.choice;
        let (store, model) = (self.store.clone(), id.clone());
        self.model.trial = Some((format!("Testing whether {id} can use tools…"), Tone::Busy));
        let work = cx.background_spawn(async move {
            let server = openai::Server { address: settings::setting(&store, choice, "address"), key: settings::key(&store, choice), model, reasoning: String::new() };
            openai::acts(&server)
        });
        self.model._trial = Some(cx.spawn(async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update(cx, |sheet, cx| {
                let trial = match result {
                    Ok(true) => {
                        let kept = settings::note_acting(&sheet.store, choice, &id);
                        sheet.keep(kept, cx);
                        if let Look::Found(models) = &sheet.model.look {
                            sheet.model.look = Look::Found(Arc::new(with_known(models.to_vec(), std::slice::from_ref(&id))));
                        }
                        sheet.take_model(Use::Answers, &id, cx);
                        None
                    }
                    Ok(false) => Some((format!("{id} cannot use tools, so it cannot work with your books. Choose another model."), Tone::Bad)),
                    Err(failure) => Some((format!("{id} could not be tested. {}", failure.message), Tone::Bad)),
                };
                sheet.model.trial = trial;
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn take_model(&mut self, used_for: Use, id: &str, cx: &mut Context<Self>) {
        let choice = self.model.choice;
        (self.model.trial, self.model._trial) = (None, None);
        self.set_provider(choice, used_for.setting(), id, cx);
        if let Some(model) = self.model.models().iter().find(|model| model.id == id).filter(|_| used_for == Use::Answers).cloned() {
            // Another model may not think as hard as the last one.
            let reasoning = settings::setting(&self.store, choice, "reasoning");
            if !reasoning.is_empty() && !model.reasoning.contains(&reasoning) {
                self.set_provider(choice, "reasoning", if choice.agent().is_some() { &model.default_reasoning } else { "" }, cx);
            }
        }
    }

    fn take_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choice = self.model.choice;
        let address = self.model.address.read(cx).value().trim().to_string();
        if address == settings::setting(&self.store, choice, "address") {
            return;
        }
        // A test of a model at the old address says nothing about the new one.
        (self.model.trial, self.model._trial) = (None, None);
        self.set_provider(choice, "address", &address, cx);
        self.model.key_status = (key_hint(choice), Tone::Idle);
        self.look_up(window, cx);
    }

    fn check_key_soon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model._key = Some(cx.spawn_in(window, async move |sheet, cx| {
            cx.background_executor().timer(TYPING).await;
            let _ = sheet.update_in(cx, |sheet, window, cx| sheet.check_key(window, cx));
        }));
    }

    /// Looks at the key in the field and keeps it if it can work.
    fn check_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.model.key.read(cx).value().trim().to_string();
        let choice = self.model.choice;
        if typed.is_empty() || typed == self.model.checked {
            return self.empty_key_field(window, cx);
        }
        self.model.checked = typed.clone();
        if let Some(mistake) = (choice == Choice::OpenRouter).then(|| key::mistake(&typed)).flatten() {
            self.model.key_status = (mistake.into(), Tone::Bad);
            return cx.notify();
        }
        self.model.key_status = ("Checking the key…".into(), Tone::Busy);
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            let address = settings::setting(&store, choice, "address");
            let words = if choice == Choice::OpenRouter { key::check(&address, &typed)? } else { "The key is in your Keychain.".to_string() };
            settings::set_key(&store, choice, &address, Some(&typed))?;
            anyhow::Ok(words)
        });
        self.model._key = Some(cx.spawn_in(window, async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update_in(cx, |sheet, window, cx| {
                match result {
                    Ok(words) => {
                        (sheet.model.key_status, sheet.model.has_key) = ((words, Tone::Good), true);
                        cx.emit(Event::Provider);
                        if choice == Choice::Custom {
                            sheet.look_up(window, cx);
                        }
                    }
                    Err(error) => sheet.model.key_status = (error.to_string(), Tone::Bad),
                }
                sheet.empty_key_field(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// A key that is kept leaves the field when the keyboard does.
    fn empty_key_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let field = self.model.key.clone();
        if self.model.key_status.1 == Tone::Good && !field.focus_handle(cx).contains_focused(window, cx) && !field.read(cx).value().is_empty() {
            self.model.checked.clear();
            field.update(cx, |field, cx| field.set_value("", window, cx));
            self.model._key = None;
        }
    }

    fn remove_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (store, choice) = (self.store.clone(), self.model.choice);
        let work = cx.background_spawn(async move {
            settings::set_key(&store, choice, &settings::setting(&store, choice, "address"), None)
        });
        self.model._key = Some(cx.spawn_in(window, async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update_in(cx, |sheet, window, cx| {
                match result {
                    Ok(()) => (sheet.model.key_status, sheet.model.has_key) = (("Key removed.".into(), Tone::Busy), false),
                    Err(error) => sheet.model.key_status = (error.to_string(), Tone::Bad),
                }
                cx.emit(Event::Provider);
                if choice == Choice::Custom {
                    sheet.look_up(window, cx);
                }
                cx.notify();
            });
        }));
    }

    fn copy_command(&mut self, command: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_string()));
        self.model.is_copied = true;
        cx.notify();
        cx.spawn(async move |sheet, cx| {
            cx.background_executor().timer(Duration::from_millis(1400)).await;
            let _ = sheet.update(cx, |sheet, cx| {
                sheet.model.is_copied = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Lets Ollama download the recommended model, and loads it once so that the first answer does not wait.
    fn download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = settings::setting(&self.store, Choice::Ollama, "address");
        let (sender, mut received) = futures::channel::mpsc::unbounded();
        std::thread::spawn(move || {
            let send = |step| drop(sender.unbounded_send(step));
            let result = ollama::download(&address, ollama::RECOMMENDED, |cancel| send(Step::Started(cancel)), |progress| send(Step::Progress(progress)));
            let result = result.and_then(|()| {
                send(Step::Progress(Progress { words: format!("Waking {}…", ollama::RECOMMENDED), share: Some(1.) }));
                ollama::wake(&address, ollama::RECOMMENDED)
            });
            if let Err(error) = result {
                send(Step::Failed(error.to_string()));
            }
        });
        self.model.download_problem.clear();
        self.model.download = Some((Progress { words: "Preparing…".into(), share: None }, None));
        self.model._download = Some(cx.spawn_in(window, async move |sheet, cx| {
            while let Some(step) = received.next().await {
                let is_open = sheet.update(cx, |sheet, cx| {
                    match (step, &mut sheet.model.download) {
                        (Step::Started(cancel), Some((_, stop))) => *stop = Some(cancel),
                        (Step::Progress(progress), Some((shown, _))) => *shown = progress,
                        (Step::Failed(problem), _) => sheet.model.download_problem = problem,
                        _ => {}
                    }
                    cx.notify();
                });
                if is_open.is_err() {
                    return;
                }
            }
            let _ = sheet.update_in(cx, |sheet, window, cx| {
                sheet.model.download = None;
                let problem = std::mem::take(&mut sheet.model.download_problem);
                sheet.look_up(window, cx);
                sheet.model.download_problem = problem;
            });
        }));
        cx.notify();
    }

    fn cancel_download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, Some(cancel))) = self.model.download.take() {
            cancel.cancel();
        }
        self.model._download = None;
        self.look_up(window, cx);
    }

    /// Whether the provider can answer now, so that the setup can end.
    fn works(&self) -> bool {
        let model = settings::setting(&self.store, self.model.choice, "model");
        let is_listed = acting(self.model.models()).any(|other| other.id == model);
        match self.model.choice {
            Choice::OpenRouter => self.model.has_key && !model.is_empty(),
            _ => is_listed,
        }
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let result = settings::set_ready(&self.store, true);
        self.keep(result, cx);
        cx.emit(Event::Ready);
    }

    fn chip(&self, choice: Choice, theme: &Theme) -> Option<(String, Hsla, bool)> {
        if choice != self.model.choice {
            return None;
        }
        let good = |words: &str| Some((words.to_string(), theme.success, true));
        let quiet = |words: &str| Some((words.to_string(), theme.faint, false));
        match (&self.model.look, choice) {
            (_, Choice::OpenRouter) if self.model.key_status.1 == Tone::Good => good("Connected"),
            (Look::Found(models), Choice::Ollama) if models.is_empty() => quiet("No models"),
            (Look::Found(models), Choice::Ollama) => good(&plural(models.len())),
            (Look::Found(_), Choice::Custom) => good("Connected"),
            (Look::Found(_), _) => good("Ready"),
            (Look::Failed(failure), Choice::Claude | Choice::Codex) => match failure.kind {
                Kind::Missing => quiet("Not installed"),
                Kind::SignedOut => quiet("Signed out"),
                _ => Some(("Needs attention".into(), theme.warn, false)),
            },
            _ => None,
        }
    }

    pub(super) fn model(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = CHOICES.into_iter().map(|choice| {
            let is_selected = choice == self.model.choice;
            let hover = theme.highlight;
            let dot = div()
                .size(px(15.))
                .flex_none()
                .rounded_full()
                .border_1()
                .border_color(if is_selected { theme.accent } else { theme.text.opacity(0.34) })
                .flex()
                .items_center()
                .justify_center()
                .when(is_selected, |dot| dot.child(div().size(px(8.)).rounded_full().bg(theme.accent)));
            let words = div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).text_color(if is_selected { theme.heading } else { theme.text }).child(choice.name()))
                .child(div().text_size(px(12.)).text_color(theme.dim).child(choice.detail()));
            let chip = self.chip(choice, theme).map(|(words, color, has_dot)| {
                div().flex_none().flex().items_center().gap(px(6.)).text_size(px(11.)).font_weight(FontWeight::MEDIUM).text_color(color).when(has_dot, |chip| chip.child(div().size(px(5.)).rounded_full().bg(color))).child(words)
            });
            let head = press(choice.key(), choice.name(), theme)
                .role(gpui::Role::RadioButton)
                .aria_toggled(if is_selected { gpui::Toggled::True } else { gpui::Toggled::False })
                .gap(px(10.))
                .mx(px(-10.))
                .px(px(10.))
                .py(px(8.))
                .min_h(px(52.))
                .rounded(px(8.))
                .when(!is_selected, |row| row.hover(move |style| style.bg(hover)))
                .on_click(cx.listener(move |sheet, _, window, cx| sheet.choose_provider(choice, window, cx)))
                .child(dot)
                .child(words)
                .children(chip);
            div().child(head).when(is_selected, |item| item.child(self.provider(theme, window, cx)))
        });
        let rows = rows.collect::<Vec<_>>();
        div().id("providers").role(gpui::Role::RadioGroup).aria_label("Where answers come from").children(rows)
    }

    /// What the chosen provider needs, below its name.
    fn provider(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let choice = self.model.choice;
        let mut parts: Vec<AnyElement> = vec![];
        if let Purpose::Recovery(reason) = &self.model.purpose
            && !reason.is_empty()
            // A tool says below itself what it needs.
            && choice.agent().is_none()
        {
            parts.push(div().p(px(10.)).rounded(px(8.)).border_1().border_color(theme.warn.opacity(0.3)).bg(theme.warn.opacity(0.08)).text_size(px(12.)).text_color(theme.warn).child(reason.clone()).into_any_element());
        }
        let has_picker = match choice {
            Choice::OpenRouter | Choice::Custom | Choice::Ollama => true,
            Choice::Claude | Choice::Codex => matches!(self.model.look, Look::Found(_)),
        };
        let model = has_picker.then(|| self.model_row(theme, cx).into_any_element());
        match choice {
            Choice::OpenRouter => {
                parts.extend(model);
                parts.push(self.key_field(theme, window, cx).into_any_element());
            }
            Choice::Custom => {
                parts.push(self.endpoint(theme, window, cx).into_any_element());
                parts.push(self.key_field(theme, window, cx).into_any_element());
                parts.extend(model);
            }
            Choice::Ollama => {
                parts.extend(model);
                parts.push(self.ollama(theme, cx));
                parts.push(self.connection(theme, window, cx).into_any_element());
            }
            Choice::Claude | Choice::Codex => {
                parts.extend(model);
                parts.push(self.tool(theme, cx));
            }
        }
        if has_picker && self.model.purpose != Purpose::Setup {
            parts.push(self.reader_row(theme, cx).into_any_element());
        }
        if self.model.purpose != Purpose::Settings || !self.model.is_ready {
            let works = self.works();
            let words = if self.model.is_ready && choice.agent().is_some() { "Done" } else { "Finish setup" };
            parts.push(primary("finish", words, works, theme).w_full().when(works, |button| button.on_click(cx.listener(|sheet, _, _, cx| sheet.finish(cx)))).into_any_element());
        }
        div().flex().flex_col().gap(px(14.)).pt(px(4.)).pb(px(16.)).pl(px(25.)).children(parts)
    }

    fn label(words: &'static str, theme: &Theme) -> Div {
        div().flex_none().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.dim).child(words)
    }

    fn model_row(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let choice = self.model.choice;
        let id = settings::setting(&self.store, choice, "model");
        let name = self.model.models().iter().find(|model| model.id == id && choice.agent().is_some()).map(|model| model.name.clone()).unwrap_or(id);
        let words = if name.is_empty() { "Choose a model".to_string() } else { name };
        let line = div().flex().items_center().justify_between().gap(px(10.)).child(Self::label("Model", theme)).child(self.picker_button(Use::Answers, words, true, theme, cx));
        div().flex().flex_col().gap(px(6.)).child(line).children(self.model.trial.clone().map(|trial| Self::status(trial, theme)))
    }

    /// The model that turns pages of a PDF into text.
    fn reader_row(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let choice = self.model.choice;
        let models = self.model.models();
        let seeing = models.iter().filter(|model| model.sees == Some(true)).count();
        let (is_enabled, status) = match (&self.model.look, choice) {
            (_, Choice::OpenRouter | Choice::Custom) => (true, None),
            (Look::Found(_), Choice::Ollama) if models.is_empty() => (false, Some("PDF transcription is disabled because no local models are installed.".to_string())),
            (Look::Found(_), Choice::Ollama) if seeing > 0 => (true, Some(format!("{seeing} installed vision {} found.", if seeing == 1 { "model" } else { "models" }))),
            (Look::Found(_), Choice::Ollama) if models.iter().any(|model| model.sees.is_none()) => (false, Some("PDF transcription is disabled because Commonplace couldn't confirm that an installed local model supports vision.".to_string())),
            (Look::Found(_), Choice::Ollama) => (false, Some("Install a local model that supports vision to enable PDF transcription.".to_string())),
            (Look::Failed(_), Choice::Ollama) => (false, Some("PDF transcription is disabled because Commonplace couldn't verify a local vision model.".to_string())),
            (_, Choice::Ollama) => (false, Some("Checking installed models for vision support…".to_string())),
            _ if seeing == 0 => (false, Some(format!("{} doesn't offer a vision-capable model for PDF transcription.", choice.name()))),
            _ => (true, None),
        };
        let id = settings::setting(&self.store, choice, "transcribe-model");
        let name = models.iter().find(|model| model.id == id && choice.agent().is_some()).map(|model| model.name.clone()).unwrap_or(id);
        let words = match is_enabled {
            false if matches!(self.model.look, Look::Looking) => "Checking…".to_string(),
            false => "Unavailable".to_string(),
            true if name.is_empty() => "Choose a model".to_string(),
            true => name,
        };
        let place = match choice {
            Choice::OpenRouter => "Page images go to OpenRouter.".to_string(),
            Choice::Ollama => "Page images stay on your local endpoint.".to_string(),
            Choice::Custom => "Page images go to your custom endpoint.".to_string(),
            _ => format!("Page images go through {} on this computer.", choice.name()),
        };
        let help = format!("Uses a vision model to turn PDF pages into searchable Markdown. {place}");
        let info = div().id("about-transcription").tooltip(controls::tip(help)).child(controls::icon("info", 13., theme.faint));
        let line = div().flex().items_center().justify_between().gap(px(10.)).child(div().flex().items_center().gap(px(5.)).child(Self::label("PDF transcription", theme)).child(info)).child(self.picker_button(Use::Pages, words, is_enabled, theme, cx));
        div().flex().flex_col().gap(px(6.)).child(line).children(status.map(|words| div().text_size(px(11.)).text_color(theme.dim).child(words)))
    }

    fn status((words, tone): (String, Tone), theme: &Theme) -> Div {
        let color = match tone {
            Tone::Idle => theme.dim,
            Tone::Busy => theme.text,
            Tone::Good => theme.success,
            Tone::Bad => theme.warn,
        };
        div().flex().items_center().gap(px(6.)).min_h(px(16.)).text_size(px(11.)).text_color(color).when(tone == Tone::Good, |line| line.child(div().size(px(5.)).flex_none().rounded_full().bg(color))).child(div().min_w_0().child(words))
    }

    fn key_field(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let choice = self.model.choice;
        let is_shown = self.model.is_key_shown;
        let get = (choice == Choice::OpenRouter).then(|| text_action("get-key", "Get a key ↗", theme).text_size(px(11.)).text_color(theme.accent).on_click(|_, _, cx| cx.open_url(KEYS_PAGE)));
        let remove = self.model.has_key.then(|| text_action("remove-key", "Remove the saved key", theme).text_size(px(11.)).on_click(cx.listener(|sheet, _, window, cx| sheet.remove_key(window, cx))));
        let has_focus = self.model.key.focus_handle(cx).contains_focused(window, cx);
        controls::bare_field(&self.model.key, theme, cx);
        let eye = quiet_as("show-key", if is_shown { "Hide the key" } else { "Show the key" }, "", theme).px(px(4.)).h(px(24.)).child(controls::icon(if is_shown { "eye-off" } else { "eye" }, 14., theme.faint)).on_click(cx.listener(|sheet, _, window, cx| {
            sheet.model.is_key_shown = !sheet.model.is_key_shown;
            let is_masked = !sheet.model.is_key_shown;
            sheet.model.key.update(cx, |field, cx| field.set_masked(is_masked, window, cx));
            cx.notify();
        }));
        let field = controls::frame(theme, has_focus).flex().items_center().gap(px(6.)).py(px(4.)).font_family("Menlo").text_size(px(12.)).child(div().flex_1().min_w_0().child(Input::new(&self.model.key))).child(eye);
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().items_center().justify_between().child(Self::label(if choice == Choice::OpenRouter { "OpenRouter key" } else { "API key" }, theme)).children(get))
            .child(field)
            .child(div().flex().items_center().justify_between().gap(px(10.)).child(Self::status(self.model.key_status.clone(), theme)).children(remove))
    }

    fn endpoint(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let address = settings::setting(&self.store, Choice::Custom, "address");
        let status = match &self.model.look {
            _ if address.trim().is_empty() => ("OpenAI-compatible base URL.".to_string(), Tone::Idle),
            Look::Idle => ("OpenAI-compatible base URL.".to_string(), Tone::Idle),
            Look::Looking => ("Connecting…".to_string(), Tone::Busy),
            Look::Found(models) if models.is_empty() => ("Connected · no models listed".to_string(), Tone::Good),
            Look::Found(models) => (format!("Connected · {}", plural(models.len())), Tone::Good),
            Look::Failed(failure) => (endpoint_problem(failure, &address, self.model.has_key), Tone::Bad),
        };
        div().flex().flex_col().gap(px(6.)).child(Self::label("Endpoint", theme)).child(controls::field(&self.model.address, theme, window, cx)).child(Self::status(status, theme))
    }

    fn connection(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let is_open = self.model.is_connection_open;
        let head = press("connection", "Connection settings", theme)
            .aria_expanded(is_open)
            .gap(px(6.))
            .text_size(px(11.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.dim)
            .on_click(cx.listener(|sheet, _, _, cx| {
                sheet.model.is_connection_open = !sheet.model.is_connection_open;
                cx.notify();
            }))
            .child("Connection settings")
            .child(if is_open { "▾" } else { "▸" });
        div().flex().flex_col().gap(px(8.)).child(div().flex().child(head)).when(is_open, |part| {
            part.child(Self::label("Endpoint", theme)).child(controls::field(&self.model.address, theme, window, cx)).child(div().text_size(px(11.)).text_color(theme.dim).child("Use an OpenAI-compatible endpoint."))
        })
    }

    fn command(&self, command: &'static str, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let copy = text_action("copy-command", if self.model.is_copied { "Copied" } else { "Copy" }, theme).text_size(px(12.)).on_click(cx.listener(move |sheet, _, _, cx| sheet.copy_command(command, cx)));
        div().flex().items_center().justify_between().gap(px(10.)).px(px(11.)).py(px(8.)).rounded(px(8.)).border_1().border_color(theme.border).bg(theme.code).child(div().min_w_0().font_family("Menlo").text_size(px(12.)).child(command)).child(copy)
    }

    /// What is wrong with a command-line tool, and the command that helps. The app never runs a sign-in itself.
    fn tool(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let choice = self.model.choice;
        let Some(agent) = choice.agent() else { return div().into_any_element() };
        let hint = |words: &str| div().text_size(px(11.)).text_color(theme.dim).child(words.to_string());
        let part = div().flex().flex_col().gap(px(8.));
        match &self.model.look {
            Look::Idle | Look::Looking => part.flex_row().items_center().text_color(theme.dim).child(format!("Connecting to {}…", agent.name())).into_any_element(),
            Look::Found(models) => {
                let id = settings::setting(&self.store, choice, "model");
                let Some(model) = models.iter().find(|model| model.id == id).filter(|model| !model.reasoning.is_empty()) else { return part.into_any_element() };
                let saved = settings::setting(&self.store, choice, "reasoning");
                let active = if model.reasoning.contains(&saved) { &saved } else { &model.default_reasoning };
                let (efforts, sheet) = (model.reasoning.clone(), cx.entity());
                let choices = model.reasoning.iter().map(|effort| (reasoning_name(effort).into(), effort == active)).collect::<Vec<(SharedString, bool)>>();
                let levels = controls::segments("reasoning", choices, true, theme, move |index, _, cx| sheet.update(cx, |sheet, cx| sheet.set_provider(choice, "reasoning", &efforts[index], cx)));
                part.child(Self::label("Reasoning", theme)).child(levels).into_any_element()
            }
            Look::Failed(failure) => {
                let (words, command, by_itself) = match failure.kind {
                    Kind::Missing => (format!("{} isn't installed on this computer. Run this in your terminal:", agent.name()), Some(agent.install_command()), true),
                    Kind::SignedOut => (format!("Sign in to {}. Run this in your terminal:", agent.name()), Some(agent.login_command()), true),
                    _ => (format!("{} needs attention.", agent.name()), None, false),
                };
                part.child(words)
                    .children(command.map(|command| self.command(command, theme, cx)))
                    .child(if by_itself { hint("Commonplace notices by itself. You don't need to restart it.") } else { hint(&failure.message) })
                    .into_any_element()
            }
        }
    }

    /// How to get from no Ollama to one that can answer.
    fn ollama(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let part = div().flex().flex_col().gap(px(8.)).text_size(px(12.));
        let again = |words: &'static str, cx: &mut Context<Self>| text_action("ollama-again", words, theme).on_click(cx.listener(|sheet, _, window, cx| sheet.look_up(window, cx)));
        if let Some((progress, _)) = &self.model.download {
            let bar = div().h(px(6.)).rounded_full().bg(theme.text.opacity(0.1)).child(div().h_full().rounded_full().bg(theme.accent).w(relative(progress.share.unwrap_or(0.))));
            let percent = progress.share.map(|share| format!("{:.0}%", share * 100.));
            let cancel = text_action("cancel-download", "Cancel", theme).on_click(cx.listener(|sheet, _, window, cx| sheet.cancel_download(window, cx)));
            return part
                .child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(format!("Downloading {}", ollama::RECOMMENDED)))
                .child(bar)
                .child(div().flex().justify_between().gap(px(10.)).text_size(px(11.)).text_color(theme.dim).child(progress.words.clone()).children(percent))
                .child(div().flex().child(cancel))
                .into_any_element();
        }
        let problem = (!self.model.download_problem.is_empty()).then(|| div().text_color(theme.warn).child(format!("The download failed. {}", self.model.download_problem)));
        match &self.model.look {
            Look::Idle | Look::Looking => part.text_size(px(11.)).text_color(theme.dim).child("Looking for installed models…").into_any_element(),
            Look::Found(models) if models.is_empty() => part
                .children(problem)
                .child(format!("Ollama is connected, but has no models yet. {} is recommended for most Macs. It reads text and pictures and takes {}.", ollama::RECOMMENDED, ollama::RECOMMENDED_SIZE))
                .child(div().flex().gap(px(14.)).items_center().child(primary("download-model", "Download model", true, theme).on_click(cx.listener(|sheet, _, window, cx| sheet.download(window, cx)))).child(again("Recheck", cx)))
                .into_any_element(),
            Look::Found(models) => part.children(problem).child(div().text_size(px(11.)).text_color(theme.dim).child(format!("{} installed.", plural(models.len())))).into_any_element(),
            Look::Failed(failure) => {
                let page = (failure.kind == Kind::Network).then(|| text_action("get-ollama", "Download Ollama ↗", theme).text_color(theme.accent).on_click(|_, _, cx| cx.open_url(ollama::DOWNLOAD_PAGE)));
                part.child(div().text_color(theme.warn).child(failure.message.clone())).child(div().flex().gap(px(14.)).child(again("Retry", cx)).children(page)).into_any_element()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, sees: Option<bool>, reasoning: &[&str]) -> Model {
        Model { id: id.into(), name: id.into(), sees, acts: Some(true), reasoning: reasoning.iter().map(|effort| effort.to_string()).collect(), default_reasoning: reasoning.first().unwrap_or(&"").to_string(), price: None }
    }

    #[test]
    fn only_a_model_that_can_use_tools_answers() {
        let plain = |id: &str, acts| Model { acts, ..model(id, Some(true), &[]) };
        let models = [plain("chat", Some(false)), plain("maybe", None), plain("actor", Some(true))];
        assert_eq!(settle(Choice::Ollama, picks("", "", ""), &models, false), picks("actor", "", "actor"));
        assert_eq!(settle(Choice::Custom, picks("", "", ""), &models[..2], false), picks("", "", ""));
        let known = with_known(models[..2].to_vec(), &["maybe".into(), "typed".into()]);
        assert_eq!(acting(&known).map(|model| model.id.as_str()).collect::<Vec<_>>(), ["maybe", "typed"]);
    }

    fn picks(model: &str, reasoning: &str, reader: &str) -> Picks {
        Picks { model: model.into(), reasoning: reasoning.into(), reader: reader.into() }
    }

    #[test]
    fn a_tool_gets_a_model_that_it_offers() {
        let models = [model("a", Some(false), &["low", "high"]), model("b", Some(true), &["medium"])];
        assert_eq!(settle(Choice::Codex, picks("", "", ""), &models, false), picks("a", "low", "b"));
        assert_eq!(settle(Choice::Codex, picks("a", "high", "b"), &models, true), picks("a", "high", "b"));
        assert_eq!(settle(Choice::Codex, picks("gone", "high", "a"), &models, true), picks("a", "high", "b"));
        assert_eq!(settle(Choice::Codex, picks("gone", "high", "a"), &[], true), picks("gone", "high", "a"));
    }

    #[test]
    fn a_server_keeps_a_model_it_does_not_list_once_it_is_set_up() {
        let models = [model("text", Some(false), &[]), model("eyes", Some(true), &[])];
        assert_eq!(settle(Choice::Ollama, picks("llama3.2", "", "llama3.2"), &models, false), picks("text", "", "eyes"));
        assert_eq!(settle(Choice::Ollama, picks("llama3.2", "", "eyes"), &models, true), picks("llama3.2", "", "eyes"));
        assert_eq!(settle(Choice::Custom, picks("", "", ""), &models, false), picks("text", "", "text"));
    }

    #[test]
    fn a_silent_endpoint_says_what_to_check() {
        let problem = |kind, has_key| endpoint_problem(&Failure::new(kind, "Model endpoint returned HTTP 500."), "http://box:8080/v1", has_key);
        assert_eq!(problem(Kind::Key, false), "This endpoint needs an API key.");
        assert_eq!(problem(Kind::Key, true), "This endpoint rejected the key.");
        assert_eq!(problem(Kind::Network, true), "Couldn't reach box:8080. Check the address, and that the server is running.");
        assert_eq!(problem(Kind::Provider, true), "Model endpoint returned HTTP 500.");
    }
}
