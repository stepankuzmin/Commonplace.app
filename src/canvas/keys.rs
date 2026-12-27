//! The keys of the canvas and the reader, and what they do.

use super::{Canvas, library, note, palette, rename};
use gpui::{Context, InteractiveElement, KeyBinding, actions};

actions!(canvas, [Undo, Help, Settings, Tidy, Copy, SelectAll, Read, Back, Alone, NextMark, LastMark, Left, Right, OpenMark, Source, LineUp, LineDown, PageUp, PageDown, Top, End, NextStop, LastStop, LeaveCard]);

/// The keys of the canvas and the reader.
pub fn keys() -> Vec<KeyBinding> {
    const CANVAS: Option<&str> = Some("Canvas");
    const READER: Option<&str> = Some("Reader");
    // On a button these keys press the button.
    const ON_CANVAS: Option<&str> = Some("Canvas && !Stop");
    const IN_READER: Option<&str> = Some("Reader && !Stop");
    let mut keys = vec![
        KeyBinding::new("t", Tidy, CANVAS),
        KeyBinding::new("space", Read, ON_CANVAS),
        KeyBinding::new("escape", Back, CANVAS),
        KeyBinding::new("escape", Back, READER),
        KeyBinding::new("f", Alone, READER),
        KeyBinding::new("j", NextMark, READER),
        KeyBinding::new("k", LastMark, READER),
        KeyBinding::new("left", Left, READER),
        KeyBinding::new("right", Right, READER),
        KeyBinding::new("enter", OpenMark, IN_READER),
        KeyBinding::new("backspace", Source, IN_READER),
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
        keys.extend([KeyBinding::new("cmd-,", Settings, context), KeyBinding::new("cmd-c", Copy, context), KeyBinding::new("cmd-a", SelectAll, context), KeyBinding::new("cmd-z", Undo, context), KeyBinding::new("?", Help, context)]);
        keys.extend([KeyBinding::new("tab", NextStop, context), KeyBinding::new("shift-tab", LastStop, context)]);
    }
    keys.push(KeyBinding::new("escape", LeaveCard, Some("Canvas && Stop")));
    for field in ["Composer", "Composer > Input"] {
        keys.extend([KeyBinding::new("tab", NextStop, Some(field)), KeyBinding::new("shift-tab", LastStop, Some(field))]);
    }
    keys.extend(library::keys());
    keys.extend(rename::keys());
    keys.extend(palette::keys());
    keys.extend(note::keys());
    keys
}

impl Canvas {
    /// Gives an element the keys of the canvas or of the reader. `extra` adds to its context, such as `Stop` for something the keyboard can press.
    pub(super) fn with_keys<E: InteractiveElement>(&self, element: E, extra: &str, cx: &mut Context<Self>) -> E {
        let page = f32::from(self.reader_area().size.height) * 0.85;
        let context = format!("{} {extra}", if self.reader.is_shown { "Reader" } else { "Canvas" });
        element
            .key_context(context.trim())
            .on_action(cx.listener(|canvas, _: &Tidy, _, cx| canvas.tidy(true, cx)))
            .on_action(cx.listener(|canvas, _: &Settings, window, cx| canvas.toggle_settings(window, cx)))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|canvas, _: &Undo, window, cx| canvas.undo(window, cx)))
            .on_action(cx.listener(|canvas, _: &Help, _, cx| canvas.help(cx)))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|canvas, _: &Read, window, cx| {
                let id = canvas.current.clone();
                canvas.open_in_reader(&id, window, cx);
            }))
            .on_action(cx.listener(|canvas, _: &Back, window, cx| canvas.step_back(window, cx)))
            .on_action(cx.listener(|canvas, _: &Alone, window, cx| canvas.toggle_alone(canvas.reader.index_of(&canvas.current).unwrap_or(0), window, cx)))
            .on_action(cx.listener(|canvas, _: &NextMark, _, cx| canvas.step_mark(1, cx)))
            .on_action(cx.listener(|canvas, _: &LastMark, _, cx| canvas.step_mark(-1, cx)))
            .on_action(cx.listener(|canvas, _: &Left, window, cx| canvas.step_pane(-1, window, cx)))
            .on_action(cx.listener(|canvas, _: &Right, window, cx| canvas.step_pane(1, window, cx)))
            .on_action(cx.listener(|canvas, _: &OpenMark, window, cx| {
                if let Some(mark) = canvas.reader.mark {
                    canvas.lead_to(mark, true, window, cx);
                }
            }))
            .on_action(cx.listener(|canvas, _: &Source, window, cx| {
                let id = canvas.current.clone();
                let has_source = canvas.index_of(&id).is_some_and(|card| canvas.cards[card].parent.is_some());
                if has_source { canvas.jump_to_source(&id, true, window, cx) } else { canvas.close_reader(window, cx) }
            }))
            .on_action(cx.listener(|canvas, _: &LineUp, _, cx| canvas.scroll_current(-40., cx)))
            .on_action(cx.listener(|canvas, _: &LineDown, _, cx| canvas.scroll_current(40., cx)))
            .on_action(cx.listener(move |canvas, _: &PageUp, _, cx| canvas.scroll_current(-page, cx)))
            .on_action(cx.listener(move |canvas, _: &PageDown, _, cx| canvas.scroll_current(page, cx)))
            .on_action(cx.listener(|canvas, _: &Top, _, cx| canvas.scroll_current(f32::MIN, cx)))
            .on_action(cx.listener(|canvas, _: &End, _, cx| canvas.scroll_current(f32::MAX, cx)))
            .on_action(cx.listener(|canvas, _: &LeaveCard, window, cx| canvas.leave_card(window, cx)))
    }
}
