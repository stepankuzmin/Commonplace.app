//! The keys of the canvas view and the reader, and what they do.

use super::{CanvasView, commands, edges::Side, fold, note, palette, rename};
use gpui::{Context, InteractiveElement, KeyBinding, actions, prelude::FluentBuilder};
// The menu bar has one Copy for the fields and the canvas view.
use gpui_base::input::{Copy, SelectAll, Undo};

actions!(
    canvas_view,
    [
        SelectLeft, SelectRight, SelectUp, SelectDown, Read, Branch, Delete, Collapse, Back, Left, Right, OpenMark, LineUp, LineDown, PageUp, PageDown, Top, End, NextStop, LastStop, LeaveCard
    ]
);

/// The keys of the canvas view and the reader.
pub fn keys() -> Vec<KeyBinding> {
    const CANVAS_VIEW: Option<&str> = Some("Canvas");
    const READER: Option<&str> = Some("Reader");
    // On a button these keys press the button.
    const ON_CANVAS_VIEW: Option<&str> = Some("Canvas && !Stop");
    const IN_READER: Option<&str> = Some("Reader && !Stop");
    let mut keys = vec![
        KeyBinding::new("left", SelectLeft, CANVAS_VIEW),
        KeyBinding::new("right", SelectRight, CANVAS_VIEW),
        KeyBinding::new("up", SelectUp, CANVAS_VIEW),
        KeyBinding::new("down", SelectDown, CANVAS_VIEW),
        KeyBinding::new("enter", Read, ON_CANVAS_VIEW),
        KeyBinding::new("tab", Branch, CANVAS_VIEW),
        KeyBinding::new("backspace", Delete, CANVAS_VIEW),
        KeyBinding::new("delete", Delete, CANVAS_VIEW),
        KeyBinding::new("alt-.", Collapse, CANVAS_VIEW),
        KeyBinding::new("escape", Back, CANVAS_VIEW),
        KeyBinding::new("escape", Back, READER),
        KeyBinding::new("tab", NextStop, READER),
        KeyBinding::new("left", Left, READER),
        KeyBinding::new("right", Right, READER),
        KeyBinding::new("enter", OpenMark, IN_READER),
        KeyBinding::new("up", LineUp, READER),
        KeyBinding::new("down", LineDown, READER),
        KeyBinding::new("pageup", PageUp, READER),
        KeyBinding::new("shift-space", PageUp, IN_READER),
        KeyBinding::new("pagedown", PageDown, READER),
        KeyBinding::new("space", PageDown, IN_READER),
        KeyBinding::new("home", Top, READER),
        KeyBinding::new("cmd-up", Top, READER),
        KeyBinding::new("end", End, READER),
        KeyBinding::new("cmd-down", End, READER),
    ];
    for context in [CANVAS_VIEW, READER] {
        keys.extend([KeyBinding::new("cmd-c", Copy, context), KeyBinding::new("cmd-a", SelectAll, context), KeyBinding::new("cmd-z", Undo, context)]);
        keys.extend([KeyBinding::new("shift-tab", LastStop, context), KeyBinding::new("ctrl-tab", NextStop, context), KeyBinding::new("ctrl-shift-tab", LastStop, context)]);
    }
    keys.push(KeyBinding::new("escape", LeaveCard, Some("Canvas && Stop")));
    for field in ["Composer", "Composer > Input"] {
        keys.extend([KeyBinding::new("tab", NextStop, Some(field)), KeyBinding::new("shift-tab", LastStop, Some(field))]);
    }
    keys.extend(commands::keys());
    keys.extend(rename::keys());
    keys.extend(palette::keys());
    keys.extend(note::keys());
    keys
}

impl CanvasView {
    /// Gives an element the keys of the canvas view or of the reader. `extra` adds to its context, such as `Stop` for something the keyboard can press.
    pub(super) fn with_keys<E: InteractiveElement + FluentBuilder>(&self, element: E, extra: &str, cx: &mut Context<Self>) -> E {
        if self.is_behind() {
            return element;
        }
        let page = f32::from(self.reader_area().size.height) * 0.85;
        let context = format!("{} {extra}", if self.reader.is_shown { "Reader" } else { "Canvas" });
        let element = element
            .key_context(context.trim())
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::select_all))
            .on_key_down(cx.listener(Self::type_to_search))
            .on_action(cx.listener(|canvas_view, _: &Back, window, cx| canvas_view.step_back(window, cx)))
            .when(self.removal.is_some(), |element| element.on_action(cx.listener(|canvas_view, _: &Undo, window, cx| canvas_view.undo(window, cx))));
        // Each place has only its own commands, so that the menu bar and the command palette offer only what works there.
        if !self.reader.is_shown {
            return element
                .on_action(cx.listener(|canvas_view, _: &SelectLeft, window, cx| canvas_view.select_toward(Side::Left, window, cx)))
                .on_action(cx.listener(|canvas_view, _: &SelectRight, window, cx| canvas_view.select_toward(Side::Right, window, cx)))
                .on_action(cx.listener(|canvas_view, _: &SelectUp, window, cx| canvas_view.select_toward(Side::Top, window, cx)))
                .on_action(cx.listener(|canvas_view, _: &SelectDown, window, cx| canvas_view.select_toward(Side::Bottom, window, cx)))
                .on_action(cx.listener(|canvas_view, _: &Branch, window, cx| canvas_view.branch_or_step(window, cx)))
                .on_action(cx.listener(|canvas_view, _: &Delete, window, cx| canvas_view.with_selected(Self::delete_card, window, cx)))
                .on_action(cx.listener(|canvas_view, _: &Collapse, window, cx| canvas_view.with_selected(|canvas_view, card, _, cx| canvas_view.collapse(card, fold::Scope::Card, cx), window, cx)))
                .on_action(cx.listener(|canvas_view, _: &Read, window, cx| canvas_view.read_card_at_hand(window, cx)))
                .on_action(cx.listener(|canvas_view, _: &LeaveCard, window, cx| canvas_view.leave_card(window, cx)));
        }
        element
            .on_action(cx.listener(|canvas_view, _: &Left, window, cx| canvas_view.step_pane(-1, window, cx)))
            .on_action(cx.listener(|canvas_view, _: &Right, window, cx| canvas_view.step_pane(1, window, cx)))
            .when_some(self.reader.mark, |element, mark| element.on_action(cx.listener(move |canvas_view, _: &OpenMark, window, cx| canvas_view.lead_to(mark, true, window, cx))))
            .on_action(cx.listener(|canvas_view, _: &LineUp, _, cx| canvas_view.scroll_current(-40., cx)))
            .on_action(cx.listener(|canvas_view, _: &LineDown, _, cx| canvas_view.scroll_current(40., cx)))
            .on_action(cx.listener(move |canvas_view, _: &PageUp, _, cx| canvas_view.scroll_current(-page, cx)))
            .on_action(cx.listener(move |canvas_view, _: &PageDown, _, cx| canvas_view.scroll_current(page, cx)))
            .on_action(cx.listener(|canvas_view, _: &Top, _, cx| canvas_view.scroll_current(f32::MIN, cx)))
            .on_action(cx.listener(|canvas_view, _: &End, _, cx| canvas_view.scroll_current(f32::MAX, cx)))
    }
}
