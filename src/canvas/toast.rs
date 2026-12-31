//! A short message at the bottom of the window, with one thing that can be done about it.

use super::CanvasView;
use crate::{controls, theme::Theme};
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, Task, Window, div, px};
use std::{rc::Rc, time::Duration};

pub(super) type Action = Rc<dyn Fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>)>;

pub(super) struct Toast {
    message: SharedString,
    action: Option<(SharedString, Action)>,
    lasts: Duration,
    /// Runs when nobody took the action.
    on_end: Option<fn(&mut CanvasView, &mut Context<CanvasView>)>,
    /// Ends the toast. It waits while the pointer is on it.
    _end: Option<Task<()>>,
}

#[cfg(test)]
impl Toast {
    pub fn says(&self, message: &str) -> bool {
        self.message == message
    }

    pub fn starts_with(&self, words: &str) -> bool {
        self.message.starts_with(words)
    }
}

impl CanvasView {
    pub(super) fn show_toast(&mut self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.add_toast(message.into(), None, Duration::from_secs(4), None, cx);
    }

    /// Shows a message with a button, such as Retry, for ten seconds.
    pub(super) fn show_toast_with(&mut self, message: impl Into<SharedString>, label: impl Into<SharedString>, action: impl Fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>) + 'static, cx: &mut Context<Self>) {
        self.add_toast(message.into(), Some((label.into(), Rc::new(action))), Duration::from_secs(10), None, cx);
    }

    /// Shows a message with a button. `on_end` runs when it goes away without a press of the button.
    pub(super) fn show_toast_until(&mut self, message: &'static str, label: &'static str, lasts: Duration, action: fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>), on_end: fn(&mut CanvasView, &mut Context<CanvasView>), cx: &mut Context<Self>) {
        self.add_toast(message.into(), Some((label.into(), Rc::new(action))), lasts, Some(on_end), cx);
    }

    /// A message without a button does not take away one that has a button, and the other way round.
    fn add_toast(&mut self, message: SharedString, action: Option<(SharedString, Action)>, lasts: Duration, on_end: Option<fn(&mut CanvasView, &mut Context<CanvasView>)>, cx: &mut Context<Self>) {
        let has_action = action.is_some();
        self.end_toast(has_action, cx);
        self.toasts.push(Toast { message, action, lasts, on_end, _end: Some(end_after(has_action, lasts, cx)) });
        cx.notify();
    }

    fn end_toast(&mut self, has_action: bool, cx: &mut Context<Self>) {
        let old: Vec<Toast> = self.toasts.extract_if(.., |toast| toast.action.is_some() == has_action).collect();
        old.into_iter().filter_map(|toast| toast.on_end).for_each(|on_end| on_end(self, cx));
    }

    /// Presses the button of the message, as a test cannot find it on the screen.
    #[cfg(test)]
    pub(super) fn press_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let action = self.toasts.iter().find_map(|toast| toast.action.clone()).expect("a message with a button").1;
        self.drop_toast(true);
        action(self, window, cx);
    }

    /// Takes away the message of a removal, which ends in another way.
    pub(super) fn drop_removal_toast(&mut self) {
        self.toasts.retain(|toast| toast.on_end.is_none());
    }

    pub(super) fn drop_toast(&mut self, has_action: bool) {
        self.toasts.retain(|toast| toast.action.is_some() != has_action);
    }

    pub(super) fn toasts(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toasts: Vec<AnyElement> = self.toasts.iter().map(|toast| self.toast(toast, cx)).collect();
        (!toasts.is_empty()).then(|| div().absolute().left_0().right_0().bottom(px(18.)).flex().flex_col().gap(px(8.)).children(toasts).into_any_element())
    }

    fn toast(&self, toast: &Toast, cx: &mut Context<Self>) -> AnyElement {
        let has_action = toast.action.is_some();
        let theme = *cx.global::<Theme>();
        let body = div()
            .id(("toast", has_action as usize))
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
            .on_hover(cx.listener(move |canvas_view, is_over: &bool, _, cx| {
                if let Some(toast) = canvas_view.toasts.iter_mut().find(|toast| toast.action.is_some() == has_action) {
                    toast._end = (!is_over).then(|| end_after(has_action, toast.lasts, cx));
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
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label)
                    .on_click(cx.listener(move |canvas_view, _, window, cx| {
                        canvas_view.drop_toast(true);
                        action(canvas_view, window, cx);
                        cx.notify();
                    }))
            }));
        let place = div().w_full().flex().justify_center().px(px(12.)).child(body);
        controls::enter(if has_action { "offer-in" } else { "toast-in" }, place, px(18.), cx)
    }
}

fn end_after(has_action: bool, time: Duration, cx: &mut Context<CanvasView>) -> Task<()> {
    cx.spawn(async move |canvas_view, cx| {
        cx.background_executor().timer(time).await;
        let _ = canvas_view.update(cx, |canvas_view, cx| {
            canvas_view.end_toast(has_action, cx);
            cx.notify();
        });
    })
}
