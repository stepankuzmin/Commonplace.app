//! Buttons, switches, fields and menus for the settings and every other dialog.

use crate::theme::Theme;
use gpui::{
    AnyElement, AnyView, App, AppContext, BoxShadow, Context, Div, ElementId, Entity, FontWeight, InteractiveElement, IntoElement, KeyBinding, ParentElement, Pixels, Render, Role,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Toggled, Window, actions, div, point, prelude::FluentBuilder, px, svg,
};
use gpui_base::input::{Input, InputAccessibility, InputEditorStyle, InputState, Textarea, TextareaState};

actions!(controls, [Next, Last, First, Final, Close]);

/// The keys that move between the controls of a dialog or a menu.
pub fn keys() -> Vec<KeyBinding> {
    let mut keys = vec![KeyBinding::new("down", Next, Some("Menu")), KeyBinding::new("up", Last, Some("Menu")), KeyBinding::new("home", First, Some("Menu")), KeyBinding::new("end", Final, Some("Menu"))];
    // A field has its own meaning for these keys, and here the one of the dialog wins.
    for context in ["Dialog", "Dialog > Input", "Menu"] {
        keys.extend([KeyBinding::new("tab", Next, Some(context)), KeyBinding::new("shift-tab", Last, Some(context)), KeyBinding::new("escape", Close, Some(context))]);
    }
    keys
}

/// Moves the keyboard to another control of a dialog, and from the last one to the first.
pub fn step_focus(dialog: &gpui::FocusHandle, is_back: bool, window: &mut Window, cx: &mut App) {
    // The window goes round all its controls. The ones outside the dialog are skipped.
    for _ in 0..1000 {
        if is_back { window.focus_prev(cx) } else { window.focus_next(cx) }
        if dialog.contains_focused(window, cx) && !dialog.is_focused(window) {
            return;
        }
    }
}

/// Lets the arrows, Home and End move through the lines of a menu.
pub fn with_menu_keys<E: InteractiveElement>(menu: E, focus: &gpui::FocusHandle) -> E {
    let [next, last, first, end] = [(); 4].map(|()| focus.clone());
    menu.key_context("Menu")
        .track_focus(focus)
        .on_action(move |_: &Next, window, cx| step_focus(&next, false, window, cx))
        .on_action(move |_: &Last, window, cx| step_focus(&last, true, window, cx))
        .on_action(move |_: &First, window, cx| {
            window.focus(&first, cx);
            step_focus(&first, false, window, cx);
        })
        .on_action(move |_: &Final, window, cx| {
            window.focus(&end, cx);
            step_focus(&end, true, window, cx);
        })
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        div().max_w(px(280.)).px(px(8.)).py(px(4.)).rounded(px(6.)).bg(theme.heading).text_color(theme.card).font_family(".SystemUIFont").text_size(px(11.)).shadow_md().debug_selector(|| format!("tip: {}", self.0)).child(self.0.clone())
    }
}

/// Words that appear when the pointer rests on a control.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

/// Something that can be pressed with the pointer or the keyboard. It has no look of its own but the ring of the keyboard.
pub fn press(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let ring = vec![BoxShadow { color: theme.accent, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.), inset: true }];
    div().id(id).role(Role::Button).aria_label(label).tab_index(0).cursor_pointer().flex().items_center().focus_visible(move |style| style.shadow(ring.clone()))
}

/// A quiet button with words, such as Reset.
pub fn quiet(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let label = label.into();
    quiet_as(id, label.clone(), label, theme)
}

/// A quiet button whose words are too short to say what it does.
pub fn quiet_as(id: impl Into<ElementId>, label: impl Into<SharedString>, words: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let (hover, bold) = (theme.highlight, theme.heading);
    press(id, label, theme).justify_center().flex_none().h(px(28.)).px(px(8.)).rounded(px(6.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(theme.dim).hover(move |style| style.bg(hover).text_color(bold)).child(words.into())
}

/// The main button of a dialog.
pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>, is_enabled: bool, theme: &Theme) -> Stateful<Div> {
    let label = label.into();
    let color = theme.accent;
    press(id, label.clone(), theme)
        .justify_center()
        .h(px(36.))
        .px(px(16.))
        .rounded(px(6.))
        .bg(color)
        .text_color(theme.on_accent)
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
        .map(|button| if is_enabled { button.hover(move |style| style.bg(color.opacity(0.9))) } else { button.opacity(0.45).cursor_default() })
        .child(label)
}

/// Words that do something, inside other words. The ones that open the browser are links and get the accent color.
pub fn text_action(id: impl Into<ElementId>, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let (label, bold) = (label.into(), theme.heading);
    press(id, label.clone(), theme).flex_none().rounded(px(4.)).text_color(theme.dim).font_weight(FontWeight::SEMIBOLD).hover(move |style| style.text_color(bold)).child(label)
}

pub fn icon(name: &'static str, size: f32, color: gpui::Hsla) -> impl IntoElement {
    svg().path(name).size(px(size)).flex_none().text_color(color)
}

/// A key of the keyboard beside the words of a button. `scale` is the zoom of the canvas, or 1.
pub fn key_hint(key: impl Into<SharedString>, scale: f32, theme: &Theme) -> Div {
    let size = px(16. * scale);
    div().flex_none().min_w(size).h(size).px(px(4. * scale)).flex().items_center().justify_center().rounded(px(4. * scale)).bg(theme.text.opacity(0.08)).text_size(px(10. * scale)).font_weight(FontWeight::NORMAL).text_color(theme.dim).child(key.into())
}

pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, is_on: bool, theme: &Theme) -> Stateful<Div> {
    let track = if is_on { theme.accent } else { theme.text.opacity(0.16) };
    press(id, label, theme).role(Role::Switch).aria_toggled(if is_on { Toggled::True } else { Toggled::False }).flex_none().w(px(30.)).h(px(18.)).p(px(2.)).rounded_full().bg(track).when(is_on, |track| track.justify_end()).child(div().size(px(14.)).rounded_full().bg(gpui::white()).shadow_sm())
}

/// Choices beside each other, of which one is taken.
pub fn segments(id: &'static str, choices: impl IntoIterator<Item = (SharedString, bool)>, fills: bool, theme: &Theme, choose: impl Fn(usize, &mut Window, &mut App) + Clone + 'static) -> Div {
    let theme = *theme;
    div().flex().gap(px(2.)).p(px(2.)).rounded(px(8.)).border_1().border_color(theme.border).bg(theme.background.opacity(0.55)).children(choices.into_iter().enumerate().map(move |(index, (label, is_on))| {
        let (choose, bold) = (choose.clone(), theme.heading);
        press((id, index), label.clone(), &theme)
            .role(Role::RadioButton)
            .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
            .justify_center()
            .map(|button| if fills { button.flex_1().h(px(26.)) } else { button.min_w(px(56.)).h(px(28.)) })
            .px(px(8.))
            .rounded(px(6.))
            .text_size(px(if fills { 11. } else { 12. }))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if is_on { theme.heading } else { theme.dim })
            .when(is_on, |button| button.bg(theme.card_head).shadow_sm())
            .hover(move |style| style.text_color(bold))
            .on_click(move |_, window, cx| choose(index, window, cx))
            .child(label)
    }))
}

fn editor_style(theme: &Theme) -> InputEditorStyle {
    InputEditorStyle { foreground: theme.text, muted_foreground: theme.faint, selection: theme.highlight_strong, caret: theme.heading, ..Default::default() }
}

pub fn frame(theme: &Theme, has_focus: bool) -> Div {
    let glow = vec![BoxShadow { color: theme.accent.opacity(0.14), offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }];
    div().min_w_0().rounded(px(8.)).border_1().border_color(if has_focus { theme.focus } else { theme.border }).bg(theme.card.blend(theme.background.opacity(0.55))).px(px(10.)).py(px(7.)).text_color(theme.text).when(has_focus, |field| field.shadow(glow))
}

/// A field for one line.
pub fn field(state: &Entity<InputState>, theme: &Theme, window: &Window, cx: &mut App) -> Div {
    use gpui::Focusable;
    bare_field(state, theme, cx);
    let has_focus = state.focus_handle(cx).contains_focused(window, cx);
    frame(theme, has_focus).child(Input::new(state))
}

/// A screen reader knows a field by its hint, as the person who sees it does.
fn name_of(role: Role, hint: &SharedString) -> InputAccessibility {
    InputAccessibility::new(Some(role)).with_label(Some(hint.clone()))
}

/// Colors a field that has its frame elsewhere.
pub fn bare_field(state: &Entity<InputState>, theme: &Theme, cx: &mut App) {
    let style = editor_style(theme);
    state.update(cx, |state, _| {
        state.set_accessibility(name_of(Role::TextInput, state.presentation().placeholder()));
        state.set_editor_style(style);
    });
}

/// A field for many lines.
pub fn text_area(state: &Entity<TextareaState>, theme: &Theme, window: &Window, cx: &mut App) -> Div {
    use gpui::Focusable;
    let style = editor_style(theme);
    state.update(cx, |state, _| {
        state.set_accessibility(name_of(Role::MultilineTextInput, state.presentation().placeholder()));
        state.set_editor_style(style);
    });
    let has_focus = state.focus_handle(cx).contains_focused(window, cx);
    frame(theme, has_focus).child(Textarea::new(state))
}

/// The look of a menu, a list or a popover that lies over the window.
pub fn popover(theme: &Theme) -> Div {
    div().occlude().rounded(px(12.)).border_1().border_color(theme.border).bg(theme.bar).shadow_lg().font_family(".SystemUIFont").text_color(theme.text)
}

/// One line of a menu.
pub fn menu_item(id: &'static str, label: impl Into<SharedString>, picture: Option<&'static str>, theme: &Theme) -> Stateful<Div> {
    let (label, hover, bold) = (label.into(), theme.highlight, theme.heading);
    press(id, label.clone(), theme).role(Role::MenuItem).gap(px(9.)).h(px(36.)).px(px(10.)).rounded(px(8.)).text_size(px(13.)).hover(move |style| style.bg(hover).text_color(bold)).children(picture.map(|name| icon(name, 16., theme.dim))).child(label)
}

pub fn line(theme: &Theme) -> Div {
    div().flex_none().h(px(1.)).my(px(5.)).bg(theme.border)
}

/// Something that comes in with a short movement from below, unless the person wants less motion.
pub fn enter(id: &'static str, element: Div, distance: Pixels, cx: &App) -> AnyElement {
    use gpui::{Animation, AnimationExt};
    if cx.reduce_motion() {
        return element.into_any_element();
    }
    let animation = Animation::new(std::time::Duration::from_millis(160)).with_easing(crate::motion::ease_out);
    element.relative().with_animation(id, animation, move |element, share| element.opacity(share).top(distance * (1. - share))).into_any_element()
}
