//! Paints what stands below a text while its answer arrives, and when there is none.

use super::{
    BUTTONS,
    camera::Rect,
    card::{BOX, BOX_TITLE, RETRY, Tail},
    view::TextView,
};
use crate::{motion::hop, theme::Theme};
use gpui::{App, BorderStyle, Bounds, FontWeight, Hsla, Pixels, Point, SharedString, TextAlign, TextRun, TransformationMatrix, Window, bounds, fill, font, point, px, quad, size};
use std::time::Duration;

const BREATH: f32 = 1.15;

/// How long someone has waited. The first seconds are not worth a number.
fn waited(time: Duration) -> String {
    match time.as_secs() {
        0..3 => String::new(),
        seconds @ 3..60 => format!("{seconds}s"),
        seconds => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

/// Paints a small label of the app in capitals.
pub(super) fn paint_label(label: &'static str, at: Point<Pixels>, color: Hsla, window: &mut Window, cx: &mut App) {
    TailPainter { origin: at, width: 0., scale: 1., theme: *cx.global::<Theme>() }.words(label, (0., 0.), 10., 18., color, window, cx);
}

/// Where the tail starts in the window, how wide the text is, and the zoom.
pub(super) struct TailPainter {
    pub origin: Point<Pixels>,
    pub width: f32,
    pub scale: f32,
    pub theme: Theme,
}

impl TailPainter {
    fn place(&self, rect: Rect) -> Bounds<Pixels> {
        bounds(self.origin + point(px(rect.x * self.scale), px(rect.y * self.scale)), size(px(rect.w * self.scale), px(rect.h * self.scale)))
    }

    /// Paints words of the app and returns how wide they are.
    pub(super) fn words(&self, words: impl Into<SharedString>, at: (f32, f32), size: f32, line: f32, color: Hsla, window: &mut Window, cx: &mut App) -> f32 {
        self.words_in(FontWeight::MEDIUM, words.into(), at, size, line, color, window, cx)
    }

    fn bold(&self, words: &'static str, at: (f32, f32), size: f32, line: f32, color: Hsla, window: &mut Window, cx: &mut App) {
        self.words_in(FontWeight::BOLD, words.into(), at, size, line, color, window, cx);
    }

    #[allow(clippy::too_many_arguments)]
    fn words_in(&self, weight: FontWeight, words: SharedString, (x, y): (f32, f32), size: f32, line: f32, color: Hsla, window: &mut Window, cx: &mut App) -> f32 {
        let mut face = font(".SystemUIFont");
        face.weight = weight;
        let run = TextRun { len: words.len(), font: face, color, background_color: None, underline: None, strikethrough: None };
        let shaped = window.text_system().shape_line(words, px(size * self.scale), &[run], None);
        let width = f32::from(shaped.width()) / self.scale;
        // Words that cannot be drawn leave a gap, as letters do everywhere else.
        let _ = shaped.paint(self.place(Rect { x, y, w: 0., h: 0. }).origin, px(line * self.scale), TextAlign::Left, None, window, cx);
        width
    }

    /// The rabbit that hops in front of the words while there is no answer yet.
    fn rabbit(&self, time: Duration, window: &mut Window, cx: &mut App) {
        const HOP: f32 = 1.45;
        let (rise, stretch) = hop(time.as_secs_f32() / HOP % 1.);
        let place = self.place(Rect { x: 1., y: 1. - rise, w: 20., h: 20. });
        let feet = point(place.center().x, place.bottom()).scale(window.scale_factor());
        let turn = TransformationMatrix::unit().translate(feet).scale(size(1., stretch)).translate(point(-feet.x, -feet.y));
        let _ = window.paint_svg(place, "bunny".into(), None, turn, self.theme.dim, cx);
    }

    pub fn paint(&self, tail: &Tail, is_empty: bool, window: &mut Window, cx: &mut App) {
        // Words this small cannot be read. The skeleton still shows that something is to come.
        let has_words = self.scale >= BUTTONS;
        let theme = &self.theme;
        match tail {
            Tail::None => {}
            Tail::Writing(since) | Tail::Agent { since, .. } => {
                let left = if is_empty { 31. } else { 0. };
                if is_empty {
                    let hops = !matches!(tail, Tail::Agent { is_away: true, .. }) && !cx.reduce_motion();
                    self.rabbit(if hops { since.elapsed() } else { Duration::ZERO }, window, cx);
                }
                if has_words {
                    let (words, color) = match tail {
                        Tail::Agent { words, is_away, .. } => (*words, if *is_away { theme.faint } else { theme.dim }),
                        _ => (if is_empty { "Thinking" } else { "Writing" }, theme.dim),
                    };
                    let width = left + self.words(words, (left, 0.), 12., 22., color, window, cx);
                    self.words(waited(since.elapsed()), (width + 9., 0.), 11., 22., theme.faint, window, cx);
                    if let Some(stop) = tail.button(self.width) {
                        self.words("Stop", (stop.x + 12., stop.y), 12., 22., theme.accent, window, cx);
                    }
                }
                if is_empty {
                    for (line, share) in [0.96, 0.88, 0.93, 0.61].into_iter().enumerate() {
                        let bar = self.place(Rect { x: 0., y: 36. + line as f32 * 18.2, w: self.width * share, h: 8.1 });
                        window.paint_quad(quad(bar, px(3. * self.scale), theme.skeleton, px(0.), theme.skeleton, BorderStyle::Solid));
                    }
                }
            }
            Tail::Unanswered(reason) if has_words => {
                let mut y = 0.;
                for line in &reason.lines {
                    self.words(reason.document.text[line.range.clone()].trim_end().to_string(), (0., y), 12., line.height, theme.dim, window, cx);
                    y += line.height;
                }
                let retry = tail.button(self.width).expect("a question without an answer can be asked again");
                window.paint_quad(fill(self.place(retry), theme.highlight).corner_radii(px(8. * self.scale)));
                self.words("Retry", (retry.x + 13., retry.y), 12., RETRY, theme.accent, window, cx);
            }
            Tail::Failed(reason) => {
                let edge = px(self.scale.max(0.5));
                let frame = self.place(Rect { x: 0., y: 0., w: self.width, h: tail.height(true) });
                window.paint_quad(quad(frame, px(8. * self.scale), theme.warn.opacity(0.1), edge, theme.warn, BorderStyle::Solid));
                let retry = tail.button(self.width).expect("a failed question can be asked again");
                window.paint_quad(quad(self.place(retry), px(6. * self.scale), theme.bar, edge, theme.border, BorderStyle::Solid));
                if has_words {
                    self.bold("Provider request failed", (BOX, BOX), 13., 16., theme.heading, window, cx);
                    let mut y = BOX + BOX_TITLE;
                    for line in &reason.lines {
                        self.words(reason.document.text[line.range.clone()].trim_end().to_string(), (BOX, y), 13., line.height, theme.text, window, cx);
                        y += line.height;
                    }
                    self.bold("Retry", (retry.x + 12., retry.y), 13., retry.h, theme.text, window, cx);
                }
            }
            Tail::Unanswered(_) => {}
        }
    }
}

/// The caret that breathes at the end of a text that is still being written.
pub(super) fn paint_caret(view: &TextView, since: std::time::Instant, em: f32, moves: bool, theme: &Theme, window: &mut Window) {
    let Some(line) = view.layout.lines.last() else { return };
    let phase = if moves { since.elapsed().as_secs_f32() / BREATH } else { 0. };
    let color = theme.accent.opacity(0.48 + 0.32 * (phase * std::f32::consts::TAU).cos());
    let at = view.origin + point(px((line.x + line.width + 3.) * view.scale), px((line.y + (line.height - 0.92 * em) / 2.) * view.scale));
    let area = bounds(at, size(px(0.5 * em * view.scale), px(0.92 * em * view.scale)));
    window.paint_quad(quad(area, px(2. * view.scale), color, px(0.), color, BorderStyle::Solid));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_is_shown_in_seconds_and_minutes() {
        assert_eq!([2, 3, 59, 125].map(|seconds| waited(Duration::from_secs(seconds))), ["", "3s", "59s", "2m 5s"]);
    }
}
