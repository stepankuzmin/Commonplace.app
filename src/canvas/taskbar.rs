//! The buttons at the top of the window.

use super::Canvas;
use crate::{hole::Update, theme::Theme};
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, point, px, svg};

pub(super) fn pill(theme: &Theme) -> gpui::Div {
    div().flex().items_center().gap(px(6.)).bg(theme.bar).border_1().border_color(theme.border).rounded(px(10.)).py(px(7.)).px(px(10.)).shadow_md().occlude()
}

pub(super) fn button(id: &'static str, label: &'static str, theme: &Theme) -> gpui::Stateful<gpui::Div> {
    let (hover, bold) = (theme.text.opacity(0.08), theme.heading);
    div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(label)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(24.))
        .min_w(px(24.))
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |style| style.bg(hover).text_color(bold))
}

pub(super) fn icon(name: &'static str, theme: &Theme) -> impl IntoElement {
    svg().path(name).size(px(16.)).text_color(theme.dim)
}

impl Canvas {
    pub(super) fn taskbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = *cx.global::<Theme>();
        let middle = self.area.origin + point(self.area.size.width / 2., self.area.size.height / 2.);
        let bar = div().child(self.library_buttons(cx)).absolute().top(px(14.)).left(px(14.)).right(px(14.)).flex().justify_between().font_family(".SystemUIFont").text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(theme.dim);
        let settings = button("settings", "Settings", &theme).child(icon("settings", &theme)).on_click(cx.listener(|canvas, _, window, cx| canvas.open_settings(window, cx)));
        if self.reader.is_shown {
            let sizes = pill(&theme).child(settings)
                .child(button("smaller", "Decrease text size", &theme).child("A−").on_click(cx.listener(|canvas, _, window, cx| canvas.change_text_size(-0.1, window, cx))))
                .child(button("larger", "Increase text size", &theme).child("A+").on_click(cx.listener(|canvas, _, window, cx| canvas.change_text_size(0.1, window, cx))));
            let back = pill(&theme).child(button("back", "Back to canvas", &theme).px(px(4.)).child(icon("contract", &theme)).child("Back to canvas").on_click(cx.listener(|canvas, _, window, cx| canvas.close_reader(window, cx))));
            return bar.child(sizes).child(back).into_any_element();
        }
        let zoom = format!("{:.0}%", self.camera.scale * 100.);
        let zooms = pill(&theme).child(settings)
            .child(button("tidy", "Tidy up layout · T", &theme).child(icon("tidy", &theme)).on_click(cx.listener(|canvas, event: &gpui::ClickEvent, _, cx| canvas.tidy(event.is_keyboard(), cx))))
            .child(button("zoom-out", "Zoom out", &theme).child(icon("zoom-out", &theme)).on_click(cx.listener(move |canvas, _, _, cx| canvas.zoom(middle, 0.87, cx))))
            .child(button("zoom", "Zoom to 100%", &theme).w(px(44.)).child(zoom).on_click(cx.listener(move |canvas, _, _, cx| canvas.zoom(middle, 1. / canvas.camera.scale, cx))))
            .child(button("zoom-in", "Zoom in", &theme).child(icon("zoom-in", &theme)).on_click(cx.listener(move |canvas, _, _, cx| canvas.zoom(middle, 1.15, cx))));
        bar.child(zooms).into_any_element()
    }

    /// Changes the size of the current document's text, on its card too.
    fn change_text_size(&mut self, by: f64, _: &mut Window, cx: &mut Context<Self>) {
        let id = self.current.clone();
        let (Some(index), Some(hole)) = (self.index_of(&id), &mut self.hole) else { return };
        let size = ((self.cards[index].text_scale + by).clamp(0.7, 2.4) * 100.).round() / 100.;
        hole.update(&id, Update { font_scale: Some(size), ..Default::default() });
        self.cards[index].text_scale = size;
        self.lay_out_soon(&id, cx);
        self.save_soon(false, cx);
        cx.notify();
    }
}
