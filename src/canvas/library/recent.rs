//! The files that were opened last, on a canvas without a book.

use super::Canvas;
use crate::{
    canvas::commands::Recent,
    controls::{self, press},
    theme::Theme,
};
use gpui::{AnyElement, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, div, px};
use jiff::Timestamp;
use std::path::PathBuf;

/// How long ago something changed, as the original says it.
pub(in crate::canvas) fn ago(updated_at: &str, now: Timestamp) -> String {
    let Ok(at) = updated_at.parse::<Timestamp>() else { return "Updated at an unknown time".into() };
    let seconds = (now.as_second() - at.as_second()).max(0);
    let units = [(60, 1, "second"), (3600, 60, "minute"), (86_400, 3600, "hour"), (2_592_000, 86_400, "day"), (31_536_000, 2_592_000, "month")];
    let (_, length, unit) = units.into_iter().find(|(limit, ..)| seconds < *limit).unwrap_or((0, 31_536_000, "year"));
    match ((seconds as f64 / length as f64).round() as i64, unit) {
        (0, "second") => "Updated now".into(),
        (1, "day") => "Updated yesterday".into(),
        (1, "month" | "year") => format!("Updated last {unit}"),
        (1, _) => format!("Updated 1 {unit} ago"),
        (count, _) => format!("Updated {count} {unit}s ago"),
    }
}

/// A few are enough here. The File menu has more.
const SHOWN: usize = 5;

impl Canvas {
    pub(super) fn recent_files(&self, theme: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let files = cx.try_global::<Recent>()?.0.clone();
        if files.is_empty() {
            return None;
        }
        let rows = files.iter().take(SHOWN).enumerate().map(|(at, file)| self.recent_file(at, file.clone(), theme, cx));
        Some(div().id("recent").role(gpui::Role::List).aria_label("Recent files").mt(px(16.)).w(px(280.)).flex().flex_col().children(rows).into_any_element())
    }

    fn recent_file(&self, at: usize, file: PathBuf, theme: &Theme, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let changed = file.metadata().and_then(|file| file.modified()).ok().and_then(|at| Timestamp::try_from(at).ok());
        let changed = ago(&changed.map(|at| at.to_string()).unwrap_or_default(), Timestamp::now());
        let hover = theme.highlight;
        press(("recent", at), name.clone(), theme)
            .justify_between()
            .gap(px(12.))
            .h(px(32.))
            .px(px(10.))
            .rounded(px(8.))
            .hover(move |style| style.bg(hover))
            .tooltip(controls::tip(file.display().to_string()))
            .child(div().min_w_0().truncate().font_weight(FontWeight::MEDIUM).text_color(theme.heading).child(name))
            .child(div().flex_none().text_size(px(11.)).text_color(theme.faint).child(changed))
            .on_click(cx.listener(move |canvas, _, window, cx| canvas.open_path(file.clone(), window, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_told_as_in_the_original() {
        let now: Timestamp = "2026-06-15T12:00:00Z".parse().unwrap();
        let told = ["2026-06-15T12:00:00Z", "2026-06-15T11:59:30Z", "2026-06-15T11:59:00Z", "2026-06-15T09:00:00.123Z", "2026-06-14T10:00:00Z", "2026-06-10T12:00:00Z", "2026-05-10T12:00:00Z", "2023-06-10T12:00:00Z", "?"];
        let expected = ["now", "30 seconds ago", "1 minute ago", "3 hours ago", "yesterday", "5 days ago", "last month", "3 years ago", "at an unknown time"];
        assert_eq!(told.map(|at| ago(at, now)), expected.map(|words| format!("Updated {words}")));
    }
}
