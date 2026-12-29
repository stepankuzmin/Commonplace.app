//! What the menu bar can do with the canvas, wherever the keyboard is in the window.

use super::{Canvas, library};
use crate::{
    menu_bar::{CloseWindow, Minimize, Zoom},
    theme::Theme,
    window::keep_place,
};
use gpui::{App, Context, Div, InteractiveElement, KeyBinding, Window, actions, point, prelude::FluentBuilder};

actions!(commands, [Settings, CopyDocument, CopyTrail, Save, SaveAs, ZoomIn, ZoomOut, ActualSize, ToggleTheme, ReadOrReturn]);

pub(super) fn keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-n", library::NewDocument, None),
        KeyBinding::new("cmd-o", library::OpenFile, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("ctrl-cmd-s", library::ToggleRail, None),
        // The menu bar shows the first key of a command.
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ActualSize, None),
        KeyBinding::new("cmd-shift-c", CopyDocument, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
    ]
}

/// What the words of some menu items depend on.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Shown {
    pub has_books: bool,
    pub has_reader: bool,
    pub is_dark: bool,
}

impl Canvas {
    pub fn shown(&self, cx: &App) -> Shown {
        Shown { has_books: self.library.width() > 0., has_reader: self.reader.is_shown, is_dark: cx.global::<Theme>().is_dark }
    }

    fn zoom_middle(&mut self, factor: f32, cx: &mut Context<Self>) {
        let middle = self.area.origin + point(self.area.size.width / 2., self.area.size.height / 2.);
        self.zoom(middle, factor, cx);
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        keep_place(cx);
        self.close(window, cx);
        window.remove_window();
    }

    /// Commands that need a document are not there without one, so that their menu items are gray.
    pub(super) fn commands(&self, view: Div, cx: &mut Context<Self>) -> Div {
        view.on_action(cx.listener(|canvas, _: &Settings, window, cx| canvas.toggle_settings(window, cx)))
            .on_action(cx.listener(|canvas, _: &ToggleTheme, window: &mut Window, cx| canvas.toggle_theme(window, cx)))
            .on_action(cx.listener(|canvas, _: &CloseWindow, window, cx| canvas.close_window(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .when(self.book.is_some(), |view| {
                view.on_action(cx.listener(|canvas, _: &CopyDocument, _, cx| canvas.copy_current(false, cx)))
                    .on_action(cx.listener(|canvas, _: &CopyTrail, _, cx| canvas.copy_current(true, cx)))
                    .on_action(cx.listener(|canvas, _: &Save, window, cx| canvas.save_book(window, cx)))
                    .on_action(cx.listener(|canvas, _: &SaveAs, window, cx| canvas.save_book_as(window, cx)))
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
