//! Appearance, the canvas and pictures: the settings that are only a few switches.

use super::{Event, Sheet, row};
use crate::{
    canvas::card::{READING_FONT, WRITING_FONT, reading_scale},
    controls::{self, quiet, quiet_as},
    settings::{self, TIDY_DELAY, TIDY_DELAYS},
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
    let next = if is_longer { TIDY_DELAYS.into_iter().find(|delay| *delay > now) } else { TIDY_DELAYS.into_iter().rfind(|delay| *delay < now) };
    next.unwrap_or(if is_longer { TIDY_DELAYS[4] } else { TIDY_DELAYS[0] })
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
            .child(row("Theme", "What the canvas follows.", themes, theme))
            .child(row("Reading size", "Scales every card; each can fine-tune.", size, theme))
            .child(row("Reading font", "For documents, answers and notes.", self.font_button(&READING_FONT, "Reading font", theme, cx), theme))
            .child(row("Writing font", "For everything you write and edit.", self.font_button(&WRITING_FONT, "Writing font", theme, cx), theme))
    }

    pub(super) fn canvas(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let minimap = controls::switch("minimap", "Minimap", settings::shows_minimap(&self.store), theme)
            .debug_selector(|| "minimap-switch".into())
            .on_click(cx.listener(|sheet, _, _, cx| {
                sheet.keep(settings::toggle_minimap(&sheet.store), cx);
                cx.emit(Event::Minimap);
            }));
        let (is_on, delay) = settings::auto_tidy(&self.store);
        let toggle = controls::switch("auto-tidy", "Auto-tidy", is_on, theme).on_click(cx.listener(move |sheet, _, _, cx| {
            sheet.set("auto-tidy", (!is_on).then_some("on"), cx);
            cx.emit(Event::AutoTidy);
        }));
        let steps = [
            Step { id: "sooner", label: "Shorter fold delay", sign: "−", is_enabled: is_on && delay > TIDY_DELAYS[0], value: next_delay(delay, false) },
            Step { id: "later", label: "Longer fold delay", sign: "+", is_enabled: is_on && delay < TIDY_DELAYS[4], value: next_delay(delay, true) },
        ];
        let choose = |sheet: &mut Sheet, delay: u32, cx: &mut Context<Sheet>| {
            sheet.set("auto-tidy-grace", Some(&delay.to_string()), cx);
            cx.emit(Event::AutoTidy);
        };
        let after = self.stepper(time(delay), steps, (is_on && delay != TIDY_DELAY).then_some(TIDY_DELAY), choose, theme, cx);
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(row("Minimap", "Shows all cards and the part of the canvas in view.", minimap, theme))
            .child(row("Auto-tidy", "Folds branches you've moved on from. Your current trail stays open.", toggle, theme))
            .child(row("Fold after", "", after, theme).when(!is_on, |row| row.opacity(0.45)))
    }

    pub(super) fn images(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let is_on = settings::draws_images(&self.store);
        let toggle = controls::switch("ai-images", "Draw with Codex", is_on, theme).on_click(cx.listener(move |sheet, _, _, cx| sheet.set("ai-images", (!is_on).then_some("on"), cx)));
        let detail = "When you ask for a picture, your agent can use Codex to draw it. Each picture costs extra tokens, so this is off by default. Install Codex and sign in to use it.";
        row("Draw with Codex", detail, toggle, theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_before_folding_steps_through_the_list() {
        assert_eq!([30, 60, 90, 120, 600].map(time), ["30 s", "1 min", "90 s", "2 min", "10 min"]);
        assert_eq!([(120, true), (120, false), (90, true), (90, false), (600, true), (30, false)].map(|(now, longer)| next_delay(now, longer)), [300, 60, 120, 60, 600, 30]);
    }
}
