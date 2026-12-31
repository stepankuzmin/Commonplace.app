//! The settings: one window in the window for every choice that belongs to the person and not to a canvas.

mod fonts;
mod model;
mod picker;
mod privacy;
mod questions;
mod servers;
mod simple;
#[cfg(test)]
mod tests;

pub use model::Purpose;

use crate::{
    controls::{self, press},
    settings::{self, Choice},
    store::Store,
    theme::{MEDIUM, Theme},
};
use gpui::{
    AnyElement, App, Context, Div, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding, MouseButton, ParentElement, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

pub fn keys() -> Vec<KeyBinding> {
    picker::keys()
}

/// What the canvas has to know.
pub enum Event {
    Theme,
    ReadingSize(f32),
    Fonts,
    AutoCollapse,
    Minimap,
    /// Another provider, model or key answers from now on.
    Provider,
    /// The person has finished the setup.
    Ready,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section {
    Appearance,
    Canvas,
    Questions,
    Images,
    Model,
    Servers,
    Privacy,
}

const SECTIONS: [(Section, &str); 7] = [
    (Section::Appearance, "Appearance"),
    (Section::Canvas, "Canvas"),
    (Section::Questions, "Quick questions"),
    (Section::Images, "Images"),
    (Section::Model, "Model"),
    (Section::Servers, "MCP servers"),
    (Section::Privacy, "Privacy"),
];

pub struct Sheet {
    store: Store,
    focus: FocusHandle,
    section: Section,
    scroll: ScrollHandle,
    editor: Option<questions::Editor>,
    fonts: Option<fonts::Picker>,
    model: model::Pane,
    /// It is there from the first look at it, so that a typed address stays.
    servers: Option<servers::Pane>,
    /// Why the last choice could not be saved.
    problem: String,
}

impl EventEmitter<Event> for Sheet {}

impl Focusable for Sheet {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Sheet {
    pub fn new(store: Store, section: Section, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = model::Pane::new(&store, purpose, window, cx);
        let mut sheet = Self { store, focus: cx.focus_handle(), section, scroll: ScrollHandle::new(), editor: None, fonts: None, model, servers: None, problem: String::new() };
        if section == Section::Model {
            sheet.look_up(window, cx);
        }
        sheet
    }

    /// Opens the settings of the model, for a reason that the person reads there.
    pub fn show_model(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        self.model = model::Pane::new(&self.store, purpose, window, cx);
        self.section = Section::Model;
        (self.editor, self.fonts) = (None, None);
        self.look_up(window, cx);
        cx.notify();
    }

    /// Takes the keyboard to the key when that is what is missing.
    pub fn focus_key(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.focus_key(window, cx);
    }

    fn show(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if self.section == section {
            return;
        }
        self.section = section;
        self.editor = None;
        self.scroll.set_offset(Default::default());
        if section == Section::Model {
            self.model = model::Pane::new(&self.store, Purpose::Settings, window, cx);
            self.look_up(window, cx);
        }
        if section == Section::Servers {
            self.look_at_servers(window, cx);
        }
        cx.notify();
    }

    /// Keeps a choice, or says why it cannot be kept.
    fn keep(&mut self, result: anyhow::Result<()>, cx: &mut Context<Self>) {
        self.problem = result.err().map(|error| format!("This choice could not be saved. {error:#}")).unwrap_or_default();
        cx.notify();
    }

    fn set(&mut self, name: &str, value: Option<&str>, cx: &mut Context<Self>) {
        let result = self.store.set_preference(name, value);
        self.keep(result, cx);
    }

    fn set_provider(&mut self, choice: Choice, name: &str, value: &str, cx: &mut Context<Self>) {
        let result = settings::set(&self.store, choice, name, value);
        self.keep(result, cx);
        // Another model or address has to be confirmed with the button that finishes the setup.
        self.model.is_ready = settings::is_finished(&self.store) && (choice != settings::Choice::OpenRouter || self.model.has_key);
        cx.emit(Event::Provider);
    }

    /// Escape gives back one level: the list, then the editor, then the sheet.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            self.close_editor(window, cx);
        } else {
            cx.emit(Event::Close);
        }
    }

    fn side(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let (hover, bold) = (theme.highlight, theme.heading);
        let step = |sheet: &mut Self, by: isize, window: &mut Window, cx: &mut Context<Self>| {
            let at = SECTIONS.iter().position(|(section, _)| *section == sheet.section).unwrap_or(0) as isize;
            sheet.show(SECTIONS[(at + by).rem_euclid(SECTIONS.len() as isize) as usize].0, window, cx);
        };
        let items = SECTIONS.iter().map(|(section, name)| {
            let (section, is_selected) = (*section, *section == self.section);
            press(*name, *name, theme)
                .role(gpui::Role::Tab)
                .aria_selected(is_selected)
                .h(px(32.))
                .px(px(6.))
                .rounded(px(6.))
                .font_weight(MEDIUM)
                .text_color(if is_selected { theme.heading } else { theme.dim })
                .when(is_selected, |item| item.bg(hover))
                .hover(move |style| style.bg(hover).text_color(bold))
                .on_key_down(cx.listener(move |sheet, event: &gpui::KeyDownEvent, window, cx| {
                    let by = match event.keystroke.key.as_str() {
                        "down" => 1,
                        "up" => -1,
                        _ => return,
                    };
                    step(sheet, by, window, cx);
                    controls::step_focus(&sheet.focus, by < 0, window, cx);
                }))
                .on_click(cx.listener(move |sheet, _, window, cx| sheet.show(section, window, cx)))
                .child(*name)
        });
        let identity = div().px(px(6.)).text_size(px(11.)).text_color(theme.dim).child(div().font_weight(MEDIUM).text_color(theme.text).child("Commonplace")).child("This Mac").child(version(option_env!("COMMONPLACE_COMMIT")));
        div()
            .w(px(176.))
            .flex_none()
            .flex()
            .flex_col()
            .pt(px(24.))
            .px(px(10.))
            .pb(px(16.))
            .border_r_1()
            .border_color(theme.border)
            .bg(theme.bar.opacity(0.55))
            .child(div().h(px(28.)).flex().items_center().px(px(6.)).mb(px(12.)).text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child("Settings"))
            .child(div().flex().flex_col().gap(px(2.)).children(items))
            .child(div().flex_1())
            .child(identity)
    }
}

/// `make` gives the commit. Without it, only the version is there.
fn version(commit: Option<&str>) -> String {
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    commit.map_or(version.into(), |commit| format!("{version} ({commit})"))
}

/// One line of the settings: what it is, what it does, and the control.
fn row(label: impl Into<SharedString>, detail: impl Into<SharedString>, control: impl IntoElement, theme: &Theme) -> Div {
    let detail: SharedString = detail.into();
    let words = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_color(theme.heading).font_weight(MEDIUM).child(label.into()))
        .when(!detail.is_empty(), |words| words.child(div().max_w(px(298.)).text_size(px(12.)).text_color(theme.dim).child(detail)));
    div().flex().items_center().justify_between().gap(px(16.)).min_h(px(56.)).child(words).child(div().flex_none().child(control))
}

impl Render for Sheet {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = *cx.global::<Theme>();
        let title = SECTIONS.iter().find(|(section, _)| *section == self.section).map_or("", |(_, name)| name);
        let body: AnyElement = match self.section {
            Section::Appearance => self.appearance(&theme, cx).into_any_element(),
            Section::Canvas => self.canvas(&theme, cx).into_any_element(),
            Section::Questions => self.questions(&theme, window, cx).into_any_element(),
            Section::Images => self.images(&theme, cx).into_any_element(),
            Section::Model => self.model(&theme, window, cx).into_any_element(),
            Section::Servers => self.servers(&theme, window, cx).into_any_element(),
            Section::Privacy => self.privacy(&theme, cx).into_any_element(),
        };
        let (hover, bold) = (theme.highlight, theme.heading);
        let close = press("close-settings", "Close settings", &theme).debug_selector(|| "close-settings".into()).justify_center().size(px(28.)).rounded(px(6.)).hover(move |style| style.bg(hover).text_color(bold)).child(controls::icon("close", 16., theme.dim)).on_click(cx.listener(|_, _, _, cx| cx.emit(Event::Close)));
        let head = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .pt(px(24.))
            .pb(px(14.))
            .pl(px(28.))
            .pr(px(14.))
            .border_b_1()
            .border_color(theme.border)
            .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(title))
            .child(close);
        let pane = div().flex_1().min_w_0().flex().flex_col().child(head).child(
            div()
                .id("settings-body")
                .debug_selector(|| "settings-body".into())
                .role(gpui::Role::TabPanel)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .pt(px(20.))
                .px(px(28.))
                .pb(px(28.))
                .when(!self.problem.is_empty(), |body| body.child(div().mb(px(10.)).text_color(theme.warn).child(self.problem.clone())))
                .child(body),
        );
        let sheet = div()
            .id("settings-sheet")
            .role(gpui::Role::Dialog)
            .aria_label("Settings")
            .key_context("Dialog")
            .track_focus(&self.focus)
            .on_action(cx.listener(|sheet, _: &controls::Close, window, cx| sheet.escape(window, cx)))
            .on_action(cx.listener(|sheet, _: &controls::Next, window, cx| controls::step_focus(&sheet.focus, false, window, cx)))
            .on_action(cx.listener(|sheet, _: &controls::Last, window, cx| controls::step_focus(&sheet.focus, true, window, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .occlude()
            .flex()
            .w(px(640.))
            .max_w_full()
            .h(px(480.))
            .max_h_full()
            .overflow_hidden()
            .rounded(px(12.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.card)
            .shadow_xl()
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .text_color(theme.text)
            .child(self.side(&theme, cx))
            .child(pane);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(theme.scrim)
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(Event::Close)))
            .child(controls::enter("settings-in", div().max_h_full().max_w_full().flex().child(sheet), px(6.), cx))
    }
}
