//! The settings over the canvas view, and what the app does when nobody can answer.

use super::{CanvasView, card};
use crate::{
    ai::{Failure, Kind, agents},
    settings::{self, Choice, questions::Questions},
    settings_sheet::{Event, Purpose, Section, Sheet},
    text::layout::set_dark,
    theme::Theme,
};
use gpui::{AnyWindowHandle, AppContext, Context, Entity, Focusable, Subscription, WeakFocusHandle, Window};
use std::collections::HashSet;

/// What waits until somebody can answer.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum After {
    Answer(String),
    New,
}

#[derive(Default)]
pub(super) struct Setup {
    window: Option<AnyWindowHandle>,
    _appearance: Option<Subscription>,
    sheet: Option<(Entity<Sheet>, Subscription)>,
    after: Vec<After>,
    /// What had the keyboard before the settings opened.
    pub before: Option<WeakFocusHandle>,
    /// Whether somebody can answer. It is known after a look into the Keychain.
    pub is_ready: Option<bool>,
    /// Whether the images here were laid out for the dark theme.
    was_dark: Option<bool>,
    pub shows_minimap: bool,
    /// The answers that were tried again with another model.
    retried: HashSet<String>,
}

impl Setup {
    pub fn is_open(&self) -> bool {
        self.sheet.is_some()
    }

    pub fn sheet(&self) -> Option<Entity<Sheet>> {
        self.sheet.as_ref().map(|(sheet, _)| sheet.clone())
    }
}

/// What a person can do about a failure.
#[derive(Debug, PartialEq)]
enum Help {
    /// The settings, which say what is missing. The question is asked again afterwards.
    Settings,
    /// Another model of the same tool.
    OtherModel,
    Toast { message: String, action: &'static str, opens_settings: bool },
    None,
}

fn help_for(choice: Choice, failure: &Failure, was_retried: bool) -> Help {
    match (failure.kind, choice.agent()) {
        (Kind::Key | Kind::Refused | Kind::Settings | Kind::Missing | Kind::SignedOut, _) => Help::Settings,
        (Kind::Model, Some(_)) if !was_retried => Help::OtherModel,
        (Kind::Provider | Kind::Network, Some(agent)) => Help::Toast { message: format!("{} could not finish the answer.", agent.name()), action: "Retry", opens_settings: false },
        (Kind::Provider | Kind::Network, None) if choice == Choice::Ollama => Help::Toast { message: failure.message.clone(), action: "Troubleshoot", opens_settings: true },
        _ => Help::None,
    }
}

impl CanvasView {
    /// Follows the theme that the person has chosen, or the one of the Mac.
    pub(super) fn sync_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup._appearance.is_none() {
            cx.set_global(Questions::load(&self.store));
            self.setup.window = Some(window.window_handle());
            self.setup._appearance = Some(cx.observe_window_appearance(window, |canvas_view, window, cx| canvas_view.apply_theme(window, cx)));
            self.apply_theme(window, cx);
            self.read_auto_collapse(cx);
            self.setup.shows_minimap = settings::shows_minimap(&self.store);
        }
    }

    /// Does something here and in every other window.
    fn everywhere(&mut self, act: impl Fn(&mut Self, &mut Window, &mut Context<Self>), window: &mut Window, cx: &mut Context<Self>) {
        act(self, window, cx);
        crate::window::in_others(window, cx, act);
    }

    fn apply_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = settings::is_dark(&self.store);
        // The title bar tells GPUI about its change at once, so this waits until the canvas view is free.
        cx.foreground_executor().spawn(async move { crate::window::set_appearance(chosen) }).detach();
        let theme = match chosen {
            Some(true) => Theme::dark(),
            Some(false) => Theme::light(),
            None => Theme::for_appearance(window.appearance()),
        };
        if theme.is_dark != cx.global::<Theme>().is_dark {
            cx.set_global(theme);
            cx.refresh_windows();
            cx.notify();
        }
        set_dark(theme.is_dark);
        if self.setup.was_dark.replace(theme.is_dark).is_some_and(|was_dark| was_dark != theme.is_dark) {
            // Images take another size with the paper around them.
            let ids: Vec<String> = self.cards.iter().filter(|card| !card.layout.figures.is_empty()).map(|card| card.id.clone()).collect();
            ids.iter().for_each(|id| self.lay_out_soon(id, cx));
        }
    }

    /// Commits to light or dark, also when the app followed the system until now.
    pub(super) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.global::<Theme>().is_dark { "light" } else { "dark" };
        if let Err(error) = self.store.set_preference("theme", Some(next)) {
            self.show_toast(format!("The theme could not be saved. {error:#}"), cx);
        }
        self.everywhere(Self::apply_theme, window, cx);
    }

    pub(super) fn toggle_minimap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = settings::toggle_minimap(&self.store) {
            return self.show_toast(format!("The minimap setting could not be saved. {error:#}"), cx);
        }
        self.sync_minimap(window, cx);
    }

    fn sync_minimap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = settings::shows_minimap(&self.store);
        self.everywhere(|canvas_view, _, cx| {
            canvas_view.setup.shows_minimap = shown;
            cx.notify();
        }, window, cx);
    }

    /// Lays out every document again in another size.
    fn set_reading_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        card::set_reading_scale(scale);
        self.fit_panes(window);
        self.lay_out_all(cx);
    }

    fn lay_out_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<String> = self.cards.iter().map(|card| card.id.clone()).collect();
        ids.iter().for_each(|id| self.lay_out_soon(id, cx));
    }

    /// Shows every text in the fonts that were just chosen.
    pub(super) fn show_fonts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A layout that is on its way still has the old font.
        self.layouts.clear();
        // As after a change of the size, the line at the top of a pane stays there.
        self.reader.panes.iter_mut().for_each(|pane| pane.em = 0.);
        self.fit_panes(window);
        let system = self.system(cx);
        if let Some(canvas) = &self.canvas {
            for card in &mut self.cards {
                if let Some(document) = canvas.document(&card.id) {
                    card.change(|card| card.fit_question(document, &system));
                }
            }
        }
        self.lay_out_all(cx);
        cx.notify();
    }

    pub fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.sheet.is_some() { self.close_settings(window, cx) } else { self.open_sheet(Section::Appearance, Purpose::Settings, window, cx) }
    }

    /// Opens the settings of the model. `after` happens when somebody can answer.
    pub(super) fn open_setup(&mut self, purpose: Purpose, after: Option<After>, window: &mut Window, cx: &mut Context<Self>) {
        let wants_key = matches!(&purpose, Purpose::Recovery(_)) && settings::chosen(&self.store).has_key();
        self.open_sheet(Section::Model, purpose, window, cx);
        let Some((sheet, _)) = &self.setup.sheet else { return };
        self.setup.after.extend(after);
        if wants_key {
            sheet.update(cx, |sheet, cx| sheet.focus_key(window, cx));
        }
    }

    fn open_sheet(&mut self, section: Section, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.had_keyboard(window, cx);
        if !self.dismiss_panels(window, cx) {
            return;
        }
        if let Some((sheet, _)) = &self.setup.sheet {
            return sheet.clone().update(cx, |sheet, cx| sheet.show_model(purpose, window, cx));
        }
        self.setup.before = before;
        let store = self.store.clone();
        let sheet = cx.new(|cx| Sheet::new(store, section, purpose, window, cx));
        window.focus(&sheet.focus_handle(cx), cx);
        let events = cx.subscribe_in(&sheet, window, |canvas_view, _, event, window, cx| match event {
            Event::Minimap => canvas_view.sync_minimap(window, cx),
            Event::Theme => canvas_view.everywhere(Self::apply_theme, window, cx),
            Event::AutoCollapse => canvas_view.everywhere(|canvas_view, _, cx| canvas_view.read_auto_collapse(cx), window, cx),
            Event::ReadingSize(scale) => canvas_view.everywhere(|canvas_view, window, cx| canvas_view.set_reading_scale(*scale, window, cx), window, cx),
            Event::Fonts => {
                card::load_fonts(&canvas_view.store, cx.text_system());
                canvas_view.everywhere(Self::show_fonts, window, cx);
            }
            Event::Provider => canvas_view.everywhere(|canvas_view, _, cx| canvas_view.look_if_ready(cx), window, cx),
            Event::Close => canvas_view.close_settings(window, cx),
            Event::Ready => {
                let after = std::mem::take(&mut canvas_view.setup.after);
                canvas_view.close_settings(window, cx);
                canvas_view.setup.is_ready = Some(true);
                for waiting in after {
                    match waiting {
                        After::New => canvas_view.new_canvas(window, cx),
                        After::Answer(id) => canvas_view.try_again(&id, cx),
                    }
                }
            }
        });
        self.setup.sheet = Some((sheet, events));
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_panels(window, cx);
        self.setup.sheet = None;
        self.setup.after.clear();
        // A field that stayed open, such as the one in the reader, goes on where it was.
        let before = self.setup.before.take();
        self.give_back(before, window, cx);
        self.look_if_ready(cx);
        self.forget_page_reader();
        cx.notify();
    }

    /// Finds out in the background whether somebody can answer.
    pub(super) fn look_if_ready(&mut self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let look = cx.background_spawn(async move { settings::is_ready(&store) });
        cx.spawn(async move |canvas_view, cx| {
            let is_ready = look.await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                canvas_view.setup.is_ready = Some(is_ready);
                cx.notify();
            });
        })
        .detach();
    }

    fn try_again(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(title) = self.canvas.as_ref().and_then(|canvas| canvas.document(id)).filter(|_| self.can_try(id)).map(|document| document.title.clone()) {
            self.show_toast(format!("Retrying “{}”.", if title.is_empty() { "ask" } else { &title }), cx);
            self.try_once_more(id, cx);
        }
    }

    /// Offers what can be done about an answer that did not come.
    pub(super) fn help_after(&mut self, id: &str, failure: Failure, cx: &mut Context<Self>) {
        let choice = settings::chosen(&self.store);
        let id = id.to_string();
        let help = help_for(choice, &failure, self.setup.retried.contains(&id));
        // A note that became a question is a note again, so there is no question to repeat.
        if help != Help::Settings && !self.can_try(&id) {
            return;
        }
        match help {
            Help::None => {}
            Help::Settings => {
                if matches!(failure.kind, Kind::Key | Kind::Refused) {
                    // The next canvas must not start before the key works.
                    self.setup.is_ready = Some(false);
                    let store = self.store.clone();
                    cx.background_spawn(async move { drop(settings::set_ready(&store, false)) }).detach();
                }
                self.recover(failure.message, id, cx);
            }
            Help::Toast { message, action, opens_settings } => {
                let reason = message.clone();
                let again = move |canvas_view: &mut CanvasView, _: &mut Window, cx: &mut Context<CanvasView>| if opens_settings { canvas_view.recover(reason.clone(), id.clone(), cx) } else { canvas_view.try_again(&id, cx) };
                self.show_toast_with(message, action, again, cx);
            }
            Help::OtherModel => {
                self.setup.retried.insert(id.clone());
                let (store, agent) = (self.store.clone(), choice.agent().expect("only a tool has this failure"));
                let work = cx.background_spawn(async move {
                    let models = agents::models(agent, &store.folder().join("codex")).ok()?;
                    let current = settings::setting(&store, choice, "model");
                    let other = models.iter().find(|model| model.id != current)?;
                    settings::set(&store, choice, "model", &other.id).ok()?;
                    settings::set(&store, choice, "reasoning", &other.default_reasoning).ok()
                });
                cx.spawn(async move |canvas_view, cx| {
                    if work.await.is_some() {
                        let _ = canvas_view.update(cx, |canvas_view, cx| canvas_view.try_again(&id, cx));
                    }
                })
                .detach();
            }
        }
    }

    fn recover(&mut self, reason: String, id: String, cx: &mut Context<Self>) {
        let (Some(window), canvas_view) = (self.setup.window, cx.entity().downgrade()) else { return };
        // The answer ends outside of any window, so the settings open at the next turn.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, cx| canvas_view.update(cx, |canvas_view, cx| canvas_view.open_setup(Purpose::Recovery(reason), Some(After::Answer(id)), window, cx)));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_failure_leads_to_what_helps() {
        let help = |choice, kind, was_retried| help_for(choice, &Failure::new(kind, "It failed."), was_retried);
        assert_eq!(help(Choice::OpenRouter, Kind::Key, false), Help::Settings);
        assert_eq!(help(Choice::Claude, Kind::SignedOut, false), Help::Settings);
        assert_eq!(help(Choice::Codex, Kind::Missing, false), Help::Settings);
        assert_eq!((help(Choice::Claude, Kind::Model, false), help(Choice::Claude, Kind::Model, true)), (Help::OtherModel, Help::None));
        assert!(matches!(help(Choice::Codex, Kind::Provider, false), Help::Toast { opens_settings: false, .. }));
        assert!(matches!(help(Choice::Ollama, Kind::Network, false), Help::Toast { opens_settings: true, .. }));
        // The card itself says why, and nothing in the settings would change it.
        assert_eq!((help(Choice::OpenRouter, Kind::Network, false), help(Choice::Claude, Kind::Stopped, false)), (Help::None, Help::None));
    }
}
