//! The list from which a person takes a model, with a field that searches it.

use super::{
    Sheet,
    model::{Look, Use, acting},
};
use crate::{
    ai::{Failure, Kind, openai::{self, Model}},
    controls::{self, press, text_action},
    settings::{self, Choice},
    theme::Theme,
};
use gpui::{
    AnyElement, AppContext, Context, Deferred, Div, ElementId, Entity, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, ScrollStrategy, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Task, UniformListScrollHandle, Window, actions, anchored, deferred, div, prelude::FluentBuilder, px, uniform_list,
};
use gpui_base::input::{Input, InputEvent, InputState};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

actions!(picker, [Up, Down, Close]);

pub(super) fn keys() -> Vec<KeyBinding> {
    const FIELD: Option<&str> = Some("Picker > Input");
    vec![KeyBinding::new("up", Up, FIELD), KeyBinding::new("down", Down, FIELD), KeyBinding::new("escape", Close, FIELD), KeyBinding::new("escape", Close, Some("Picker"))]
}

const RECOMMENDED: &str = "anthropic/claude-sonnet-5";
const SUGGESTED: [&str; 5] = [RECOMMENDED, "anthropic/claude-opus-4.8", "openai/gpt-5.6-luna", "google/gemini-3.5-flash", "deepseek/deepseek-v4-flash"];

/// How long a list of OpenRouter's models is good.
const FRESH: Duration = Duration::from_secs(60 * 60);

/// Every model of OpenRouter by name. The list needs no key.
fn catalog() -> Result<Arc<Vec<Model>>, Failure> {
    static KNOWN: Mutex<Option<(Instant, Arc<Vec<Model>>)>> = Mutex::new(None);
    if let Some((at, models)) = &*KNOWN.lock().expect("no thread panics with it")
        && at.elapsed() < FRESH
    {
        return Ok(models.clone());
    }
    let mut models = openai::models(&settings::openrouter(), None)?;
    models.sort_by_cached_key(|model| model.name.to_lowercase());
    let models = Arc::new(models);
    *KNOWN.lock().expect("no thread panics with it") = Some((Instant::now(), models.clone()));
    Ok(models)
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(&'static str),
    /// A model by its place in the list.
    Model { at: usize, is_recommended: bool },
    /// What the person has typed, taken as it is.
    Exact(String),
}

/// What the list shows for a search.
fn rows(models: &[Model], query: &str, has_suggestions: bool, may_be_exact: bool) -> Vec<Row> {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(str::to_string).collect();
    let plain = |at: usize| Row::Model { at, is_recommended: false };
    if !words.is_empty() {
        let fits = |model: &Model| {
            let text = format!("{} {}", model.id, model.name).to_lowercase();
            words.iter().all(|word| text.contains(word))
        };
        let found: Vec<Row> = (0..models.len()).filter(|at| fits(&models[*at])).map(plain).collect();
        return if found.is_empty() && may_be_exact { vec![Row::Exact(query.trim().to_string())] } else { found };
    }
    let suggested = SUGGESTED.iter().filter(|_| has_suggestions).filter_map(|id| models.iter().position(|model| model.id == *id));
    let mut all: Vec<Row> = suggested.map(|at| Row::Model { at, is_recommended: models[at].id == RECOMMENDED }).collect();
    if !all.is_empty() {
        all.insert(0, Row::Group("SUGGESTED"));
        all.push(Row::Group("ALL MODELS"));
    }
    all.extend((0..models.len()).map(plain));
    all
}

/// Dollars for a million tokens in and out.
fn price(model: &Model) -> String {
    let number = |price: f64| match price {
        _ if price >= 100. => format!("{price:.0}"),
        _ => {
            let text = if price >= 10. { format!("{price:.1}") } else { format!("{price:.2}") };
            text.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    };
    match model.price {
        None => String::new(),
        Some((input, output)) if input < 0. || output < 0. => "Varies".to_string(),
        Some((0., 0.)) => "Free".to_string(),
        Some((input, output)) => format!("${} · ${}", number(input), number(output)),
    }
}

pub(super) struct Picker {
    pub used_for: Use,
    query: Entity<InputState>,
    models: Look,
    rows: Vec<Row>,
    active: usize,
    list: UniformListScrollHandle,
    _events: Subscription,
    _load: Option<Task<()>>,
}

impl Picker {
    fn search(&mut self, choice: Choice, cx: &gpui::App) {
        let query = self.query.read(cx).value().trim().to_string();
        let may_be_exact = choice.agent().is_none() && (choice != Choice::Ollama || self.used_for == Use::Answers);
        let models: &[Model] = if let Look::Found(models) = &self.models { models } else { &[] };
        self.rows = rows(models, &query, choice == Choice::OpenRouter && self.used_for == Use::Answers, may_be_exact);
        self.active = usize::from(matches!(self.rows.first(), Some(Row::Group(_))));
        self.list.scroll_to_item(0, ScrollStrategy::Top);
    }

    fn step(&mut self, by: isize) {
        let count = self.rows.len() as isize;
        let mut at = self.active as isize;
        for _ in 0..count {
            at = (at + by).rem_euclid(count);
            if !matches!(self.rows[at as usize], Row::Group(_)) {
                break;
            }
        }
        self.active = at.max(0) as usize;
        self.list.scroll_to_item(self.active, ScrollStrategy::Nearest);
    }

    fn value(&self, at: usize) -> Option<String> {
        match (self.rows.get(at)?, &self.models) {
            (Row::Model { at, .. }, Look::Found(models)) => models.get(*at).map(|model| model.id.clone()),
            (Row::Exact(id), _) => Some(id.clone()),
            _ => None,
        }
    }
}

/// The button that shows a choice and opens the list below it.
pub(super) fn opener(id: &'static str, label: impl Into<SharedString>, words: impl Into<SharedString>, is_open: bool, is_enabled: bool, theme: &Theme) -> Stateful<Div> {
    let hover = theme.highlight;
    press(id, label, theme)
        .aria_expanded(is_open)
        .max_w(px(260.))
        .gap(px(7.))
        .px(px(8.))
        .py(px(6.))
        .rounded(px(6.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if is_enabled { theme.heading } else { theme.faint })
        .when(is_open, |button| button.bg(hover))
        .when(is_enabled, |button| button.hover(move |style| style.bg(hover)))
        .when(!is_enabled, |button| button.cursor_default())
        .child(div().min_w_0().truncate().child(words.into()))
        .child(controls::icon("chevron", 12., theme.faint))
}

/// One line of a list, with a check mark at what is chosen.
pub(super) fn option(id: impl Into<ElementId>, label: impl Into<SharedString>, name: impl IntoElement, is_selected: bool, is_active: bool, theme: &Theme) -> Stateful<Div> {
    let hover = theme.highlight;
    press(id, label, theme)
        .role(gpui::Role::ListBoxOption)
        .aria_selected(is_selected)
        .tab_stop(false)
        .h(px(30.))
        .w_full()
        .gap(px(7.))
        .pl(px(5.))
        .pr(px(8.))
        .rounded(px(6.))
        .when(is_active, |row| row.bg(hover))
        .hover(move |style| style.bg(hover))
        .child(div().w(px(14.)).flex_none().children(is_selected.then(|| controls::icon("check", 12., theme.accent))))
        .child(div().flex_1().min_w_0().truncate().font_weight(if is_selected { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM }).text_color(if is_selected { theme.heading } else { theme.text }).child(name))
}

/// A word that marks one line of a list.
pub(super) fn chip(word: &'static str, theme: &Theme) -> Div {
    div().flex_none().px(px(7.)).py(px(2.)).rounded_full().bg(theme.accent.opacity(0.1)).text_color(theme.accent).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).child(word)
}

/// A list with a field that searches it. The arrows go through it, and Escape or a click beside it closes it.
pub(super) fn searchable(
    query: &Entity<InputState>,
    body: Div,
    close: fn(&mut Sheet, &mut Window, &mut Context<Sheet>),
    step: fn(&mut Sheet, isize),
    theme: &Theme,
    cx: &mut Context<Sheet>,
) -> [Deferred; 2] {
    controls::bare_field(query, theme, cx);
    let search = div().flex().items_center().gap(px(8.)).px(px(10.)).py(px(8.)).border_b_1().border_color(theme.border).child(controls::icon("search", 13., theme.faint)).child(div().flex_1().child(Input::new(query))).child(controls::key_hint("esc", 1., theme));
    let list = controls::popover(theme)
        .id("picker")
        .key_context("Picker")
        .on_action(cx.listener(move |sheet, _: &Close, window, cx| close(sheet, window, cx)))
        .on_action(cx.listener(move |sheet, _: &Up, _, cx| {
            step(sheet, -1);
            cx.notify();
        }))
        .on_action(cx.listener(move |sheet, _: &Down, _, cx| {
            step(sheet, 1);
            cx.notify();
        }))
        .w(px(340.))
        .text_size(px(13.))
        .child(search)
        .child(body);
    // A click beside the list closes it and does nothing else.
    let beside = div().id("beside-picker").occlude().size(px(10000.)).on_mouse_down(MouseButton::Left, cx.listener(move |sheet, _, window, cx| {
        close(sheet, window, cx);
        cx.stop_propagation();
    }));
    let list = deferred(anchored().anchor(gpui::Anchor::TopRight).snap_to_window_with_margin(px(14.)).child(list)).with_priority(2);
    [deferred(anchored().position(Default::default()).child(beside)).with_priority(1), list]
}

/// A button with its list, if that is open.
pub(super) fn below(button: Stateful<Div>, list: Option<[Deferred; 2]>) -> Div {
    div().relative().min_w_0().child(button).child(div().absolute().right_0().top(px(34.)).children(list.into_iter().flatten()))
}

impl Sheet {
    pub(super) fn toggle_picker(&mut self, used_for: Use, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.picker.as_ref().is_some_and(|picker| picker.used_for == used_for) {
            return self.close_picker(window, cx);
        }
        let choice = self.model.choice;
        let hint = match (choice, used_for) {
            (Choice::OpenRouter, Use::Answers) => "Search every model on OpenRouter…",
            (Choice::Ollama, Use::Answers) => "Search installed Ollama models…",
            (Choice::Custom, Use::Answers) => "Search models on this endpoint…",
            (Choice::Claude, Use::Answers) => "Search Claude Code models…",
            (Choice::Codex, Use::Answers) => "Search Codex models…",
            (Choice::Ollama, _) => "Search installed vision models…",
            (Choice::Claude | Choice::Codex, _) => "Choose a vision model…",
            _ => "Choose a PDF transcription model…",
        };
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let events = cx.subscribe_in(&query, window, |sheet, _, event, window, cx| match event {
            InputEvent::Change => {
                let choice = sheet.model.choice;
                if let Some(picker) = &mut sheet.model.picker {
                    picker.search(choice, cx);
                }
                cx.notify();
            }
            InputEvent::PressEnter { .. } => sheet.take_row(sheet.model.picker.as_ref().map_or(0, |picker| picker.active), window, cx),
            _ => {}
        });
        window.focus(&query.focus_handle(cx), cx);
        let models = match (&self.model.look, used_for) {
            _ if choice == Choice::OpenRouter => Look::Looking,
            (Look::Found(models), Use::Answers) => Look::Found(Arc::new(acting(models).cloned().collect())),
            (Look::Found(models), Use::Pages) if choice != Choice::Custom => Look::Found(Arc::new(models.iter().filter(|model| model.sees == Some(true)).cloned().collect())),
            (look, _) => look.clone(),
        };
        let mut picker = Picker { used_for, query, models, rows: vec![], active: 0, list: UniformListScrollHandle::new(), _events: events, _load: None };
        picker.search(choice, cx);
        self.model.picker = Some(picker);
        if choice == Choice::OpenRouter {
            self.load_catalog(window, cx);
        }
        cx.notify();
    }

    fn load_catalog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = cx.background_spawn(async { catalog() });
        let load = cx.spawn_in(window, async move |sheet, cx| {
            let result = work.await;
            let _ = sheet.update(cx, |sheet, cx| {
                let choice = sheet.model.choice;
                let Some(picker) = &mut sheet.model.picker else { return };
                let result = result.map(|models| if picker.used_for == Use::Answers { Arc::new(acting(&models).cloned().collect()) } else { models });
                picker.models = result.map_or_else(Look::Failed, Look::Found);
                picker.search(choice, cx);
                cx.notify();
            });
        });
        if let Some(picker) = &mut self.model.picker {
            picker.models = Look::Looking;
            picker._load = Some(load);
        }
        cx.notify();
    }

    pub(super) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.picker.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn take_row(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, used_for)) = self.model.picker.as_ref().and_then(|picker| Some((picker.value(at)?, picker.used_for))) else { return };
        let is_typed = self.model.picker.as_ref().is_some_and(|picker| matches!(picker.rows[at], Row::Exact(_)));
        self.close_picker(window, cx);
        if is_typed && used_for == Use::Answers {
            return self.try_model(id, cx);
        }
        self.take_model(used_for, &id, cx);
    }

    fn row(&self, at: usize, picker: &Picker, current: &str, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let line = div().h(px(30.)).w_full().flex().items_center().gap(px(7.));
        let (id, name, is_recommended, detail) = match (&picker.rows[at], &picker.models) {
            (Row::Group(name), _) => return line.px(px(8.)).pt(px(6.)).text_size(px(10.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.faint).child(*name).into_any_element(),
            (Row::Exact(id), _) if picker.used_for == Use::Answers => (id.clone(), format!("Test “{id}”"), false, "for tools".to_string()),
            (Row::Exact(id), _) => (id.clone(), format!("Use “{id}”"), false, "as-is".to_string()),
            (Row::Model { at, is_recommended }, Look::Found(models)) => {
                let model = &models[*at];
                let detail = if self.model.choice.agent().is_some() { model.sees.filter(|sees| *sees).map_or(String::new(), |_| "vision".to_string()) } else { price(model) };
                (model.id.clone(), model.name.clone(), *is_recommended, detail)
            }
            _ => return line.into_any_element(),
        };
        option(("model", at), name.clone(), name, id == current, at == picker.active, theme)
            .on_click(cx.listener(move |sheet, _, window, cx| sheet.take_row(at, window, cx)))
            .when(is_recommended, |row| row.child(chip("Recommended", theme)))
            .child(div().flex_none().text_size(px(11.)).text_color(theme.faint).child(detail))
            .into_any_element()
    }

    fn picker_body(&self, picker: &Picker, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let choice = self.model.choice;
        let note = |words: SharedString| div().p(px(10.)).text_size(px(12.)).text_color(theme.dim).child(words);
        let is_searching = !picker.query.read(cx).value().trim().is_empty();
        let list = (!picker.rows.is_empty()).then(|| {
            let count = picker.rows.len();
            let current = settings::setting(&self.store, choice, picker.used_for.setting());
            uniform_list(
                "models",
                count,
                cx.processor(move |sheet: &mut Self, range: std::ops::Range<usize>, _, cx| {
                    let theme = *cx.global::<Theme>();
                    let Some(picker) = &sheet.model.picker else { return vec![] };
                    range.filter(|at| *at < picker.rows.len()).map(|at| sheet.row(at, picker, &current, &theme, cx)).collect()
                }),
            )
            .track_scroll(&picker.list)
            .h(px((count as f32 * 30.).min(256.)))
        });
        let words = match &picker.models {
            Look::Idle | Look::Looking => Some(note(if choice == Choice::Ollama { "Looking for installed models…" } else { "Loading models…" }.into())),
            Look::Failed(failure) => {
                let reason = match choice {
                    Choice::OpenRouter => "Couldn't reach OpenRouter for the model list.".to_string(),
                    _ if failure.kind == Kind::Network => format!("Couldn't load models from {}.", choice.name()),
                    _ => failure.message.clone(),
                };
                let again = text_action("models-again", "Try again", theme).on_click(cx.listener(|sheet, _, window, cx| {
                    if sheet.model.choice == Choice::OpenRouter {
                        sheet.load_catalog(window, cx);
                    } else {
                        sheet.close_picker(window, cx);
                        sheet.look_up(window, cx);
                    }
                }));
                Some(note(reason.into()).flex().flex_wrap().gap(px(4.)).child(again))
            }
            Look::Found(_) if picker.rows.iter().any(|row| matches!(row, Row::Model { .. })) => None,
            Look::Found(_) => Some(note(
                match (choice, picker.used_for) {
                    _ if is_searching => "No matching models.",
                    (_, Use::Answers) if !self.model.models().is_empty() => "None of these models is known to use tools, and one without them cannot work with your books. Type the name of a model to test it.",
                    (Choice::Ollama, Use::Answers) => "No models are installed yet.",
                    (Choice::Ollama, _) => "No installed vision models.",
                    (Choice::Custom, _) => "This endpoint listed no models.",
                    (Choice::OpenRouter, _) => "OpenRouter returned no models.",
                    (_, Use::Pages) => "No vision-capable models.",
                    _ => "It returned no models.",
                }
                .into(),
            )),
        };
        div().p(px(4.)).children(list).children(words)
    }

    /// The button that shows the model and opens the list below it.
    pub(super) fn picker_button(&self, used_for: Use, words: impl Into<SharedString>, is_enabled: bool, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let words = words.into();
        let open = self.model.picker.as_ref().filter(|picker| picker.used_for == used_for);
        let button = opener(used_for.setting(), words.clone(), words, open.is_some(), is_enabled, theme)
            .when(is_enabled, |button| button.on_click(cx.listener(move |sheet, _, window, cx| sheet.toggle_picker(used_for, window, cx))));
        let list = open.map(|picker| {
            let step = |sheet: &mut Sheet, by| {
                if let Some(picker) = &mut sheet.model.picker {
                    picker.step(by);
                }
            };
            searchable(&picker.query, self.picker_body(picker, theme, cx), Self::close_picker, step, theme, cx)
        });
        below(button, list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str, price: Option<(f64, f64)>) -> Model {
        Model { id: id.into(), name: name.into(), sees: None, acts: Some(true), reasoning: vec![], default_reasoning: String::new(), price }
    }

    #[test]
    fn suggestions_come_first_until_someone_searches() {
        let models = [model("a/one", "One", None), model("google/gemini-3.5-flash", "Gemini 3.5 Flash", None), model(RECOMMENDED, "Claude Sonnet 5", None)];
        let row = |at, is_recommended| Row::Model { at, is_recommended };
        assert_eq!(rows(&models, "", true, true), [Row::Group("SUGGESTED"), row(2, true), row(1, false), Row::Group("ALL MODELS"), row(0, false), row(1, false), row(2, false)]);
        assert_eq!(rows(&models, " flash GOOGLE ", true, true), [row(1, false)]);
        assert_eq!(rows(&models, "my/model", true, true), [Row::Exact("my/model".into())]);
        assert!(rows(&models, "my/model", true, false).is_empty());
        assert_eq!(rows(&models[..1], "", true, true), [row(0, false)]);
    }

    #[test]
    fn prices_are_for_a_million_tokens() {
        let shown = |input: f64, output: f64| price(&model("a", "a", Some((input, output))));
        assert_eq!([shown(0., 0.), shown(-1., -1.), shown(3., 15.), shown(0.15, 0.6), shown(150., 12.34)], ["Free", "Varies", "$3 · $15", "$0.15 · $0.6", "$150 · $12.3"]);
        assert_eq!(price(&model("a", "a", None)), "");
    }
}
