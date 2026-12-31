//! Shows the changes that agents suggest, one after the other, and does what the person decides.

use super::{CanvasView, taskbar::button, versions::Scope};
use crate::{
    book::{ids, proposals::Step, tools::{Refusal, clean_id}},
    composer::{self, Composer, Pictures, Purpose},
    controls,
    text::remote::names,
    theme::{MEDIUM, Theme},
};
use gpui::{AnyElement, AppContext, Context, Entity, Focusable, FontWeight, Subscription, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px};
use serde_json::Value;
use std::path::PathBuf;

const WIDTH: f32 = 420.;

/// The suggested change that the person sees.
struct Shown {
    canvas: String,
    operation: String,
    by: String,
    steps: Result<Vec<Step>, Refusal>,
    /// Whether it brings a branch back into a card, so that the branch can collapse.
    can_collapse: bool,
}

#[derive(Default)]
pub(super) struct Review {
    shown: Option<Shown>,
    /// The words of a finding while the person changes them.
    field: Option<(Entity<Composer>, Subscription)>,
    /// The change that the field belongs to.
    field_of: Option<String>,
    /// The person has put the panel away. A button brings it back.
    is_closed: bool,
}

impl CanvasView {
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

    /// Prepares what the panel shows. That compares two canvases, so it happens once for each change and not in each frame.
    pub(super) fn prepare_review(&mut self) {
        let first = self.canvas.as_ref().and_then(|canvas| canvas.proposals().first().map(|(operation, proposal)| (canvas, operation, proposal)));
        let Some((canvas, operation, proposal)) = first else {
            (self.review.shown, self.review.field) = (None, None);
            return;
        };
        if self.review.shown.as_ref().is_none_or(|shown| shown.canvas != canvas.id || shown.operation != *operation) {
            // An open field belongs to the change that was shown before, unless that one is only shown anew.
            if self.review.field_of.as_ref() != Some(operation) {
                self.review.field = None;
            }
            self.review.shown = Some(Shown { canvas: canvas.id.clone(), operation: operation.clone(), by: proposal.by.clone(), steps: canvas.preview(operation), can_collapse: !canvas.compacted(operation).is_empty() });
        }
    }

    /// Opens the words of a suggested finding. Every letter counts at once, so nothing is lost when the panel goes away.
    pub(super) fn edit_finding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(operation) = self.review.shown.as_ref().map(|shown| shown.operation.clone()) else { return };
        let Some(words) = self.canvas.as_ref().and_then(|canvas| canvas.proposed_finding(&operation)) else { return };
        let field = cx.new(|cx| Composer::with_words(&words, 8, Purpose::Note { can_ask: false }, Pictures::Ignored, window, cx));
        let own = operation.clone();
        let events = cx.subscribe_in(&field, window, move |canvas_view, field, event, window, cx| {
            let words = field.read(cx).draft(cx);
            if let Some(canvas) = &mut canvas_view.canvas {
                canvas.edit_proposed_finding(&own, &words);
                canvas_view.save_soon(false, cx);
            }
            if matches!(event, composer::Event::Note { .. } | composer::Event::Close) {
                (canvas_view.review.field, canvas_view.review.shown) = (None, None);
                window.focus(&canvas_view.focus, cx);
            }
            cx.notify();
        });
        window.focus(&field.focus_handle(cx), cx);
        (self.review.field, self.review.field_of) = (Some((field, events)), Some(operation));
        cx.notify();
    }

    /// Does what the agent suggested, and lets the person take it back.
    pub(super) fn apply_proposal(&mut self, collapses: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(operation) = self.review.shown.take().map(|shown| shown.operation) else { return };
        // A branch that comes back later would not know what happened.
        self.drop_toast(true);
        self.finish_removal(cx);
        self.note_live();
        let Some(canvas) = &mut self.canvas else { return };
        if let Some(action) = canvas.take_for_app(&operation, &ids::now()) {
            self.save_soon(false, cx);
            return self.do_for_agent(&action, window, cx);
        }
        let done = if collapses { canvas.approve_and_collapse(&operation, &ids::now()) } else { canvas.approve(&operation, &ids::now()) };
        match done {
            Ok(changed) => {
                let gone: Vec<String> = changed.iter().filter(|id| self.canvas.as_ref().is_some_and(|canvas| canvas.document(id).is_none())).cloned().collect();
                self.tell_agent_removed(&gone, cx);
                self.tell_agent_changed(&changed, cx);
                self.show_changed(&changed, &operation, cx);
            }
            Err(refusal) => self.show_toast(refusal.message, cx),
        }
        self.save_soon(false, cx);
        cx.notify();
    }

    /// Does what the person agreed to, the same way as if the person had done it here.
    fn do_for_agent(&mut self, action: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let text = |name: &str| action[name].as_str().map(str::trim);
        let id = text("id").or(text("parent")).map(clean_id).unwrap_or_default();
        let (op, card) = (text("op").unwrap_or_default(), self.index_of(&id));
        match (op, card) {
            ("ask", Some(parent)) => {
                // Without a place, the words are looked for before the question goes out.
                let selection = text("quote").filter(|quote| !quote.is_empty()).map(|quote| (Value::Null, quote.to_string()));
                self.ask_with_anchor(parent, selection, text("question").unwrap_or_default(), None, window, cx);
            }
            ("rewrite", Some(_)) => {
                let scope = match text("scope").unwrap_or("one") {
                    "siblings" => Scope::Siblings,
                    "branch" => Scope::Branch,
                    "tree" => Scope::Tree,
                    _ => Scope::One,
                };
                self.rewrite(&id, scope, cx);
            }
            ("stop", Some(_)) => self.stop(&id, cx),
            ("retry", Some(_)) if self.can_try(&id) => if action["text_only"] == true { self.try_text_only(&id, cx) } else { self.try_once_more(&id, cx) },
            ("convert_note", Some(card)) if self.turn_into_question(card, text("question"), window, cx) => {}
            ("pdf", Some(card)) => if text("do") == Some("stop") { self.stop_transcription(card, cx) } else { self.start_transcription(card, cx) },
            ("allow_pictures", Some(card)) => self.load_pictures(card, cx),
            ("reload", _) => match self.canvas.as_ref().and_then(|canvas| self.store.file_of(&canvas.id)) {
                Some(path) => self.show_new_version(path, window, cx),
                None => self.show_toast("This canvas has no file yet.", cx),
            },
            ("save_as", _) => {
                let path = PathBuf::from(text("path").unwrap_or_default());
                // Nobody has seen what is in that file, so it stays.
                if !path.is_absolute() || path.exists() {
                    return self.show_toast(format!("{} is no new file, so the canvas was not saved there.", path.display()), cx);
                }
                self.save_canvas_to(path, window, cx).detach();
            }
            _ => self.show_toast("The app cannot do this with the document any more.", cx),
        }
    }

    /// The sites that a suggested change would load pictures from. The text can change while it waits, so this is about the text as it is shown now.
    pub(super) fn sites_to_load(&self, operation: &str) -> Option<String> {
        let action = &self.canvas.as_ref()?.proposals().get(operation)?.args["action"];
        let card = action["id"].as_str().filter(|_| action["op"] == "allow_pictures").and_then(|id| self.index_of(&clean_id(id)))?;
        Some(&self.cards[card].parsed.blocked_sites).filter(|sites| !sites.is_empty()).map(|sites| names(sites))
    }

    pub(super) fn discard_proposal(&mut self, cx: &mut Context<Self>) {
        let (Some(shown), Some(canvas)) = (self.review.shown.take(), &mut self.canvas) else { return };
        canvas.discard(&shown.operation, &ids::now());
        self.save_soon(false, cx);
        cx.notify();
    }

    /// The button that says how many changes wait. It shows the panel and puts it away.
    pub(super) fn review_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = *cx.global::<Theme>();
        let count = self.canvas.as_ref()?.proposals().len();
        let words = if count == 1 { "1 change to review".to_string() } else { format!("{count} changes to review") };
        let button = button("review", words.clone(), &theme).px(px(6.)).text_color(theme.accent).font_weight(FontWeight::SEMIBOLD).child(words);
        (count > 0).then(|| button.on_click(cx.listener(|canvas_view, _, _, cx| canvas_view.toggle_review(cx))).into_any_element())
    }

    pub(super) fn review_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.review.shown.as_ref().filter(|_| !self.review.is_closed)?;
        let theme = *cx.global::<Theme>();
        let field = self.review.field.as_ref().map(|(field, _)| field.clone());
        let step = |(at, step): (usize, &Step)| {
            let part = |text: &str| div().rounded(px(6.)).px(px(8.)).py(px(6.)).whitespace_normal().child(text.to_string());
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(div().font_weight(MEDIUM).text_color(theme.heading).child(step.title.clone()))
                .when(!step.before.is_empty(), |view| view.child(part(&step.before).bg(theme.code).text_color(theme.dim).line_through()))
                // The words of a finding come first.
                .children(field.clone().filter(|_| at == 0))
                .when(!step.after.is_empty() && !(at == 0 && field.is_some()), |view| view.child(part(&step.after).bg(theme.highlight).text_color(theme.text)))
        };
        let sites = self.sites_to_load(&shown.operation).map(|sites| div().rounded(px(6.)).px(px(8.)).py(px(6.)).bg(theme.highlight).child(format!("From {sites}")));
        let steps: Vec<_> = match &shown.steps {
            Ok(steps) => steps.iter().enumerate().map(step).collect(),
            Err(refusal) => vec![div().child(format!("This change no longer applies. {}", refusal.message))],
        };
        let close = button("close-review", "Decide later", &theme).child(controls::icon("close", 16., theme.dim)).on_click(cx.listener(|canvas_view, _, _, cx| canvas_view.toggle_review(cx)));
        let title = div().flex().items_center().justify_between().child(div().font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child(format!("{} suggests a change", shown.by))).child(close);
        let discard = controls::quiet("discard-change", "Discard", &theme).on_click(cx.listener(|canvas_view, _, _, cx| canvas_view.discard_proposal(cx)));
        let apply = shown.steps.is_ok().then(|| controls::primary("apply-change", "Apply", true, &theme).h(px(28.)).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.apply_proposal(false, window, cx))));
        let collapse = (shown.can_collapse && shown.steps.is_ok()).then(|| controls::quiet("apply-and-fold", "Apply and collapse the branch", &theme).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.apply_proposal(true, window, cx))));
        let can_edit = shown.steps.is_ok() && self.review.field.is_none() && self.canvas.as_ref().is_some_and(|canvas| canvas.proposed_finding(&shown.operation).is_some());
        let edit = can_edit.then(|| controls::quiet("edit-finding", "Edit", &theme).on_click(cx.listener(|canvas_view, _, window, cx| canvas_view.edit_finding(window, cx))));
        let panel = controls::popover(&theme)
            .id("review-panel")
            .debug_selector(|| "review-panel".into())
            .role(gpui::Role::Group)
            .aria_label("Suggested change")
            .flex()
            .flex_col()
            .gap(px(10.))
            .w(px(WIDTH))
            .max_h(self.area.size.height - px(100.))
            .p(px(14.))
            .text_size(px(13.))
            .line_height(px(18.))
            .child(title)
            .child(div().id("review-steps").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().gap(px(10.)).children(steps).children(sites))
            .child(div().flex_none().flex().justify_end().gap(px(8.)).child(discard).children(edit).children(collapse).children(apply));
        Some(div().absolute().top(px(64.)).right(px(14.)).child(panel).into_any_element())
    }
}
