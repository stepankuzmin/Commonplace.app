//! Preferences belong to this Mac and never travel with a document.

mod provider;
mod questions;

use super::{Canvas, card};
use crate::{settings, theme::Theme};
use gpui::{
    AnyElement, Context, Div, FocusHandle, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString, Stateful, StatefulInteractiveElement,
    Styled, Subscription, Window, div, prelude::FluentBuilder, px,
};
#[derive(Default)]
pub(super) struct Sheet {
    appearance: Option<Subscription>,
    focus: Option<FocusHandle>,
    profile: Option<provider::Profile>,
    editor: Option<questions::Editor>,
    theme: String,
    status: String,
}

impl Sheet {
    pub fn is_open(&self) -> bool {
        self.focus.is_some()
    }
}

fn row() -> Div {
    div().flex().flex_wrap().items_center().gap(px(8.))
}

fn button(label: impl Into<SharedString>, selected: bool, theme: Theme) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(label.clone())
        .role(gpui::Role::Button)
        .aria_label(label.clone())
        .cursor_pointer()
        .px(px(10.))
        .py(px(6.))
        .rounded(px(7.))
        .bg(if selected { theme.highlight_strong } else { theme.card_head })
        .hover(move |style| style.bg(theme.highlight))
        .child(label)
}

impl Canvas {
    pub(super) fn sync_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.appearance.is_some() {
            return;
        }
        cx.set_global(settings::questions::Questions::load(&self.store));
        let preferences = self.store.preferences();
        let text = |key| preferences.get(key).and_then(|v| v.as_str()).unwrap_or_default();
        self.settings.theme = text("rh-theme").to_string();
        self.read_auto_tidy(cx);
        self.settings.appearance = Some(cx.observe_window_appearance(window, |canvas, window, cx| canvas.apply_theme(window, cx)));
        self.apply_theme(window, cx);
    }

    fn apply_theme(&self, window: &Window, cx: &mut Context<Self>) {
        let theme = match self.settings.theme.as_str() {
            "dark" => Theme::dark(),
            "light" => Theme::light(),
            _ => Theme::for_appearance(window.appearance()),
        };
        if theme.is_dark != cx.global::<Theme>().is_dark {
            cx.set_global(theme);
            cx.notify();
        }
    }

    /// Commits to light or dark, also when the app followed the system until now.
    pub(super) fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if cx.global::<Theme>().is_dark { "light" } else { "dark" };
        self.settings.theme = next.to_string();
        self.preference("rh-theme", Some(next), cx);
        self.apply_theme(window, cx);
    }

    /// Lays out every document again in another size.
    fn set_reading_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        card::set_reading_scale(scale);
        self.fit_panes(window);
        let ids: Vec<String> = self.cards.iter().map(|card| card.id.clone()).collect();
        ids.iter().for_each(|id| self.lay_out_soon(id, cx));
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.settings.focus = Some(focus);
        self.select_provider(settings::chosen(&self.store).unwrap_or(settings::Choice::OpenRouter), window, cx);
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.focus = None;
        self.settings.profile = None;
        self.settings.editor = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn preference(&mut self, key: &str, value: Option<&str>, cx: &mut Context<Self>) {
        self.settings.status = self.store.set_preference(key, value).err().map(|error| error.to_string()).unwrap_or_default();
        self.read_auto_tidy(cx);
        cx.notify();
    }

    fn appearance_settings(&self, cx: &mut Context<Self>) -> Div {
        let theme = *cx.global::<Theme>();
        let selected = match self.settings.theme.as_str() {
            "light" | "dark" => &self.settings.theme,
            _ => "system",
        };
        let colors = row()
            .child("Theme")
            .children([("system", "System"), ("light", "Light"), ("dark", "Dark")].map(|(key, label)| {
                button(label, selected == key, theme).on_click(cx.listener(move |canvas, _, window, cx| {
                    canvas.settings.theme = key.to_string();
                    canvas.preference("rh-theme", Some(key), cx);
                    canvas.apply_theme(window, cx);
                }))
            }));
        let scale = card::reading_scale();
        let size = row().child("Reading size").children(
            [("A−".into(), scale - 0.1), (format!("{:.0}%", scale * 100.), 1.), ("A+".into(), scale + 0.1)].map(|(label, value)| {
                button(label, false, theme).on_click(cx.listener(move |canvas, _, window, cx| {
                    let next = (value.clamp(0.8, 1.4) * 100.).round() / 100.;
                    canvas.preference("rh-reading-scale", Some(&next.to_string()), cx);
                    canvas.set_reading_scale(next, window, cx);
                }))
            }),
        );
        div().flex().flex_col().gap(px(14.)).child(colors).child(size)
    }

    pub(super) fn settings_sheet(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let focus = self.settings.focus.as_ref()?;
        let theme = *cx.global::<Theme>();
        let header = row()
            .justify_between()
            .child(div().text_size(px(18.)).child("Settings"))
            .child(button("Done", false, theme).on_click(cx.listener(|canvas, _, window, cx| canvas.close_settings(window, cx))));
        let panel = div()
            .id("settings-panel")
            .occlude()
            .track_focus(focus)
            .w(px(560.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .bg(theme.card)
            .border_1()
            .border_color(theme.border)
            .rounded(px(16.))
            .shadow_lg()
            .p(px(22.))
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .text_color(theme.text)
            .on_key_down(cx.listener(|canvas, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    if canvas.settings.editor.is_some() {
                        canvas.close_editor(window, cx);
                    } else {
                        canvas.close_settings(window, cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(div().mt(px(18.)).child(self.appearance_settings(cx)))
            .child(div().mt(px(18.)).child(self.provider_settings(cx)))
            .when(!self.settings.status.is_empty(), |view| {
                view.child(div().mt(px(12.)).child(self.settings.status.clone()))
            })
            .child(div().mt(px(18.)).child(self.quick_settings(cx)));
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .p(px(20.))
                .bg(gpui::black().opacity(0.24))
                .on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_settings(window, cx)))
                .child(panel)
                .into_any_element(),
        )
    }
}
