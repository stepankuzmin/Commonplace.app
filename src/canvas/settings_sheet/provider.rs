use super::{button, row};
use crate::{
    ai::{
        agents,
        openai::{self, Model},
        web,
    },
    canvas::Canvas,
    settings::{self, CHOICES, Choice},
    store::Store,
    theme::Theme,
};
use gpui::{App, AppContext, Context, Div, Entity, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, px};
use gpui_base::input::{Input, InputEditorStyle, InputEvent, InputState};

pub(super) struct Profile {
    choice: Choice,
    address: Entity<InputState>,
    key: Entity<InputState>,
    model: Entity<InputState>,
    reasoning: Entity<InputState>,
    search: Entity<InputState>,
    models: Vec<Model>,
    has_key: bool,
    _subscriptions: Vec<Subscription>,
    lookup: Option<Task<()>>,
}

impl Profile {
    pub(super) fn new(store: &Store, choice: Choice, window: &mut Window, cx: &mut Context<Canvas>) -> Self {
        let mut field = |name, hint: &'static str| {
            let initial = settings::setting(store, choice, name);
            cx.new(|cx| InputState::new(window, cx).default_value(initial).placeholder(hint))
        };
        let address = field("address", "https://api.example.com/v1");
        let model = field("model", "Model ID");
        let reasoning = field("reasoning", "Provider default");
        let key = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("API key"));
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search models"));
        let mut subscriptions = Vec::new();
        for input in [&search, &model] {
            subscriptions.push(cx.subscribe(input, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify()
                }
            }));
        }
        subscriptions.push(cx.subscribe(&address, |canvas, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                if let Some(profile) = &mut canvas.settings.profile {
                    profile.has_key = false;
                    profile.models.clear();
                    profile.lookup = None;
                }
                canvas.settings.status.clear();
                cx.notify();
            }
        }));
        Self {
            choice,
            address,
            model,
            reasoning,
            key,
            search,
            has_key: false,
            models: vec![],
            lookup: None,
            _subscriptions: subscriptions,
        }
    }
}

pub(super) fn input(name: &'static str, field: &Entity<InputState>, theme: Theme, cx: &mut App) -> Div {
    field.update(cx, |field, _| {
        field.set_editor_style(InputEditorStyle {
            foreground: theme.text,
            muted_foreground: theme.dim,
            selection: theme.highlight_strong,
            caret: theme.heading,
            ..Default::default()
        })
    });
    row().child(div().w(px(100.)).child(name)).child(
        div()
            .flex_1()
            .min_w_0()
            .bg(theme.card_head)
            .border_1()
            .border_color(theme.border)
            .rounded(px(7.))
            .px(px(8.))
            .py(px(6.))
            .child(Input::new(field)),
    )
}

fn validate_router(key: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        key.strip_prefix("sk-or-v1-")
            .is_some_and(|k| k.len() >= 24 && k.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))),
        "Enter a full OpenRouter API key."
    );
    let response = web::send(
        web::Request {
            address: "https://openrouter.ai/api/v1/key",
            headers: vec![("Authorization", format!("Bearer {key}"))],
            body: None,
            follows_redirects: false,
        },
        |_| {},
    )?;
    anyhow::ensure!(response.status == 200, "OpenRouter returned HTTP {} when checking the key.", response.status);
    Ok(())
}

#[derive(Clone, Copy)]
enum Action {
    Inspect,
    Check,
    Save,
    Remove,
}

impl Canvas {
    pub(super) fn select_provider(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.profile = Some(Profile::new(&self.store, choice, window, cx));
        self.settings.status.clear();
        self.update_provider(Action::Inspect, window, cx);
        cx.notify();
    }

    fn update_provider(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = &mut self.settings.profile else { return };
        let choice = profile.choice;
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (address, model, typed) = (text(&profile.address), text(&profile.model), text(&profile.key));
        let store = self.store.clone();
        let work = cx.background_spawn(async move {
            if matches!(action, Action::Inspect) {
                return Ok((settings::key_for(&store, choice, &address).is_some(), None));
            }
            choice.validate(&address)?;
            let key = if typed.is_empty() {
                settings::key_for(&store, choice, &address)
            } else {
                Some(typed.clone())
            };
            match action {
                Action::Check => {
                    let models = if let Some(agent) = choice.agent() {
                        agents::models(agent, &store.folder().join("codex"))
                    } else {
                        if choice == Choice::OpenRouter {
                            validate_router(key.as_deref().unwrap_or_default())?;
                        }
                        openai::models(address.trim_end_matches("/chat/completions"), key.as_deref())
                    }
                    .map_err(|error| anyhow::anyhow!(error.message))?;
                    Ok((settings::key_for(&store, choice, &address).is_some(), Some(models)))
                }
                Action::Remove => {
                    settings::set_key(&store, choice, &address, None)?;
                    Ok((false, None))
                }
                Action::Save => {
                    anyhow::ensure!(choice != Choice::OpenRouter || key.is_some(), "Enter an OpenRouter API key.");
                    anyhow::ensure!(choice.agent().is_some() || !model.is_empty(), "Choose a model or enter a model ID.");
                    if !typed.is_empty() {
                        settings::set_key(&store, choice, &address, Some(&typed))?;
                    }
                    Ok((key.is_some(), None))
                }
                Action::Inspect => unreachable!(),
            }
        });
        self.settings.status = if matches!(action, Action::Check) {
            "Checking connection…".into()
        } else {
            String::new()
        };
        let (address, model, reasoning) = (
            profile.address.read(cx).value(),
            profile.model.read(cx).value(),
            profile.reasoning.read(cx).value(),
        );
        profile.lookup = Some(cx.spawn_in(window, async move |canvas, cx| {
            let result: anyhow::Result<_> = work.await;
            let _ = canvas.update_in(cx, |canvas, window, cx| {
                let Some(profile) = &mut canvas.settings.profile else { return };
                canvas.settings.status = match result {
                    Err(error) => error.to_string(),
                    Ok((saved, models)) => {
                        profile.has_key = saved;
                        if let Some(models) = models {
                            profile.models = models;
                            format!("Connected. {} models available.", profile.models.len())
                        } else if matches!(action, Action::Save) {
                            profile.key.update(cx, |key, cx| key.set_value("", window, cx));
                            match choice.save(&canvas.store, address.trim(), model.trim(), reasoning.trim()) {
                                Ok(()) => format!("{} will answer the next question.", choice.name()),
                                Err(error) => error.to_string(),
                            }
                        } else {
                            String::new()
                        }
                    }
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn choose_model(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = &mut self.settings.profile else { return };
        profile.model.update(cx, |model, cx| model.set_value(id.to_owned(), window, cx));
        profile.reasoning.update(cx, |value, cx| value.set_value("", window, cx));
        cx.notify();
    }

    pub(super) fn provider_settings(&self, cx: &mut Context<Self>) -> Div {
        let Some(profile) = &self.settings.profile else { return div() };
        let theme = *cx.global::<Theme>();
        let choice = profile.choice;
        let choices = row().children(CHOICES.map(|option| {
            button(option.name(), choice == option, theme).on_click(cx.listener(move |canvas, _, window, cx| canvas.select_provider(option, window, cx)))
        }));
        let mut form = div().flex().flex_col().gap(px(10.)).child("Who answers").child(choices);
        if matches!(choice, Choice::Ollama | Choice::Custom) {
            form = form.child(input("Base URL", &profile.address, theme, cx));
        }
        if let Some(agent) = choice.agent() {
            form = form.child(
                div()
                    .text_color(theme.dim)
                    .child(format!("Install with {}. Sign in with {}.", agent.install_command(), agent.login_command())),
            );
        } else if choice == Choice::Ollama {
            form = form.child(
                div()
                    .text_color(theme.dim)
                    .child("Start Ollama locally, then check the connection to list installed models."),
            );
        } else {
            form = form.child(input(if profile.has_key { "Replace key" } else { "API key" }, &profile.key, theme, cx));
            if profile.has_key {
                form = form.child(row().child("Key saved in Keychain").child(
                    button("Remove key", false, theme).on_click(cx.listener(|canvas, _, window, cx| canvas.update_provider(Action::Remove, window, cx))),
                ));
            }
        }
        form = form
            .child(input("Model", &profile.model, theme, cx))
            .child(input("Reasoning", &profile.reasoning, theme, cx));
        let current = profile.model.read(cx).value();
        if let Some(model) = profile.models.iter().find(|m| m.id == current.as_ref()) {
            let effort = profile.reasoning.clone();
            form = form.child(row().children(model.reasoning.iter().map(|name| {
                let (name, effort) = (name.clone(), effort.clone());
                button(name.clone(), name == effort.read(cx).value().as_ref(), theme).on_click(cx.listener(move |_, _, window, cx| {
                    effort.update(cx, |field, cx| field.set_value(name.clone(), window, cx));
                    cx.notify();
                }))
            })));
        }
        form = form.child(
            row()
                .child(
                    button("Check connection and list models", false, theme)
                        .on_click(cx.listener(|canvas, _, window, cx| canvas.update_provider(Action::Check, window, cx))),
                )
                .child(button("Use provider", true, theme).on_click(cx.listener(|canvas, _, window, cx| canvas.update_provider(Action::Save, window, cx)))),
        );
        if !profile.models.is_empty() {
            let query = profile.search.read(cx).value().trim().to_lowercase();
            let matches = profile
                .models
                .iter()
                .filter(|model| model.name.to_lowercase().contains(&query) || model.id.to_lowercase().contains(&query));
            form = form
                .child(input("Search", &profile.search, theme, cx))
                .child(div().id("models").max_h(px(150.)).overflow_y_scroll().children(matches.map(|model| {
                    let id = model.id.clone();
                    let name = if model.name == id { id.clone() } else { format!("{} · {id}", model.name) };
                    button(name, id == current.as_ref(), theme)
                        .id(gpui::SharedString::from(format!("model-{id}")))
                        .on_click(cx.listener(move |canvas, _, window, cx| canvas.choose_model(&id, window, cx)))
                })));
        }
        form
    }
}
