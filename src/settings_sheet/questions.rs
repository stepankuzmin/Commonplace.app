//! The quick questions, edited where they stand: in copies of the two fields in which a person asks.

use super::Sheet;
use crate::{
    controls::{self, key_hint, press, quiet},
    book::LENSES,
    settings::questions::{Question, Questions, THUMBS},
    theme::Theme,
};
use gpui::{AppContext, Context, Div, Entity, Focusable, FontWeight, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, px};
use gpui_base::input::{InputEvent, InputState, TextareaState};

pub(super) struct Editor {
    is_selection: bool,
    key: &'static str,
    pub label: Entity<InputState>,
    instruction: Entity<TextareaState>,
    _events: [Subscription; 2],
}

fn thumb_name(key: &str) -> &'static str {
    if key == "up" { "Thumbs up" } else { "Thumbs down" }
}

impl Sheet {
    pub(super) fn change_questions(&mut self, edit: impl FnOnce(&mut Questions), cx: &mut Context<Self>) {
        let mut questions = cx.global::<Questions>().clone();
        edit(&mut questions);
        let result = questions.save(&self.store);
        cx.set_global(questions);
        self.keep(result, cx);
    }

    pub(super) fn open_editor(&mut self, is_selection: bool, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        // A second click on the same button closes its editor.
        if self.editor.as_ref().is_some_and(|editor| (editor.is_selection, editor.key) == (is_selection, key)) {
            return self.close_editor(window, cx);
        }
        let Some(question) = cx.global::<Questions>().find(is_selection, key).cloned() else { return };
        let label = cx.new(|cx| InputState::new(window, cx).default_value(question.label.clone()));
        let instruction = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 6).default_value(question.instruction.clone()));
        let events = [
            cx.subscribe_in(&label, window, |sheet, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => sheet.close_editor(window, cx),
                event => sheet.edited(event, window, cx),
            }),
            cx.subscribe_in(&instruction, window, |sheet, _, event, window, cx| sheet.edited(event, window, cx)),
        ];
        if question.reaction() {
            window.focus(&instruction.focus_handle(cx), cx);
        } else {
            window.focus(&label.focus_handle(cx), cx);
        }
        self.editor = Some(Editor { is_selection, key, label, instruction, _events: events });
        cx.notify();
    }

    /// Every letter is kept at once. A field that was left empty shows again what is kept.
    fn edited(&mut self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor { is_selection, key, label, instruction, .. }) = &self.editor else { return };
        let (is_selection, key, label, instruction) = (*is_selection, *key, label.clone(), instruction.clone());
        match event {
            InputEvent::Change => {
                let (label, instruction) = (label.read(cx).value(), instruction.read(cx).value());
                self.change_questions(|questions| questions.edit(is_selection, key, &label, &instruction), cx);
            }
            InputEvent::Blur => {
                let Some(kept) = cx.global::<Questions>().find(is_selection, key).cloned() else { return };
                if label.read(cx).value() != kept.label {
                    label.update(cx, |field, cx| field.set_value(kept.label, window, cx));
                }
                if instruction.read(cx).value() != kept.instruction {
                    instruction.update(cx, |field, cx| field.set_value(kept.instruction, window, cx));
                }
            }
            _ => {}
        }
    }

    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.take().is_some() {
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn add_question(&mut self, is_selection: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.change_questions(|questions| questions.edit(is_selection, "custom", "New question", "Ask a focused question about this."), cx);
        self.editor = None;
        self.open_editor(is_selection, "custom", window, cx);
        if let Some(editor) = &self.editor {
            editor.label.update(cx, |field, cx| field.select_all(window, cx));
        }
    }

    fn reset_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else { return };
        let (is_selection, key, label, instruction) = (editor.is_selection, editor.key, editor.label.clone(), editor.instruction.clone());
        let Some(default) = Question::built_in(key) else { return };
        self.change_questions(|questions| questions.edit(is_selection, key, &default.label, &default.instruction), cx);
        label.update(cx, |field, cx| field.set_value(default.label, window, cx));
        instruction.update(cx, |field, cx| field.set_value(default.instruction, window, cx));
    }

    fn editor_fields(&self, editor: &Editor, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let (is_selection, key) = (editor.is_selection, editor.key);
        let kept = cx.global::<Questions>().find(is_selection, key).cloned();
        let is_reaction = kept.as_ref().is_some_and(Question::reaction);
        let default = Question::built_in(key).filter(|default| kept.is_some_and(|kept| (kept.label, kept.instruction) != (default.label.clone(), default.instruction.clone())));
        let line = |name: &'static str, field: Div| {
            div().flex().items_start().gap(px(10.)).child(div().w(px(62.)).flex_none().pt(px(7.)).text_size(px(12.)).text_color(theme.dim).child(name)).child(field.flex_1().text_size(px(12.)))
        };
        let warn = theme.warn;
        let remove = (!is_reaction).then(|| {
            let button = press("remove-question", "Remove", theme).h(px(28.)).px(px(8.)).rounded(px(6.)).text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(theme.dim);
            button.hover(move |style| style.bg(warn.opacity(0.1)).text_color(warn)).child("Remove").on_click(cx.listener(move |sheet, _, window, cx| {
                sheet.close_editor(window, cx);
                sheet.change_questions(|questions| questions.remove(is_selection, key, true), cx);
            }))
        });
        let reset = default.map(|_| quiet("reset-question", "Reset to default", theme).on_click(cx.listener(|sheet, _, window, cx| sheet.reset_question(window, cx))));
        let done = quiet("done-question", "Done", theme).text_color(theme.heading).on_click(cx.listener(|sheet, _, window, cx| sheet.close_editor(window, cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(12.))
            .pb(px(10.))
            .border_t_1()
            .border_color(theme.border)
            .when(!is_reaction, |fields| fields.child(line("Label", controls::field(&editor.label, theme, window, cx))))
            .child(line("Instruction", controls::text_area(&editor.instruction, theme, window, cx)))
            .child(div().flex().items_center().gap(px(4.)).children(remove).children(reset).child(div().flex_1()).child(done))
    }

    /// One of the two places in which a person asks, with its questions as they look there.
    fn surface(&self, is_selection: bool, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let questions = cx.global::<Questions>().clone();
        let editor = self.editor.as_ref().filter(|editor| editor.is_selection == is_selection);
        let is_open = |key: &str| editor.is_some_and(|editor| editor.key == key);
        let side = usize::from(is_selection);
        let pill = |key: &'static str, label: String, instruction: String, hint: String, cx: &mut Context<Self>| {
            let (hover, bold) = (theme.highlight, theme.heading);
            press((key, side), label.clone(), theme)
                .aria_expanded(is_open(key))
                .debug_selector(|| format!("pill: {key}"))
                .max_w_full()
                .gap(px(5.))
                .px(px(9.))
                .py(px(5.))
                .rounded(px(8.))
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if is_open(key) { theme.heading } else { theme.dim })
                .when(is_open(key), |pill| pill.bg(theme.highlight_strong))
                .hover(move |style| style.bg(hover).text_color(bold))
                .tooltip(controls::tip(instruction))
                .on_click(cx.listener(move |sheet, _, window, cx| sheet.open_editor(is_selection, key, window, cx)))
                .child(div().min_w_0().truncate().child(label))
                .child(key_hint(hint, 1., theme))
        };
        let visible: Vec<Question> = questions.visible(is_selection).cloned().collect();
        let count = visible.len();
        let pills = visible.into_iter().enumerate().map(|(index, question)| pill(question.key, question.label, question.instruction, (index + 1).to_string(), cx)).collect::<Vec<_>>();
        let add = (count < 3).then(|| {
            let (hover, bold) = (theme.highlight, theme.heading);
            press(("add-question", side), "Add question", theme)
                .gap(px(5.))
                .px(px(9.))
                .py(px(5.))
                .rounded(px(8.))
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.dim)
                .hover(move |style| style.bg(hover).text_color(bold))
                .tooltip(controls::tip("Add a quick question"))
                .on_click(cx.listener(move |sheet, _, window, cx| sheet.add_question(is_selection, window, cx)))
                .child(div().text_color(theme.faint).child("+"))
                .child("Add question")
        });
        let thumbs = THUMBS.into_iter().filter(|_| is_selection).filter_map(|(key, glyph, _)| {
            let instruction = questions.find(true, key)?.instruction.clone();
            Some(pill(key, glyph.to_string(), instruction, if key == "up" { "↑" } else { "↓" }.to_string(), cx).aria_label(thumb_name(key)))
        });
        let thumbs = thumbs.collect::<Vec<_>>();
        let has_actions = !pills.is_empty() || add.is_some() || !thumbs.is_empty();
        let thumbs = (!thumbs.is_empty()).then(|| div().ml_auto().flex().gap(px(2.)).children(thumbs));
        let actions = div().flex().flex_wrap().items_center().gap(px(2.)).p(px(5.)).border_t_1().border_color(theme.border).bg(theme.text.opacity(0.025)).children(pills).children(add).children(thumbs);
        let field = div()
            .rounded(px(12.))
            .border_1()
            .border_color(if editor.is_some() { theme.accent.opacity(0.35) } else { theme.border })
            .bg(if is_selection { theme.bar } else { theme.card })
            .overflow_hidden()
            .child(div().px(px(14.)).py(px(11.)).text_color(theme.faint).child("Ask or note…"))
            .when(has_actions, |field| field.child(actions))
            .children(editor.map(|editor| self.editor_fields(editor, theme, window, cx)));
        let removed: Vec<_> = LENSES.into_iter().filter_map(|(key, ..)| questions.find(is_selection, key).filter(|question| question.removed).map(|question| (key, question.label.clone()))).collect();
        let restore = removed.into_iter().map(|(key, label)| {
            let (hover, bold) = (theme.highlight, theme.heading);
            press((key, side + 2), format!("Bring {label} back"), theme)
                .max_w_full()
                .gap(px(5.))
                .px(px(9.))
                .py(px(3.))
                .rounded(px(8.))
                .border_1()
                .border_dashed()
                .border_color(theme.border)
                .text_size(px(11.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.dim)
                .hover(move |style| style.bg(hover).text_color(bold))
                .on_click(cx.listener(move |sheet, _, window, cx| {
                    sheet.close_editor(window, cx);
                    sheet.change_questions(|questions| questions.remove(is_selection, key, false), cx);
                }))
                .child(div().text_color(theme.faint).child("+"))
                .child(div().min_w_0().truncate().child(label))
        });
        let restore = restore.collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(div().text_color(theme.heading).font_weight(FontWeight::SEMIBOLD).child(if is_selection { "When you select something" } else { "When you follow up" }))
            .child(field)
            .when(!restore.is_empty(), |surface| surface.child(div().flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.)).text_color(theme.dim).child("Removed:").children(restore)))
    }

    pub(super) fn questions(&self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> Div {
        let is_linked = cx.global::<Questions>().linked;
        let link = controls::switch("link-questions", "Follow-ups ask the same questions", is_linked, theme).on_click(cx.listener(move |sheet, _, window, cx| {
            if sheet.editor.as_ref().is_some_and(|editor| !editor.is_selection) {
                sheet.close_editor(window, cx);
            }
            sheet.change_questions(|questions| questions.linked = !is_linked, cx);
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(self.surface(true, theme, window, cx))
            .child(super::row("Follow-ups ask the same questions", "One set everywhere. Turn off to give follow-ups their own.", link, theme))
            .when(!is_linked, |section| section.child(self.surface(false, theme, window, cx)))
    }
}
