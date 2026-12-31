//! The buttons at the top of the window.

use super::{CanvasView, library::Menu};
use crate::{controls, book::Update, theme::{MEDIUM, Theme}};
use gpui::{AnyElement, Context, Div, InteractiveElement, IntoElement, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div, point, px, svg};

pub(super) fn pill(theme: &Theme) -> Div {
    div().flex().items_center().gap(px(6.)).bg(theme.bar).border_1().border_color(theme.border).rounded(px(10.)).py(px(7.)).px(px(10.)).shadow_md().occlude()
}

pub(super) fn button(id: &'static str, label: impl Into<SharedString>, theme: &Theme) -> Stateful<Div> {
    let (label, hover, bold) = (label.into(), theme.text.opacity(0.08), theme.heading);
    controls::press(id, label.clone(), theme)
        .debug_selector(|| id.into())
        .justify_center()
        .gap(px(6.))
        .h(px(24.))
        .min_w(px(24.))
        .rounded(px(6.))
        .hover(move |style| style.bg(hover).text_color(bold))
        .tooltip(controls::tip(label))
}

pub(super) fn icon(name: &'static str, theme: &Theme) -> impl IntoElement {
    svg().path(name).size(px(16.)).text_color(theme.dim)
}

pub(super) fn gap(theme: &Theme) -> Div {
    div().w(px(1.)).h(px(16.)).mx(px(2.)).bg(theme.border)
}

impl CanvasView {
    pub(super) fn taskbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.global::<Theme>();
        let middle = self.area.origin + point(self.area.size.width / 2., self.area.size.height / 2.);
        let tools = pill(&theme)
            .child(button("project", "About Commonplace", &theme).child(controls::icon("mark", 16., theme.heading)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.toggle_menu(Menu::Project, window, cx))))
            .child(gap(&theme))
            .child(self.new_button(cx))
            .child(gap(&theme));
        let tools = if self.reader.is_shown {
            tools
                .child(button("smaller", "Decrease text size", &theme).child("A−").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.change_text_size(-0.1, window, cx))))
                .child(button("larger", "Increase text size", &theme).child("A+").on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.change_text_size(0.1, window, cx))))
        } else {
            let zoom = format!("{:.0}%", self.camera.scale * 100.);
            tools
                .child(button("zoom-out", "Zoom out", &theme).child(icon("zoom-out", &theme)).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.zoom(middle, 0.87, cx))))
                .child(button("zoom", "Zoom to 100%", &theme).w(px(44.)).child(zoom).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.zoom(middle, 1. / canvas_view.camera.scale, cx))))
                .child(button("zoom-in", "Zoom in", &theme).child(icon("zoom-in", &theme)).on_click(cx.listener(move |canvas_view, _, _, cx| canvas_view.zoom(middle, 1.15, cx))))
                .child(button("tidy", "Tidy up layout · ⇧⌘T", &theme).child(icon("tidy", &theme)).on_click(cx.listener(|canvas_view, event: &gpui::ClickEvent, _, cx| canvas_view.tidy(event.is_keyboard(), cx))))
        };
        let back = self.reader.is_shown.then(|| {
            pill(&theme).child(button("back", "Back to canvas view · Esc", &theme).px(px(4.)).child(icon("contract", &theme)).child("Back to canvas view").on_click(cx.listener(|canvas_view, event: &gpui::ClickEvent, window, cx| {
                canvas_view.close_reader(window, cx);
                // The keyboard goes on from the card of the document.
                if let Some(card) = canvas_view.index_of(&canvas_view.current).filter(|_| event.is_keyboard()) {
                    canvas_view.reach(card, window, cx);
                }
            })))
        });
        let share = self.canvas.is_some().then(|| button("share", "Share", &theme).child(icon("share", &theme)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.toggle_menu(Menu::Share, window, cx))));
        let session = pill(&theme)
            .children(self.review_button(cx))
            .children(self.agent_usage(cx))
            .children(self.reach_button(cx))
            .children(share)
            .child(button("theme", "Toggle theme", &theme).child(icon("theme", &theme)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.toggle_theme(window, cx))))
            .child(button("settings", "Settings", &theme).child(icon("settings", &theme)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.toggle_settings(window, cx))));
        let bar = div()
            .absolute()
            .top(px(14.))
            .left(px(14.))
            .right(px(14.))
            .flex()
            .justify_between()
            .font_family(".SystemUIFont")
            .text_size(px(12.))
            .font_weight(MEDIUM)
            .text_color(theme.dim)
            .child(tools)
            .child(self.pdf_bar_room(cx))
            .child(div().flex().gap(px(8.)).children(back).child(session).children(self.done_button(cx)));
        // A click gives the keyboard to the button, and the keys go on working from there.
        self.with_keys(bar, "Stop", cx).into_any_element()
    }

    /// Changes the size of the current document's text, on its card too.
    fn change_text_size(&mut self, by: f64, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.index_of(&self.current) {
            self.set_text_size(card, self.cards[card].text_scale + by, cx);
        }
    }

    pub(super) fn set_text_size(&mut self, card: usize, size: f64, cx: &mut Context<Self>) {
        let size = (size.clamp(0.7, 2.4) * 100.).round() / 100.;
        if self.cards[card].pin.is_some() && !self.reader.is_shown {
            return self.set_window_text_size(card, size, cx);
        }
        let id = self.cards[card].id.clone();
        let Some(canvas) = &mut self.canvas else { return };
        canvas.update(&id, Update { font_scale: Some(size), ..Default::default() });
        self.cards[card].text_scale = size;
        self.lay_out_soon(&id, cx);
        self.save_soon(false, cx);
        cx.notify();
    }
}
