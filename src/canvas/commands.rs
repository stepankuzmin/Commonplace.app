//! What the menu bar can do with the canvas, wherever the keyboard is in the window.

use super::{Canvas, library};
use crate::{
    menu_bar::{CloseWindow, Minimize, Zoom},
    window::keep_place,
};
use gpui::{Context, Div, InteractiveElement, KeyBinding, Window, actions, point, prelude::FluentBuilder};

actions!(commands, [Settings, CopyDocument, CopyTrail, SaveSnapshot, Export, ZoomIn, ZoomOut, ActualSize, ToggleTheme, ReadOrReturn]);

pub(super) fn keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-n", library::NewDocument, None),
        KeyBinding::new("cmd-o", library::OpenFile, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ActualSize, None),
        KeyBinding::new("cmd-shift-c", CopyDocument, None),
        KeyBinding::new("cmd-shift-e", Export, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
    ]
}

impl Canvas {
    fn zoom_middle(&mut self, factor: f32, cx: &mut Context<Self>) {
        let middle = self.area.origin + point(self.area.size.width / 2., self.area.size.height / 2.);
        self.zoom(middle, factor, cx);
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        keep_place(cx);
        self.close(cx);
        window.remove_window();
    }

    /// Commands that need a document are not there without one, so that their menu items are gray.
    pub(super) fn commands(&self, view: Div, cx: &mut Context<Self>) -> Div {
        view.on_action(cx.listener(|canvas, _: &Settings, window, cx| canvas.toggle_settings(window, cx)))
            .on_action(cx.listener(|canvas, _: &ToggleTheme, window: &mut Window, cx| canvas.toggle_theme(window, cx)))
            .on_action(cx.listener(|canvas, _: &CloseWindow, window, cx| canvas.close_window(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .when(self.hole.is_some(), |view| {
                view.on_action(cx.listener(|canvas, _: &CopyDocument, _, cx| canvas.copy_current(false, cx)))
                    .on_action(cx.listener(|canvas, _: &CopyTrail, _, cx| canvas.copy_current(true, cx)))
                    .on_action(cx.listener(|canvas, _: &SaveSnapshot, _, cx| canvas.export_file(true, cx)))
                    .on_action(cx.listener(|canvas, _: &Export, _, cx| canvas.export_file(false, cx)))
                    .on_action(cx.listener(|canvas, _: &ReadOrReturn, window, cx| {
                        let id = canvas.current.clone();
                        if canvas.reader.is_shown { canvas.close_reader(window, cx) } else { canvas.open_in_reader(&id, window, cx) }
                    }))
            })
            .when(!self.reader.is_shown, |view| {
                view.on_action(cx.listener(|canvas, _: &ZoomIn, _, cx| canvas.zoom_middle(1.15, cx)))
                    .on_action(cx.listener(|canvas, _: &ZoomOut, _, cx| canvas.zoom_middle(0.87, cx)))
                    .on_action(cx.listener(|canvas, _: &ActualSize, _, cx| canvas.zoom_middle(1. / canvas.camera.scale, cx)))
            })
    }
}
