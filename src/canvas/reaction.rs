//! What a person sees at a passage they reacted to: the sign, and a button that takes it away.

use super::CanvasView;
use crate::{controls, theme::Theme};
use gpui::{Anchor, AnyElement, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Task, anchored, div, px};
use std::time::Duration;

/// It stays this long after the pointer has left, so that the pointer can reach the button.
const GRACE: Duration = Duration::from_millis(180);

pub(super) struct ReactionTip {
    reaction: String,
    is_over: bool,
    leaving: Option<Task<()>>,
}

impl CanvasView {
    /// Shows the reaction under the pointer. Without one, what is shown goes away soon.
    pub(super) fn point_at_reaction(&mut self, reaction: Option<usize>, cx: &mut Context<Self>) {
        match reaction.map(|card| self.cards[card].id.clone()) {
            Some(id) => match &mut self.reaction_tip {
                Some(tip) if tip.reaction == id => tip.leaving = None,
                tip => *tip = Some(ReactionTip { reaction: id, is_over: false, leaving: None }),
            },
            None => self.leave_reaction(cx),
        }
        cx.notify();
    }

    fn leave_reaction(&mut self, cx: &mut Context<Self>) {
        let Some(tip) = self.reaction_tip.as_mut().filter(|tip| !tip.is_over) else { return };
        tip.leaving = Some(cx.spawn(async move |canvas_view, cx| {
            cx.background_executor().timer(GRACE).await;
            let _ = canvas_view.update(cx, |canvas_view, cx| {
                canvas_view.reaction_tip = None;
                cx.notify();
            });
        }));
    }

    pub(super) fn reaction_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let tip = self.reaction_tip.as_ref()?;
        let card = self.index_of(&tip.reaction)?;
        let place = self.place_of_note(card, false)?;
        let theme = *cx.global::<Theme>();
        let remove = controls::press("remove-reaction", "Remove reaction", &theme).justify_center().size(px(22.)).rounded(px(6.)).child(controls::icon("close", 10., theme.dim));
        let panel = div()
            .id("reaction")
            .occlude()
            .on_hover(cx.listener(|canvas_view, is_over: &bool, _, cx| {
                if let Some(tip) = &mut canvas_view.reaction_tip {
                    (tip.is_over, tip.leaving) = (*is_over, None);
                }
                if !is_over && canvas_view.pointed.is_none() {
                    canvas_view.leave_reaction(cx);
                }
            }))
            .py(px(5.))
            .child(
                controls::popover(&theme)
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .h(px(26.))
                    .pl(px(7.))
                    .pr(px(3.))
                    .text_size(px(12.))
                    .child(self.cards[card].parsed.text.clone())
                    .child(remove.on_click(cx.listener(move |canvas_view, _, window, cx| {
                        canvas_view.reaction_tip = None;
                        canvas_view.remove_branch(card, window, cx);
                    }))),
            );
        // Above the first line, or below it when there is no room.
        let area = self.parents[card].map(|parent| self.text_view(parent).clip)?;
        let is_below = place.top() - px(36.) < area.top();
        let (corner, own) = if is_below { (Anchor::BottomLeft, Anchor::TopLeft) } else { (Anchor::TopLeft, Anchor::BottomLeft) };
        Some(anchored().attach(place, corner).anchor(own).snap_to_window_with_margin(px(12.)).child(panel).into_any_element())
    }
}
