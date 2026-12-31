//! The menu of a card.

use crate::book::change::Merge;
use super::{CanvasView, card::HEAD, fold::{Scope, is_collapsed}, versions::Scope as Again};
use crate::{
    controls::{icon, line, popover, press, with_menu_keys},
    theme::{MEDIUM, Theme},
};
use gpui::{
    Anchor, AnyElement, Bounds, Context, FocusHandle, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, anchored, div,
    point, px, size,
};
use std::time::Instant;

pub(super) struct Menu {
    card: String,
    /// The button it belongs to.
    button: Bounds<Pixels>,
    opened_at: Instant,
    focus: FocusHandle,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Item {
    Smaller,
    UsualSize,
    Larger,
    Copy,
    Rename,
    Ask,
    EditQuestion,
    Again(Again),
    Merge(Merge),
    Versions,
    Pin,
    Collapse(Scope),
    Delete,
}

impl CanvasView {
    /// Opens the menu of a card, or closes it when it is open.
    pub(super) fn toggle_card_menu(&mut self, card: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.glide = None;
        let id = self.cards[card].id.clone();
        if self.card_menu.take().is_some_and(|menu| menu.card == id) {
            return window.focus(&self.focus, cx);
        }
        let (shown, camera) = (self.cards[card].live(), self.camera_of(card));
        let button = Bounds { origin: camera.place(shown.x + shown.w - 31., shown.y + (HEAD - 24.) / 2.), size: size(px(24. * camera.scale), px(24. * camera.scale)) };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.card_menu = Some(Menu { card: id, button, opened_at: Instant::now(), focus });
        cx.notify();
    }

    fn close_card_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.card_menu.take() {
            if menu.focus.contains_focused(window, cx) {
                window.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    /// What the menu offers, in groups: the icon and the words of each line.
    pub(super) fn menu_items(&self, card: usize) -> Vec<Vec<(Item, &'static str, &'static str)>> {
        let Some(canvas) = &self.canvas else { return vec![] };
        let card = &self.cards[card];
        let mut texts = vec![(Item::Copy, "copy", "Copy as Markdown"), (Item::Rename, "rename", "Rename")];
        if canvas.can_become_question(&card.id) {
            texts.push((Item::Ask, "question", "Ask"));
        }
        let pin = vec![(Item::Pin, "pin", if card.pin.is_some() { "Unpin window" } else { "Pin window" })];
        let word = |scope, collapses, opens| if is_collapsed(canvas, &card.id, scope) { opens } else { collapses };
        let mut collapses = vec![(Item::Collapse(Scope::Card), "fold-self", word(Scope::Card, "Collapse", "Expand"))];
        if canvas.children(&card.id).any(|child| !child.is_docked()) {
            collapses.push((Item::Collapse(Scope::Branch), "fold-branch", word(Scope::Branch, "Collapse branch", "Expand branch")));
            collapses.push((Item::Collapse(Scope::Children), "fold-children", word(Scope::Children, "Collapse children", "Expand children")));
        }
        let mut groups = vec![texts];
        groups.extend(Some(self.question_items(&card.id)).filter(|items| !items.is_empty()));
        groups.extend(Some(self.merge_items(&card.id)).filter(|items| !items.is_empty()));
        groups.extend([pin, collapses]);
        if !card.is_root {
            groups.push(vec![(Item::Delete, "delete", "Delete branch")]);
        }
        groups
    }

    pub(super) fn merge_items(&self, id: &str) -> Vec<(Item, &'static str, &'static str)> {
        let Some(canvas) = &self.canvas else { return vec![] };
        let mut items = vec![];
        if canvas.document(id).is_some_and(|doc| doc.parent_id.is_some()) && id != canvas.root_id {
            items.push((Item::Merge(Merge::Parent), "fold-branch", "Merge branch into parent"));
        }
        if canvas.children(id).next().is_some() {
            items.push((Item::Merge(Merge::Children), "fold-children", "Merge children into this card"));
        }
        items
    }

    /// What the menu offers for questions. The whole tree can also be asked again from its first document.
    pub(super) fn question_items(&self, id: &str) -> Vec<(Item, &'static str, &'static str)> {
        let Some((canvas, document)) = self.canvas.as_ref().and_then(|canvas| Some((canvas, canvas.document(id)?))) else { return vec![] };
        let mut items = vec![];
        let tree = self.starts(id, Again::Tree);
        if document.is_ask() {
            items.extend([(Item::EditQuestion, "question", "Edit question"), (Item::Again(Again::One), "regenerate", "Rewrite")]);
            if canvas.below(id).iter().filter_map(|below| canvas.document(below)).any(|below| below.is_ask()) {
                items.push((Item::Again(Again::Branch), "fold-branch", "Rewrite branch"));
            }
            if self.starts(id, Again::Siblings).len() > 1 {
                items.push((Item::Again(Again::Siblings), "fold-children", "Rewrite siblings"));
            }
        }
        // From the only first question it is the same as its branch.
        if (document.is_ask() || id == canvas.root_id) && !tree.is_empty() && tree != [id] {
            items.push((Item::Again(Again::Tree), "tidy", "Rewrite tree"));
        }
        if document.history.count() > 1 {
            items.push((Item::Versions, "copy", "Versions"));
        }
        items
    }

    /// What the menu says about questions.
    #[cfg(test)]
    pub(super) fn question_labels(&self, id: &str) -> Vec<&'static str> {
        self.question_items(id).into_iter().map(|(.., label)| label).collect()
    }

    /// Chooses a line of the open menu by its words.
    #[cfg(test)]
    pub(super) fn choose_in_menu(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        let card = self.card_menu.as_ref().and_then(|menu| self.index_of(&menu.card)).expect("a menu is open");
        let item = self.menu_items(card).into_iter().flatten().find(|(.., label)| *label == words).expect("the menu has this line").0;
        self.run_item(card, item, window, cx);
    }

    pub(super) fn run_item(&mut self, card: usize, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.cards[card].live().text_scale;
        match item {
            Item::Smaller => return self.set_text_size(card, size - 0.1, cx),
            Item::UsualSize => return self.set_text_size(card, 1., cx),
            Item::Larger => return self.set_text_size(card, size + 0.1, cx),
            _ => self.close_card_menu(window, cx),
        }
        match item {
            Item::Copy => {
                let id = self.cards[card].id.clone();
                self.copy_document(&id, false, cx);
            }
            Item::Rename => self.rename(card, window, cx),
            Item::Ask => drop(self.turn_into_question(card, None, window, cx)),
            Item::EditQuestion => self.edit_own_words(card, window, cx),
            Item::Again(scope) => {
                let id = self.cards[card].id.clone();
                self.rewrite(&id, scope, cx);
            }
            Item::Merge(scope) => self.merge(card, scope, cx),
            Item::Versions => self.toggle_versions(card, window, cx),
            Item::Pin => self.set_pinned(card, self.cards[card].pin.is_none(), window, cx),
            Item::Collapse(scope) => self.collapse(card, scope, cx),
            _ => self.remove_branch(card, window, cx),
        }
    }

    pub(super) fn card_menu_panel(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.card_menu.as_ref()?;
        let card = self.index_of(&menu.card)?;
        let theme = *cx.global::<Theme>();
        let opened_at = menu.opened_at;
        let size = |item, id: &'static str, label: &'static str, text: SharedString, width: f32, cx: &mut Context<Self>| {
            let (wash, bold) = (theme.highlight, theme.heading);
            let button = press(id, label, &theme).role(gpui::Role::MenuItem).justify_center().h(px(24.)).min_w(px(width)).px(px(5.)).rounded(px(6.));
            button.hover(move |row| row.bg(wash).text_color(bold)).child(text).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.run_item(card, item, window, cx)))
        };
        let percent = format!("{:.0}%", self.cards[card].live().text_scale * 100.);
        let sizes = div()
            .flex()
            .gap(px(2.))
            .text_size(px(12.))
            .font_weight(MEDIUM)
            .text_color(theme.dim)
            .child(size(Item::Smaller, "smaller", "Decrease text size", "A−".into(), 24., cx))
            .child(size(Item::UsualSize, "usual", "Reset text size to 100%", percent.into(), 44., cx))
            .child(size(Item::Larger, "larger", "Increase text size", "A+".into(), 24., cx));
        let mut panel = with_menu_keys(popover(&theme).id("card-menu"), &menu.focus)
            .role(gpui::Role::Menu)
            .aria_label("Card actions")
            .on_key_down(cx.listener(|canvas_view, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    canvas_view.close_card_menu(window, cx);
                    cx.stop_propagation();
                }
            }))
            // The press may be on the button of this menu, which closes it too.
            .on_mouse_down_out(cx.listener(move |_, _, window, cx| {
                cx.defer_in(window, move |canvas_view, window, cx| {
                    if canvas_view.card_menu.as_ref().is_some_and(|menu| menu.opened_at == opened_at) {
                        canvas_view.close_card_menu(window, cx);
                    }
                })
            }))
            .w(px(252.))
            .p(px(6.))
            .text_size(px(13.))
            .child(div().flex().items_center().justify_between().px(px(10.)).py(px(6.)).child("Text size").child(sizes));
        for group in self.menu_items(card) {
            panel = panel.child(line(&theme).mx(px(8.)));
            for (item, picture, label) in group {
                let (wash, color) = if item == Item::Delete { (theme.warn.opacity(0.12), theme.warn) } else { (theme.highlight, theme.heading) };
                let row = press(label, label, &theme).role(gpui::Role::MenuItem).gap(px(9.)).h(px(36.)).px(px(10.)).rounded(px(8.)).hover(move |row| row.bg(wash).text_color(color));
                panel = panel.child(row.child(icon(picture, 16., theme.dim)).child(label).on_click(cx.listener(move |canvas_view, _, window, cx| canvas_view.run_item(card, item, window, cx))));
            }
        }
        let place = anchored().attach(menu.button, Anchor::BottomRight).anchor(Anchor::TopRight).offset(point(px(0.), px(8.))).snap_to_window_with_margin(px(12.));
        Some(place.child(panel).into_any_element())
    }
}
