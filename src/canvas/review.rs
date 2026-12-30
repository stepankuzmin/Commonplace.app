//! Shows the changes that agents suggest, one after the other, and does what the person decides.

use super::{Canvas, taskbar::button};
use crate::{
    book::{ids, proposals::Step, tools::Refusal},
    controls,
    theme::Theme,
};
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px};

const WIDTH: f32 = 420.;

/// The suggested change that the person sees.
struct Shown {
    book: String,
    operation: String,
    by: String,
    steps: Result<Vec<Step>, Refusal>,
    /// Whether it brings a branch back into a card, so that the branch can fold.
    can_fold: bool,
}

#[derive(Default)]
pub(super) struct Review {
    shown: Option<Shown>,
    /// The person has put the panel away. A button brings it back.
    is_closed: bool,
}

impl Canvas {
    /// Shows a change that an agent has just suggested.
    pub(super) fn open_review(&mut self, cx: &mut Context<Self>) {
        self.review.is_closed = false;
        cx.notify();
    }

    fn toggle_review(&mut self, cx: &mut Context<Self>) {
        self.review.is_closed = !self.review.is_closed;
        // The cards may have changed while nobody looked.
        self.review.shown = None;
        cx.notify();
    }

    /// Prepares what the panel shows. That compares two books, so it happens once for each change and not in each frame.
    pub(super) fn prepare_review(&mut self) {
        let first = self.book.as_ref().and_then(|book| book.proposals().first().map(|(operation, proposal)| (book, operation, proposal)));
        let Some((book, operation, proposal)) = first else {
            self.review.shown = None;
            return;
        };
        if self.review.shown.as_ref().is_none_or(|shown| shown.book != book.id || shown.operation != *operation) {
            self.review.shown = Some(Shown { book: book.id.clone(), operation: operation.clone(), by: proposal.by.clone(), steps: book.preview(operation), can_fold: !book.compacted(operation).is_empty() });
        }
    }

    /// Does what the agent suggested, and lets the person take it back.
    pub(super) fn apply_proposal(&mut self, folds: bool, cx: &mut Context<Self>) {
        let Some(operation) = self.review.shown.take().map(|shown| shown.operation) else { return };
        // A branch that comes back later would not know what happened.
        self.drop_toast(true);
        self.finish_removal(cx);
        self.note_live();
        let Some(book) = &mut self.book else { return };
        let done = if folds { book.approve_and_fold(&operation, &ids::now()) } else { book.approve(&operation, &ids::now()) };
        match done {
            Ok(changed) => {
                let gone: Vec<String> = changed.iter().filter(|id| self.book.as_ref().is_some_and(|book| book.node(id).is_none())).cloned().collect();
                self.tell_agent_removed(&gone, cx);
                self.tell_agent_changed(&changed, cx);
                self.show_changed(&changed, &operation, cx);
            }
            Err(refusal) => self.show_toast(refusal.message, cx),
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    pub(super) fn discard_proposal(&mut self, cx: &mut Context<Self>) {
        let (Some(shown), Some(book)) = (self.review.shown.take(), &mut self.book) else { return };
        book.discard(&shown.operation, &ids::now());
        self.save_soon(false, cx);
        cx.notify();
    }

    /// The button that says how many changes wait. It shows the panel and puts it away.
    pub(super) fn review_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = *cx.global::<Theme>();
        let count = self.book.as_ref()?.proposals().len();
        let words = if count == 1 { "1 change to review".to_string() } else { format!("{count} changes to review") };
        let button = button("review", words.clone(), &theme).px(px(6.)).text_color(theme.accent).font_weight(FontWeight::SEMIBOLD).child(words);
        (count > 0).then(|| button.on_click(cx.listener(|canvas, _, _, cx| canvas.toggle_review(cx))).into_any_element())
    }

    pub(super) fn review_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.review.shown.as_ref().filter(|_| !self.review.is_closed)?;
        let theme = *cx.global::<Theme>();
        let step = |step: &Step| {
            let part = |text: &str| div().rounded(px(6.)).px(px(8.)).py(px(6.)).whitespace_normal().child(text.to_string());
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().font_weight(FontWeight::MEDIUM).text_color(theme.heading).child(step.title.clone()))
                .when(!step.before.is_empty(), |view| view.child(part(&step.before).bg(theme.code).text_color(theme.dim).line_through()))
                .when(!step.after.is_empty(), |view| view.child(part(&step.after).bg(theme.highlight).text_color(theme.text)))
        };
        let steps: Vec<_> = match &shown.steps {
            Ok(steps) => steps.iter().map(step).collect(),
            Err(refusal) => vec![div().child(format!("This change cannot happen any more. {}", refusal.message))],
        };
        let close = button("close-review", "Decide later", &theme).child("×").on_click(cx.listener(|canvas, _, _, cx| canvas.toggle_review(cx)));
        let title = div().flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(format!("{} suggests a change", shown.by))).child(close);
        let discard = controls::quiet("discard-change", "Discard", &theme).on_click(cx.listener(|canvas, _, _, cx| canvas.discard_proposal(cx)));
        let apply = shown.steps.is_ok().then(|| controls::primary("apply-change", "Apply", true, &theme).h(px(28.)).on_click(cx.listener(|canvas, _, _, cx| canvas.apply_proposal(false, cx))));
        let fold = (shown.can_fold && shown.steps.is_ok()).then(|| controls::quiet("apply-and-fold", "Apply and fold the branch", &theme).on_click(cx.listener(|canvas, _, _, cx| canvas.apply_proposal(true, cx))));
        let panel = controls::popover(&theme)
            .id("review-panel")
            .role(gpui::Role::Group)
            .aria_label("Suggested change")
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(WIDTH))
            .max_h(self.area.size.height - px(100.))
            .p(px(14.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .child(title)
            .child(div().id("review-steps").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(10.)).children(steps))
            .child(div().flex_none().flex().justify_end().gap(px(8.)).child(discard).children(fold).children(apply));
        Some(div().absolute().top(px(64.)).right(px(14.)).child(panel).into_any_element())
    }
}
