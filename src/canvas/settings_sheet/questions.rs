use super::{button, provider::input, row};
use crate::{
    canvas::Canvas,
    hole::LENSES,
    settings::questions::{Question, Questions, THUMBS},
    theme::Theme,
};
use gpui::{
    AppContext, Context, Div, Entity, Focusable, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_base::{
    Switch,
    input::{InputEditorStyle, InputEvent, InputState, Textarea, TextareaState},
};

pub(super) struct Editor {
    selection: bool,
    key: &'static str,
    label: Entity<InputState>,
    instruction: Entity<TextareaState>,
    _subscriptions: [Subscription; 2],
}

impl Canvas {
    fn change_questions(&mut self, edit: impl FnOnce(&mut Questions), cx: &mut Context<Self>) {
        let mut questions = cx.global::<Questions>().clone();
        edit(&mut questions);
        self.settings.status = questions.save(&self.store).err().map(|e| e.to_string()).unwrap_or_default();
        cx.set_global(questions);
        cx.notify();
    }

    fn edit_question(&mut self, selection: bool, key: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(preset) = cx.global::<Questions>().find(selection, key).cloned() else {
            return;
        };
        let label = cx.new(|cx| InputState::new(window, cx).default_value(preset.label.clone()));
        let instruction = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 5).default_value(preset.instruction.clone()));
        let subscriptions = [
            cx.subscribe(&label, |canvas, _, event, cx| canvas.edit_fields(event, cx)),
            cx.subscribe(&instruction, |canvas, _, event, cx| canvas.edit_fields(event, cx)),
        ];
        window.focus(
            &if preset.reaction() {
                instruction.focus_handle(cx)
            } else {
                label.focus_handle(cx)
            },
            cx,
        );
        self.settings.editor = Some(Editor {
            selection,
            key,
            label,
            instruction,
            _subscriptions: subscriptions,
        });
        cx.notify();
    }

    fn edit_fields(&mut self, event: &InputEvent, cx: &mut Context<Self>) {
        if !matches!(event, InputEvent::Change) {
            return;
        }
        let Some(editor) = &self.settings.editor else { return };
        let (selection, key) = (editor.selection, editor.key);
        let label = editor.label.read(cx).value();
        let instruction = editor.instruction.read(cx).value();
        self.change_questions(|questions| questions.edit(selection, key, &label, &instruction), cx);
    }

    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.editor = None;
        if let Some(focus) = &self.settings.focus {
            window.focus(focus, cx);
        }
        cx.notify();
    }

    fn question_editor(&self, editor: &Editor, cx: &mut Context<Self>) -> Div {
        let theme = *cx.global::<Theme>();
        let (key, selection) = (editor.key, editor.selection);
        let preset = cx.global::<Questions>().find(selection, key).unwrap();
        let reaction = preset.reaction();
        let mut fields = div().flex().flex_col().gap(px(8.));
        let mut buttons = row();
        if !reaction {
            fields = fields.child(input("Label", &editor.label, theme, cx));
            buttons = buttons.child(button("Remove", false, theme).on_click(cx.listener(move |canvas, _, window, cx| {
                canvas.close_editor(window, cx);
                canvas.change_questions(|q| q.remove(selection, key, true), cx);
            })));
        }
        if let Some(default) = Question::built_in(key) {
            buttons = buttons.child(button("Reset to default", false, theme).on_click(cx.listener(move |canvas, _, window, cx| {
                canvas.change_questions(|q| q.edit(selection, key, &default.label, &default.instruction), cx);
                canvas.edit_question(selection, key, window, cx);
            })));
        }
        editor.instruction.update(cx, |field, _| {
            field.set_editor_style(InputEditorStyle {
                foreground: theme.text,
                muted_foreground: theme.dim,
                selection: theme.highlight_strong,
                caret: theme.heading,
                ..Default::default()
            })
        });
        fields
            .child("Instruction")
            .child(
                div()
                    .bg(theme.card_head)
                    .border_1()
                    .border_color(theme.border)
                    .p(px(8.))
                    .rounded(px(7.))
                    .child(Textarea::new(&editor.instruction)),
            )
            .child(buttons.child(button("Finish editing", true, theme).on_click(cx.listener(|canvas, _, window, cx| canvas.close_editor(window, cx)))))
    }

    fn question_set(&self, selection: bool, cx: &mut Context<Self>) -> Div {
        let theme = *cx.global::<Theme>();
        let questions = cx.global::<Questions>();
        let editor = self.settings.editor.as_ref().filter(|e| e.selection == selection);
        let mut buttons = row().children(questions.visible(selection).map(|preset| {
            let key = preset.key;
            button(preset.label.clone(), editor.is_some_and(|e| e.key == key), theme)
                .id((key, selection as usize))
                .on_click(cx.listener(move |canvas, _, window, cx| canvas.edit_question(selection, key, window, cx)))
        }));
        if questions.visible(selection).count() < 3 {
            buttons = buttons.child(
                button("Add question", false, theme)
                    .id(("add-question", selection as usize))
                    .on_click(cx.listener(move |canvas, _, window, cx| {
                        canvas.change_questions(|q| q.edit(selection, "custom", "New question", "Ask a focused question about this."), cx);
                        canvas.edit_question(selection, "custom", window, cx);
                    })),
            );
        }
        if selection {
            buttons = buttons.children(THUMBS.map(|(key, glyph, _)| {
                button(glyph, editor.is_some_and(|e| e.key == key), theme)
                    .aria_label(if key == "up" { "Thumbs up" } else { "Thumbs down" })
                    .on_click(cx.listener(move |canvas, _, window, cx| canvas.edit_question(true, key, window, cx)))
            }));
        }
        let removed = row().children(LENSES.into_iter().filter_map(|(key, ..)| {
            let preset = questions.find(selection, key).filter(|q| q.removed)?;
            Some(
                button(format!("Restore {}", preset.label), false, theme)
                    .id((key, selection as usize))
                    .on_click(cx.listener(move |canvas, _, window, cx| {
                        canvas.close_editor(window, cx);
                        canvas.change_questions(|q| q.remove(selection, key, false), cx);
                    })),
            )
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(if selection { "When you select something" } else { "When you follow up" })
            .child(buttons)
            .children(editor.map(|e| self.question_editor(e, cx)))
            .child(removed)
    }

    pub(super) fn quick_settings(&self, cx: &mut Context<Self>) -> Div {
        let linked = cx.global::<Questions>().linked;
        let theme = *cx.global::<Theme>();
        let canvas = cx.entity();
        let link = Switch::new("questions-linked")
            .accessibility_label("Follow-ups ask the same questions")
            .checked(linked)
            .flex()
            .items_center()
            .gap(px(10.))
            .cursor_pointer()
            .child("Follow-ups ask the same questions")
            .child(
                div()
                    .rounded_full()
                    .w(px(34.))
                    .h(px(20.))
                    .p(px(3.))
                    .flex()
                    .when(linked, |v| v.justify_end())
                    .bg(if linked { theme.accent } else { theme.faint })
                    .child(div().rounded_full().size(px(14.)).bg(theme.card)),
            )
            .on_change(move |on, _, window, cx| {
                canvas.update(cx, |canvas, cx| {
                    canvas.close_editor(window, cx);
                    canvas.change_questions(|q| q.linked = on, cx);
                })
            });
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child("Quick questions")
            .child(self.question_set(true, cx))
            .child(row().child(link))
            .when(!linked, |panel| panel.child(self.question_set(false, cx)))
    }
}
