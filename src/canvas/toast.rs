//! A short message at the bottom of the window, with one thing that can be done about it.

use super::Canvas;
use crate::{controls, theme::Theme};
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, px};
use std::{rc::Rc, time::Duration};

type Action = Rc<dyn Fn(&mut Canvas, &mut Window, &mut Context<Canvas>)>;

pub(super) struct Toast {
    message: SharedString,
    action: Option<(SharedString, Action)>,
    lasts: Duration,
    /// Ends the toast. It waits while the pointer is on it.
    _end: Option<Task<()>>,
}

impl Canvas {
    pub(super) fn show_toast(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.set_toast(message.into(), None, Duration::from_secs(4), cx);
    }

    /// Shows a message with a button, such as Undo, for ten seconds.
    pub(super) fn show_toast_with(&mut self, message: impl Into<SharedString>, label: impl Into<SharedString>, action: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>) + 'static, cx: &mut Context<Self>) {
        self.set_toast(message.into(), Some((label.into(), Rc::new(action))), Duration::from_secs(10), cx);
    }

    fn set_toast(&mut self, message: SharedString, action: Option<(SharedString, Action)>, lasts: Duration, cx: &mut Context<Self>) {
        self.toast = Some(Toast { message, action, lasts, _end: Some(end_after(lasts, cx)) });
        cx.notify();
    }

    pub(super) fn toast(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let theme = *cx.global::<Theme>();
        let body = div()
            .id("toast")
            .role(gpui::Role::Status)
            .aria_label(toast.message.clone())
            .occlude()
            .flex()
            .items_center()
            .gap(px(12.))
            .max_w(px(620.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.heading)
            .text_color(theme.card)
            .px(px(13.))
            .py(px(9.))
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .on_hover(cx.listener(|canvas, is_over: &bool, _, cx| {
                if let Some(toast) = &mut canvas.toast {
                    toast._end = (!is_over).then(|| end_after(toast.lasts, cx));
                }
            }))
            .child(div().min_w_0().child(toast.message.clone()))
            .children(toast.action.clone().map(|(label, action)| {
                controls::press("toast-action", label.clone(), &theme)
                    .flex_none()
                    .h(px(28.))
                    .px(px(9.))
                    .rounded(px(6.))
                    .bg(theme.accent)
                    .text_color(theme.on_accent)
                    .font_weight(FontWeight::BOLD)
                    .child(label)
                    .on_click(cx.listener(move |canvas, _, window, cx| {
                        canvas.toast = None;
                        action(canvas, window, cx);
                        cx.notify();
                    }))
            }));
        let place = div().w_full().flex().justify_center().px(px(12.)).child(body);
        Some(div().absolute().left_0().right_0().bottom(px(18.)).child(controls::enter("toast-in", place, px(18.), cx)).into_any_element())
    }
}

fn end_after(time: Duration, cx: &mut Context<Canvas>) -> Task<()> {
    cx.spawn(async move |canvas, cx| {
        cx.background_executor().timer(time).await;
        let _ = canvas.update(cx, |canvas, cx| {
            canvas.toast = None;
            cx.notify();
        });
    })
}
