//! The keys of the canvas and the reader, and what they do.

use super::{Canvas, commands, edges::Side, fold, note, palette, rename};
use gpui::{Context, InteractiveElement, KeyBinding, actions, prelude::FluentBuilder};
// The menu bar has one Copy for the fields and the canvas.
use gpui_base::input::{Copy, SelectAll, Undo};

actions!(
    canvas,
    [
        SelectLeft, SelectRight, SelectUp, SelectDown, Read, Branch, Write, Delete, Fold, Back, Left, Right, OpenMark, LineUp, LineDown, PageUp, PageDown, Top, End, NextStop, LastStop, LeaveCard
    ]
);

/// The keys of the canvas and the reader.
pub fn keys() -> Vec<KeyBinding> {
    const CANVAS: Option<&str> = Some("Canvas");
    const READER: Option<&str> = Some("Reader");
    // On a button these keys press the button.
    const ON_CANVAS: Option<&str> = Some("Canvas && !Stop");
    const IN_READER: Option<&str> = Some("Reader && !Stop");
    let mut keys = vec![
        KeyBinding::new("left", SelectLeft, CANVAS),
        KeyBinding::new("right", SelectRight, CANVAS),
        KeyBinding::new("up", SelectUp, CANVAS),
        KeyBinding::new("down", SelectDown, CANVAS),
        KeyBinding::new("enter", Read, ON_CANVAS),
        KeyBinding::new("tab", Branch, CANVAS),
        KeyBinding::new("space", Write, CANVAS),
        KeyBinding::new("backspace", Delete, CANVAS),
        KeyBinding::new("delete", Delete, CANVAS),
        KeyBinding::new("alt-.", Fold, CANVAS),
        KeyBinding::new("escape", Back, CANVAS),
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
    for context in [CANVAS, READER] {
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

impl Canvas {
    /// Gives an element the keys of the canvas or of the reader. `extra` adds to its context, such as `Stop` for something the keyboard can press.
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
            .on_action(cx.listener(|canvas, _: &Back, window, cx| canvas.step_back(window, cx)))
            .when(self.removal.is_some(), |element| element.on_action(cx.listener(|canvas, _: &Undo, window, cx| canvas.undo(window, cx))));
        // Each place has only its own commands, so that the menu bar and the command palette offer only what works there.
        if !self.reader.is_shown {
            return element
                .on_action(cx.listener(|canvas, _: &SelectLeft, window, cx| canvas.select_toward(Side::Left, window, cx)))
                .on_action(cx.listener(|canvas, _: &SelectRight, window, cx| canvas.select_toward(Side::Right, window, cx)))
                .on_action(cx.listener(|canvas, _: &SelectUp, window, cx| canvas.select_toward(Side::Top, window, cx)))
                .on_action(cx.listener(|canvas, _: &SelectDown, window, cx| canvas.select_toward(Side::Bottom, window, cx)))
                .on_action(cx.listener(|canvas, _: &Branch, window, cx| canvas.branch_or_step(window, cx)))
                .when(self.selected_card().is_none_or(|card| !self.cards[card].is_busy()), |element| {
                    element.on_action(cx.listener(|canvas, _: &Write, window, cx| canvas.with_selected(Self::open_drawer, window, cx)))
                })
                .on_action(cx.listener(|canvas, _: &Delete, window, cx| canvas.with_selected(Self::delete_card, window, cx)))
                .on_action(cx.listener(|canvas, _: &Fold, window, cx| canvas.with_selected(|canvas, card, _, cx| canvas.fold(card, fold::Scope::Card, cx), window, cx)))
                .on_action(cx.listener(|canvas, _: &Read, window, cx| canvas.read_card_at_hand(window, cx)))
                .on_action(cx.listener(|canvas, _: &LeaveCard, window, cx| canvas.leave_card(window, cx)));
        }
        element
            .on_action(cx.listener(|canvas, _: &Left, window, cx| canvas.step_pane(-1, window, cx)))
            .on_action(cx.listener(|canvas, _: &Right, window, cx| canvas.step_pane(1, window, cx)))
            .when_some(self.reader.mark, |element, mark| element.on_action(cx.listener(move |canvas, _: &OpenMark, window, cx| canvas.lead_to(mark, true, window, cx))))
            .on_action(cx.listener(|canvas, _: &LineUp, _, cx| canvas.scroll_current(-40., cx)))
            .on_action(cx.listener(|canvas, _: &LineDown, _, cx| canvas.scroll_current(40., cx)))
            .on_action(cx.listener(move |canvas, _: &PageUp, _, cx| canvas.scroll_current(-page, cx)))
            .on_action(cx.listener(move |canvas, _: &PageDown, _, cx| canvas.scroll_current(page, cx)))
            .on_action(cx.listener(|canvas, _: &Top, _, cx| canvas.scroll_current(f32::MIN, cx)))
            .on_action(cx.listener(|canvas, _: &End, _, cx| canvas.scroll_current(f32::MAX, cx)))
    }
}
