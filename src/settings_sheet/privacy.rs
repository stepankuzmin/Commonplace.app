//! What may go to the web, and whether the app asks first.

use super::{Sheet, row};
use crate::{
    controls,
    settings::access::{self, Access, Kind},
    theme::Theme,
};
use gpui::{Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, px};

const ROWS: [(Kind, &str, &str, &str); 2] = [
    (Kind::Search, "web-search", "Web search", "Includes reading web pages."),
    (Kind::Images, "web-images", "Web images", ""),
];

impl Sheet {
    pub(super) fn privacy(&self, theme: &Theme, cx: &Context<Self>) -> Div {
        let access = Access::of(cx);
        let rows = ROWS.map(|(kind, id, label, detail)| {
            let is_allowed = access.allows(kind);
            let choices = [("Ask".into(), !is_allowed), ("Allow until I quit".into(), is_allowed)];
            // The change reaches every window, and this sheet is drawn again with its own.
            let choice = controls::segments(id, choices, false, theme, move |index, _, cx| access::set(kind, index == 1, cx));
            // Both rows have the same choices, so a screen reader needs the name of the row.
            row(label, detail, choice.id(id).role(gpui::Role::RadioGroup).aria_label(label), theme)
        });
        div().flex().flex_col().gap(px(8.)).children(rows)
    }
}
