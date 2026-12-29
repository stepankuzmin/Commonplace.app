//! The menu of a card.

use super::{Canvas, card::HEAD, fold::{Scope, is_folded}, versions::Scope as Again};
use crate::{
    controls::{icon, line, popover, press, with_menu_keys},
    theme::Theme,
};
use gpui::{
    Anchor, AnyElement, Bounds, Context, FocusHandle, FontWeight, InteractiveElement, IntoElement, ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled, Window, anchored, div,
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
enum Item {
    Smaller,
    UsualSize,
    Larger,
    Copy,
    Rename,
    Ask,
    EditQuestion,
    Again(Again),
    Versions,
    Pin,
    Fold(Scope),
    Delete,
}

impl Canvas {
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
    fn menu_items(&self, card: usize) -> Vec<Vec<(Item, &'static str, &'static str)>> {
        let Some(book) = &self.book else { return vec![] };
        let card = &self.cards[card];
        let mut texts = vec![(Item::Copy, "copy", "Copy as Markdown"), (Item::Rename, "rename", "Rename")];
        if book.can_become_question(&card.id) {
            texts.push((Item::Ask, "question", "Convert to Ask"));
        }
        let pin = vec![(Item::Pin, "pin", if card.pin.is_some() { "Unpin window" } else { "Pin window" })];
        let word = |scope, folds, opens| if is_folded(book, &card.id, scope) { opens } else { folds };
        let mut folds = vec![(Item::Fold(Scope::Card), "fold-self", word(Scope::Card, "Collapse", "Expand"))];
        if book.children(&card.id).any(|child| !child.is_docked()) {
            folds.push((Item::Fold(Scope::Branch), "fold-branch", word(Scope::Branch, "Collapse branch", "Expand branch")));
            folds.push((Item::Fold(Scope::Children), "fold-children", word(Scope::Children, "Collapse children", "Expand children")));
        }
        let mut groups = vec![texts];
        groups.extend(Some(self.question_items(&card.id)).filter(|items| !items.is_empty()));
        groups.extend([pin, folds]);
        if !card.is_root {
            groups.push(vec![(Item::Delete, "delete", "Delete branch")]);
        }
        groups
    }

    /// What the menu offers for questions. The whole tree can also be asked again from its first document.
    fn question_items(&self, id: &str) -> Vec<(Item, &'static str, &'static str)> {
        let Some((book, node)) = self.book.as_ref().and_then(|book| Some((book, book.node(id)?))) else { return vec![] };
        let mut items = vec![];
        let tree = self.starts(id, Again::Tree);
        if node.is_ask() {
            items.extend([(Item::EditQuestion, "question", "Edit question"), (Item::Again(Again::One), "regenerate", "Regenerate")]);
            if book.below(id).iter().filter_map(|below| book.node(below)).any(|below| below.is_ask()) {
                items.push((Item::Again(Again::Branch), "fold-branch", "Regenerate branch"));
            }
            if self.starts(id, Again::Siblings).len() > 1 {
                items.push((Item::Again(Again::Siblings), "fold-children", "Regenerate siblings"));
            }
        }
        // From the only first question it is the same as its branch.
        if (node.is_ask() || id == book.root_id) && !tree.is_empty() && tree != [id] {
            items.push((Item::Again(Again::Tree), "tidy", "Regenerate tree"));
        }
        if node.history.count() > 1 {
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
        self.run_item(item, window, cx);
    }

    fn run_item(&mut self, item: Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.card_menu.as_ref().and_then(|menu| self.index_of(&menu.card)) else { return };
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
            Item::EditQuestion => drop(self.edit_question(card, window, cx)),
            Item::Again(scope) => {
                let id = self.cards[card].id.clone();
                self.regenerate(&id, scope, cx);
            }
            Item::Versions => self.toggle_versions(card, window, cx),
            Item::Pin => self.set_pinned(card, self.cards[card].pin.is_none(), window, cx),
            Item::Fold(scope) => self.fold(card, scope, cx),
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
            button.hover(move |row| row.bg(wash).text_color(bold)).child(text).on_click(cx.listener(move |canvas, _, window, cx| canvas.run_item(item, window, cx)))
        };
        let percent = format!("{:.0}%", self.cards[card].live().text_scale * 100.);
        let sizes = div()
            .flex()
            .gap(px(2.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.dim)
            .child(size(Item::Smaller, "smaller", "Decrease text size", "A−".into(), 24., cx))
            .child(size(Item::UsualSize, "usual", "Reset text size to 100%", percent.into(), 44., cx))
            .child(size(Item::Larger, "larger", "Increase text size", "A+".into(), 24., cx));
        let mut panel = with_menu_keys(popover(&theme).id("card-menu"), &menu.focus)
            .role(gpui::Role::Menu)
            .aria_label("Card actions")
            .on_key_down(cx.listener(|canvas, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    canvas.close_card_menu(window, cx);
                    cx.stop_propagation();
                }
            }))
            // The press may be on the button of this menu, which closes it too.
            .on_mouse_down_out(cx.listener(move |_, _, window, cx| {
                cx.defer_in(window, move |canvas, window, cx| {
                    if canvas.card_menu.as_ref().is_some_and(|menu| menu.opened_at == opened_at) {
                        canvas.close_card_menu(window, cx);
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
                panel = panel.child(row.child(icon(picture, 16., theme.dim)).child(label).on_click(cx.listener(move |canvas, _, window, cx| canvas.run_item(item, window, cx))));
            }
        }
        let place = anchored().attach(menu.button, Anchor::BottomRight).anchor(Anchor::TopRight).offset(point(px(0.), px(8.))).snap_to_window_with_margin(px(12.));
        Some(place.child(panel).into_any_element())
    }
}
