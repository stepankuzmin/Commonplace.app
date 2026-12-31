//! What the menu bar can do with the canvas view, wherever the keyboard is in the window.

use super::{CanvasView, card::Card, library, versions::Scope};
use crate::{
    book::Document,
    menu_bar::{CloseWindow, Minimize, Zoom},
    theme::Theme,
    window::keep_place,
};
use gpui::{App, AppContext, Context, Div, Global, InteractiveElement, KeyBinding, Window, actions, point, prelude::FluentBuilder};
use std::{path::PathBuf, rc::Rc};

actions!(commands, [Settings, CopyDocument, CopyTrail, Save, SaveAs, ZoomIn, ZoomOut, ActualSize, ToggleTheme, ReadOrReturn, NewNote, ToggleMinimap, ZoomToFit, Tidy, Alone, NextMark, LastMark, Source, StopAnswer, EditQuestion, EditAnswer, Rewrite, RewriteBranch, Help]);

pub(super) fn keys() -> Vec<KeyBinding> {
    vec![
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-n", library::NewCanvas, None),
        KeyBinding::new("cmd-o", library::OpenFile, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        // The menu bar shows the first key of a command.
        KeyBinding::new("cmd-/", Help, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ActualSize, None),
        KeyBinding::new("cmd-shift-m", ToggleMinimap, None),
        KeyBinding::new("cmd-*", ZoomToFit, None),
        KeyBinding::new("cmd-shift-t", Tidy, None),
        KeyBinding::new("cmd-d", Alone, None),
        KeyBinding::new("cmd-g", NextMark, None),
        KeyBinding::new("cmd-shift-g", LastMark, None),
        KeyBinding::new("cmd-l", Source, None),
        KeyBinding::new("cmd-.", StopAnswer, None),
        // A field has its own meaning for this key.
        KeyBinding::new("cmd-.", StopAnswer, Some("Input")),
        KeyBinding::new("cmd-e", EditQuestion, None),
        KeyBinding::new("cmd-shift-e", EditAnswer, None),
        KeyBinding::new("cmd-r", Rewrite, None),
        KeyBinding::new("cmd-shift-r", RewriteBranch, None),
        KeyBinding::new("cmd-shift-c", CopyDocument, None),
        KeyBinding::new("cmd-shift-l", ToggleTheme, None),
    ]
}

/// The files that were opened last. The menu bar and the command palette offer them.
#[derive(Clone, Default)]
pub struct Recent(pub Rc<[PathBuf]>);

impl Global for Recent {}

/// What the menu bar depends on.
#[derive(Clone, Default, PartialEq)]
pub struct Shown {
    pub has_reader: bool,
    pub is_dark: bool,
    pub recent: Rc<[PathBuf]>,
}

impl CanvasView {
    pub fn shown(&self, cx: &App) -> Shown {
        Shown { has_reader: self.reader.is_shown, is_dark: cx.global::<Theme>().is_dark, recent: cx.try_global::<Recent>().cloned().unwrap_or_default().0 }
    }

    /// Looks up the files that were opened last, after one was opened or saved, or could have moved.
    pub fn look_for_recent(&self, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let look = cx.background_spawn(async move { store.recent() });
        cx.spawn(async move |canvas_view, cx| {
            let recent = look.await;
            let _ = canvas_view.update(cx, |_, cx| {
                cx.set_global(Recent(recent.into()));
                cx.notify();
            });
        })
        .detach();
    }

    fn zoom_middle(&mut self, factor: f32, cx: &mut Context<Self>) {
        let middle = self.area.origin + point(self.area.size.width / 2., self.area.size.height / 2.);
        self.zoom(middle, factor, cx);
    }

    /// Stops the answer on the selected card, or else the one that was asked for last. A question that still waits for its turn comes after those.
    fn stop_last_answer(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected_card().filter(|card| self.cards[*card].can_stop());
        let latest = || self.running.keys().filter_map(|id| self.index_of(id)).max_by_key(|&index| self.cards[index].tail.caret().map(|(since, _)| since));
        let card = selected.or_else(latest).or_else(|| self.last_agent_rewrite(cx)).or_else(|| self.cards.iter().rposition(Card::can_stop));
        if let Some(card) = card {
            self.stop(&self.cards[card].id.clone(), cx);
        }
    }

    /// Whether a dialog covers the card and the canvas view.
    pub(super) fn is_behind(&self) -> bool {
        self.setup.sheet().is_some() || self.library.has_entry() || self.content.has_lightbox()
    }

    pub(super) fn is_ask(&self, card: usize) -> bool {
        self.canvas.as_ref().and_then(|canvas| canvas.document(&self.cards[card].id)).is_some_and(Document::is_ask)
    }

    /// Commands that change or repeat a question. While words are written they wait, so that nothing that was typed gets lost.
    fn question_commands(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let Some(card) = self.selected_card().filter(|_| self.writing.is_none()) else { return view };
        let is_ask = self.is_ask(card);
        view.when(is_ask || self.can_edit_note(card), |view| view.on_action(cx.listener(|canvas_view, _: &EditQuestion, window, cx| canvas_view.on_selected(Self::edit_own_words, window, cx))))
            .when(self.can_edit_text(card), |view| view.on_action(cx.listener(|canvas_view, _: &EditAnswer, window, cx| canvas_view.on_selected(Self::edit_whole_answer, window, cx))))
            .when(is_ask, |view| {
                view.on_action(cx.listener(|canvas_view, _: &Rewrite, window, cx| canvas_view.on_selected(|canvas_view, card, _, cx| canvas_view.rewrite(&canvas_view.cards[card].id.clone(), Scope::One, cx), window, cx)))
                    .on_action(cx.listener(|canvas_view, _: &RewriteBranch, window, cx| canvas_view.on_selected(|canvas_view, card, _, cx| canvas_view.rewrite(&canvas_view.cards[card].id.clone(), Scope::Branch, cx), window, cx)))
            })
    }

    fn on_selected(&mut self, act: fn(&mut Self, usize, &mut Window, &mut Context<Self>), window: &mut Window, cx: &mut Context<Self>) {
        if let Some(card) = self.selected_card() {
            act(self, card, window, cx);
        }
    }

    fn close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settled = self.let_go(window, cx);
        cx.spawn_in(window, async move |canvas_view, cx| {
            if settled.await {
                let _ = canvas_view.update_in(cx, |canvas_view, window, cx| {
                    keep_place(cx);
                    canvas_view.close(window, cx);
                    window.remove_window();
                });
            }
        })
        .detach();
    }

    /// Answers whether the window may close now. If the person has to be asked, it closes after the answer.
    pub fn may_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.keep_all_text(window, cx) {
            return false;
        }
        self.save();
        if self.needs_answer_to_leave(cx) {
            self.close_window(window, cx);
            return false;
        }
        keep_place(cx);
        self.close(window, cx);
        true
    }

    /// Commands that need a canvas are not there without one, so that their menu items are gray.
    pub(super) fn commands(&self, view: Div, cx: &mut Context<Self>) -> Div {
        let view = view
            .on_action(cx.listener(|canvas_view, _: &Settings, window, cx| canvas_view.toggle_settings(window, cx)))
            .on_action(cx.listener(|canvas_view, _: &Help, window, cx| canvas_view.toggle_shortcuts(window, cx)))
            .on_action(cx.listener(|canvas_view, _: &ToggleTheme, window: &mut Window, cx| canvas_view.toggle_theme(window, cx)))
            .on_action(cx.listener(|canvas_view, _: &CloseWindow, window, cx| canvas_view.close_window(window, cx)))
            .on_action(|_: &Minimize, window, _| window.minimize_window())
            .on_action(|_: &Zoom, window, _| window.zoom_window())
            .when(self.canvas.is_some(), |view| {
                view.on_action(cx.listener(|canvas_view, _: &CopyDocument, _, cx| canvas_view.copy_at_hand(false, cx)))
                    .on_action(cx.listener(|canvas_view, _: &CopyTrail, _, cx| canvas_view.copy_at_hand(true, cx)))
                    .on_action(cx.listener(|canvas_view, _: &Save, window, cx| canvas_view.save_canvas(window, cx)))
                    .on_action(cx.listener(|canvas_view, _: &SaveAs, window, cx| canvas_view.save_canvas_as(window, cx)))
            })
            .when(self.cards.iter().any(|card| card.can_stop()), |view| view.on_action(cx.listener(|canvas_view, _: &StopAnswer, _, cx| canvas_view.stop_last_answer(cx))));
        if self.is_behind() {
            return view;
        }
        self.question_commands(view, cx)
            .when(self.canvas.is_some(), |view| view.on_action(cx.listener(|canvas_view, _: &ReadOrReturn, window, cx| {
                if canvas_view.reader.is_shown { canvas_view.close_reader(window, cx) } else { canvas_view.read_card_at_hand(window, cx) }
            })))
            .when(self.reader.is_shown, |view| {
                view.on_action(cx.listener(|canvas_view, _: &Alone, window, cx| canvas_view.toggle_alone(canvas_view.reader.index_of(&canvas_view.current).unwrap_or(0), window, cx)))
                    .on_action(cx.listener(|canvas_view, _: &NextMark, _, cx| canvas_view.step_mark(1, cx)))
                    .on_action(cx.listener(|canvas_view, _: &LastMark, _, cx| canvas_view.step_mark(-1, cx)))
                    .on_action(cx.listener(|canvas_view, _: &Source, window, cx| {
                        let id = canvas_view.current.clone();
                        let has_source = canvas_view.index_of(&id).is_some_and(|card| canvas_view.cards[card].parent.is_some());
                        if has_source { canvas_view.jump_to_source(&id, true, window, cx) } else { canvas_view.close_reader(window, cx) }
                    }))
            })
            .when(!self.reader.is_shown, |view| {
                view.when(self.canvas.is_some(), |view| {
                    view.on_action(cx.listener(|canvas_view, _: &NewNote, window, cx| canvas_view.start_note_in_the_middle(window, cx)))
                        .on_action(cx.listener(|canvas_view, _: &ToggleMinimap, window, cx| canvas_view.toggle_minimap(window, cx)))
                        .on_action(cx.listener(|canvas_view, _: &ZoomToFit, _, cx| canvas_view.show_all(true, cx)))
                        .on_action(cx.listener(|canvas_view, _: &Tidy, _, cx| canvas_view.tidy(true, cx)))
                })
                .on_action(cx.listener(|canvas_view, _: &ZoomIn, _, cx| canvas_view.zoom_middle(1.15, cx)))
                    .on_action(cx.listener(|canvas_view, _: &ZoomOut, _, cx| canvas_view.zoom_middle(0.87, cx)))
                    .on_action(cx.listener(|canvas_view, _: &ActualSize, _, cx| canvas_view.zoom_middle(1. / canvas_view.camera.scale, cx)))
            })
    }
}
