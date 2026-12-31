//! Appearance, the canvas and pictures: the settings that are only a few switches.

use super::{Event, Sheet, row};
use crate::{
    canvas::card::{READING_FONT, WRITING_FONT, reading_scale},
    controls::{self, quiet, quiet_as},
    settings::{self, COLLAPSE_DELAY, COLLAPSE_DELAYS},
    theme::Theme,
};
use gpui::{Context, Div, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px};

const THEMES: [(&str, &str); 3] = [("light", "Light"), ("dark", "Dark"), ("system", "System")];

/// 300 seconds are `5 min`, and 90 are `90 s`.
fn time(seconds: u32) -> String {
    if seconds >= 60 && seconds.is_multiple_of(60) { format!("{} min", seconds / 60) } else { format!("{seconds} s") }
}

/// The next longer or shorter time in the list. A time of the person's own lies between two of them.
fn next_delay(now: u32, is_longer: bool) -> u32 {
    let next = if is_longer { COLLAPSE_DELAYS.into_iter().find(|delay| *delay > now) } else { COLLAPSE_DELAYS.into_iter().rfind(|delay| *delay < now) };
    next.unwrap_or(if is_longer { COLLAPSE_DELAYS[4] } else { COLLAPSE_DELAYS[0] })
}

struct Step {
    id: &'static str,
    label: &'static str,
    sign: &'static str,
    is_enabled: bool,
    value: u32,
}

impl Sheet {
    /// A value between two buttons. Reset stands before them, so that they never move.
    fn stepper(&self, value: String, steps: [Step; 2], reset: Option<u32>, choose: fn(&mut Sheet, u32, &mut Context<Sheet>), theme: &Theme, cx: &mut Context<Self>) -> Div {
        let [less, more] = steps.map(|step| {
            quiet_as(step.id, step.label, step.sign, theme)
                .min_w(px(28.))
                .px(px(6.))
                .when(!step.is_enabled, |button| button.opacity(0.4).cursor_default())
                .when(step.is_enabled, |button| button.on_click(cx.listener(move |sheet, _, _, cx| choose(sheet, step.value, cx))))
        });
        let reset = reset.map(|value| quiet("reset", "Reset", theme).on_click(cx.listener(move |sheet, _, _, cx| choose(sheet, value, cx))));
        div().flex().items_center().gap(px(2.)).children(reset).child(less).child(div().min_w(px(46.)).flex().justify_center().text_size(px(12.)).child(value)).child(more)
    }

    pub(super) fn appearance(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let saved = self.store.preferences().get("theme").and_then(|value| value.as_str()).unwrap_or("system").to_string();
        let sheet = cx.entity();
        let themes = controls::segments("theme", THEMES.map(|(name, label)| (label.into(), saved == name)), false, theme, move |index, _, cx| {
            sheet.update(cx, |sheet, cx| {
                sheet.set("theme", Some(THEMES[index].0), cx);
                cx.emit(Event::Theme);
            });
        });
        let percent = (reading_scale() * 100.).round() as u32;
        let steps = [
            Step { id: "smaller-reading", label: "Decrease reading size", sign: "A−", is_enabled: percent > 80, value: percent.saturating_sub(10).max(80) },
            Step { id: "larger-reading", label: "Increase reading size", sign: "A+", is_enabled: percent < 140, value: (percent + 10).min(140) },
        ];
        let choose = |sheet: &mut Sheet, percent: u32, cx: &mut Context<Sheet>| {
            let scale = percent as f32 / 100.;
            sheet.set("reading-scale", Some(&scale.to_string()), cx);
            cx.emit(Event::ReadingSize(scale));
        };
        let size = self.stepper(format!("{percent}%"), steps, (percent != 100).then_some(100), choose, theme, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(row("Theme", "", themes, theme))
            .child(row("Reading size", "Applies to every card.", size, theme))
            .child(row("Reading font", "For documents, answers and notes.", self.font_button(&READING_FONT, "Reading font", theme, cx), theme))
            .child(row("Writing font", "For text you write and edit.", self.font_button(&WRITING_FONT, "Writing font", theme, cx), theme))
    }

    pub(super) fn canvas(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let minimap = controls::switch("minimap", "Minimap", settings::shows_minimap(&self.store), theme)
            .debug_selector(|| "minimap-switch".into())
            .on_click(cx.listener(|sheet, _, _, cx| {
                sheet.keep(settings::toggle_minimap(&sheet.store), cx);
                cx.emit(Event::Minimap);
            }));
        let (is_on, delay) = settings::auto_collapse(&self.store);
        let toggle = controls::switch("auto-tidy", "Auto-collapse", is_on, theme).on_click(cx.listener(move |sheet, _, _, cx| {
            sheet.set("auto-tidy", (!is_on).then_some("on"), cx);
            cx.emit(Event::AutoCollapse);
        }));
        let steps = [
            Step { id: "sooner", label: "Shorter collapse delay", sign: "−", is_enabled: is_on && delay > COLLAPSE_DELAYS[0], value: next_delay(delay, false) },
            Step { id: "later", label: "Longer collapse delay", sign: "+", is_enabled: is_on && delay < COLLAPSE_DELAYS[4], value: next_delay(delay, true) },
        ];
        let choose = |sheet: &mut Sheet, delay: u32, cx: &mut Context<Sheet>| {
            sheet.set("auto-tidy-grace", Some(&delay.to_string()), cx);
            cx.emit(Event::AutoCollapse);
        };
        let after = self.stepper(time(delay), steps, (is_on && delay != COLLAPSE_DELAY).then_some(COLLAPSE_DELAY), choose, theme, cx);
        let file_setting = |key: &'static str, label: &'static str, detail: &'static str| {
            let enabled = settings::file_setting(&self.store, key);
            let toggle = controls::switch(key, label, enabled, theme)
                .debug_selector(move || key.into())
                .on_click(cx.listener(move |sheet, _, _, cx| sheet.set(key, (!enabled).then_some("on"), cx)));
            row(label, detail, toggle, theme)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(file_setting(settings::ASK_ON_CLOSE, "Ask to keep changes when closed", "Files save automatically. When closing a file, choose whether to keep or revert your changes."))
            .child(file_setting(settings::CLOSE_ON_QUIT, "Close when quitting", "Start with an empty window instead of reopening the last canvas."))
            .child(row("Minimap", "An overview of the canvas.", minimap, theme))
            .child(row("Auto-collapse", "Collapses branches you haven't used for a while.", toggle, theme))
            .child(row("Collapse after", "", after, theme).when(!is_on, |row| row.opacity(0.45)))
    }

    pub(super) fn images(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let is_on = settings::draws_images(&self.store);
        let toggle = controls::switch("ai-images", "Draw with Codex", is_on, theme).on_click(cx.listener(move |sheet, _, _, cx| sheet.set("ai-images", (!is_on).then_some("on"), cx)));
        let detail = "Agents can draw pictures with Codex. Each picture uses extra tokens. Codex must be installed and signed in.";
        row("Draw with Codex", detail, toggle, theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_before_auto_collapse_steps_through_the_list() {
        assert_eq!([30, 60, 90, 120, 600].map(time), ["30 s", "1 min", "90 s", "2 min", "10 min"]);
        assert_eq!([(120, true), (120, false), (90, true), (90, false), (600, true), (30, false)].map(|(now, longer)| next_delay(now, longer)), [300, 60, 120, 60, 600, 30]);
    }
}
