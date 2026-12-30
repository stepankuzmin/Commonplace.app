//! The two menus of the taskbar: what leaves the app, and what the app is.

use super::{Canvas, library::Menu};
use crate::{
    controls::{self, menu_item},
    book::{Book, shorten},
    settings::questions::Questions,
    theme::Theme,
};
use gpui::{AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, StatefulInteractiveElement, Styled, Window, div, px};

fn markdown(book: &Book, id: &str, trail: bool, questions: &Questions) -> String {
    let path = if trail { book.lineage(id) } else { book.node(id).into_iter().collect() };
    let parts = path.iter().enumerate().map(|(depth, node)| {
        let title = if node.title.is_empty() { "Untitled" } else { &node.title };
        let text = |name: &str| node.origin[name].as_str().filter(|text| !text.is_empty());
        let selected = text("selected_text");
        let quick = text("lens").map(|key| questions.find(selected.is_some(), key).map_or(key, |question| &question.label));
        let ask = quick.into_iter().chain(text("question")).collect::<Vec<_>>().join(" — ");
        let origin = match (selected, ask.is_empty()) {
            (Some(selected), true) => format!("> Asked about: “{selected}”\n\n"),
            (Some(selected), false) => format!("> Asked about: “{selected}” — {ask}\n\n"),
            (None, true) => String::new(),
            (None, false) => format!("> Follow-up — {ask}\n\n"),
        };
        let body = node.markdown.trim();
        let body = if body.is_empty() { "_(still being written)_" } else { body };
        format!("{} {title}\n\n{origin}{body}\n", "#".repeat(1 + depth.min(3)))
    });
    parts.collect::<Vec<_>>().join("\n---\n\n")
}

impl Canvas {
    /// Copies a document, or the trail of documents that leads to it.
    pub(in crate::canvas) fn copy_document(&mut self, id: &str, trail: bool, cx: &mut Context<Self>) {
        let Some(book) = &self.book else { return };
        let count = book.lineage(id).len();
        let message = match (trail, count) {
            (true, 1) => "Copied this document as Markdown".to_string(),
            (true, _) => format!("Copied the trail with {count} documents"),
            (false, _) => format!("Copied “{}” as Markdown", shorten(book.node(id).map(|node| node.title.as_str()).filter(|title| !title.is_empty()).unwrap_or("Untitled"), 40)),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(markdown(book, id, trail, cx.global::<Questions>())));
        self.show_toast(message, cx);
    }

    pub(super) fn copy_at_hand(&mut self, trail: bool, cx: &mut Context<Self>) {
        if let Some(card) = self.card_at_hand() {
            self.copy_document(&self.cards[card].id.clone(), trail, cx);
        }
    }

    pub(super) fn toggle_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some_and(|(open, _)| open == menu) {
            self.give_back(None, window, cx);
        } else {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.menu = Some((menu, focus));
        }
        cx.notify();
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            self.give_back(None, window, cx);
            cx.notify();
        }
    }

    pub(super) fn open_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (menu, focus) = self.menu.as_ref()?;
        let theme = *cx.global::<Theme>();
        let body = controls::with_menu_keys(controls::popover(&theme).id("menu"), focus)
            .role(gpui::Role::Menu)
            .p(px(6.))
            .on_action(cx.listener(|canvas, _: &controls::Close, window, cx| canvas.close_menu(window, cx)))
            .flex()
            .flex_col();
        let item = |id: &'static str, label: &'static str, picture: Option<&'static str>, action: fn(&mut Canvas, &mut Window, &mut Context<Canvas>)| {
            menu_item(id, label, picture, &theme).on_click(cx.listener(move |canvas, _, window, cx| {
                canvas.close_menu(window, cx);
                action(canvas, window, cx);
            }))
        };
        let body = match menu {
            Menu::Share => body
                .aria_label("Share")
                .w(px(272.))
                .child(item("copy-trail", "Copy trail as Markdown", Some("trail"), |canvas, _, cx| canvas.copy_at_hand(true, cx)))
                .child(item("copy-document", "Copy document as Markdown", Some("copy"), |canvas, _, cx| canvas.copy_at_hand(false, cx)))
                .child(controls::line(&theme).mx(px(8.)))
                .child(item("save-as", "Save as…", Some("download"), |canvas, window, cx| canvas.save_book_as(window, cx))),
            Menu::Project => {
                let words = div().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(theme.heading).child("Commonplace")).child(div().text_size(px(10.)).text_color(theme.dim).child("Open source · MIT"));
                body.aria_label("Commonplace project")
                    .w(px(264.))
                    .child(div().flex().items_center().gap(px(10.)).px(px(10.)).pt(px(8.)).pb(px(12.)).child(controls::icon("mark", 20., theme.heading)).child(words))
                    .child(item("about", "About Commonplace", None, |_, _, _| crate::menu_bar::about()))
                    .child(item("github", "The original on GitHub", None, |_, _, cx| cx.open_url(crate::menu_bar::PROJECT)).child(div().flex_1()).child(div().text_size(px(10.)).text_color(theme.faint).child("↗")))
            }
        };
        let place = div().absolute().top(px(60.)).on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(body);
        let place = if *menu == Menu::Share { place.right(px(14.)) } else { place.left(px(14.)) };
        // A click beside the menu closes it and does nothing else.
        Some(div().absolute().inset_0().occlude().on_mouse_down(MouseButton::Left, cx.listener(|canvas, _, window, cx| canvas.close_menu(window, cx))).child(place).into_any_element())
    }
}

#[test]
fn a_copied_trail_keeps_headings_quotes_and_the_persons_own_labels() {
    use crate::book::Ask;
    let mut book = Book::new("One", "First", None);
    let ask = Ask { node_id: "two".into(), parent_id: Some(book.root_id.clone()), selected_text: "First".into(), question: "Why?".into(), lens: Some("eli5".into()), ..Default::default() };
    book.ask(ask, "now").unwrap();
    let mut questions = Questions::default();
    questions.edit(true, "eli5", "Simply", "Explain.");
    let title = book.node("two").unwrap().title.clone();
    assert_eq!(markdown(&book, "two", true, &questions), format!("# One\n\nFirst\n\n---\n\n## {title}\n\n> Asked about: “First” — Simply — Why?\n\n_(still being written)_\n"));
    assert!(markdown(&book, "two", false, &questions).starts_with(&format!("# {title}\n")));
}
