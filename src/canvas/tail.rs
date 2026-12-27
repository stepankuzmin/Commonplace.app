//! Paints what a card shows while its answer arrives, and when there is none.

use super::{
    Canvas,
    camera::Rect,
    card::{Card, INSET, RETRY, Tail},
};
use crate::theme::Theme;
use gpui::{App, BorderStyle, FontWeight, Hsla, SharedString, TextAlign, TextRun, Window, fill, font, px, quad};
use std::time::Duration;

const BREATH: f32 = 1.15;

/// How long someone has waited. The first seconds are not worth a number.
pub fn waited(time: Duration) -> String {
    match time.as_secs() {
        0..3 => String::new(),
        seconds @ 3..60 => format!("{seconds}s"),
        seconds => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

impl Canvas {
    /// Whether an answer is arriving on the screen. Its caret moves, so every frame is new.
    pub(super) fn is_writing_visible(&self) -> bool {
        let visible = self.visible();
        self.cards.iter().any(|card| matches!(card.tail, Tail::Writing(_)) && card.body().intersects(&visible))
    }

    /// Paints words of the app at a place on the canvas and returns how wide they are there.
    fn paint_words(&self, words: impl Into<SharedString>, (x, y): (f32, f32), size: f32, line: f32, color: Hsla, window: &mut Window, cx: &mut App) -> f32 {
        let words = words.into();
        let mut face = font(".SystemUIFont");
        face.weight = FontWeight::MEDIUM;
        let run = TextRun { len: words.len(), font: face, color, background_color: None, underline: None, strikethrough: None };
        let scale = self.camera.scale;
        let shaped = window.text_system().shape_line(words, px(size * scale), &[run], None);
        let width = f32::from(shaped.width()) / scale;
        // Words that cannot be drawn leave a gap, as letters do everywhere else.
        let _ = shaped.paint(self.place(x, y), px(line * scale), TextAlign::Left, None, window, cx);
        width
    }

    pub(super) fn paint_tail(&self, card: &Card, theme: &Theme, window: &mut Window, cx: &mut App) {
        let (x, y) = card.tail_origin();
        // Words this small cannot be read. The skeleton still shows that something is to come.
        let has_words = self.camera.scale >= 0.3;
        match &card.tail {
            Tail::None => {}
            Tail::Writing(since) => {
                let phase = since.elapsed().as_secs_f32();
                if has_words {
                    let label = if card.is_empty() { "Thinking" } else { "Writing" };
                    let width = self.paint_words(label, (x, y), 12., 22., theme.dim, window, cx);
                    self.paint_words(waited(since.elapsed()), (x + width + 9., y), 11., 22., theme.faint, window, cx);
                    if let Some(stop) = card.stop() {
                        self.paint_words("Stop", (stop.x + 12., stop.y), 12., 22., theme.accent, window, cx);
                    }
                }
                if card.is_empty() {
                    let width = card.w - INSET.0 - INSET.1;
                    for (line, share) in [0.96, 0.88, 0.93, 0.61].into_iter().enumerate() {
                        let bar = Rect { x, y: y + 36. + line as f32 * 18.2, w: width * share, h: 8.1 };
                        window.paint_quad(quad(self.place_rect(bar), px(3. * self.camera.scale), theme.skeleton, px(0.), theme.skeleton, BorderStyle::Solid));
                    }
                } else if let Some(line) = card.layout.lines.last() {
                    let (text_x, text_y) = card.text_origin();
                    let em = super::card::EM * card.text_scale;
                    let strength = 0.48 + 0.32 * (phase / BREATH * std::f32::consts::TAU).cos();
                    let caret = Rect { x: text_x + line.x + line.width + 3., y: text_y + line.y + (line.height - 0.92 * em) / 2., w: 0.5 * em, h: 0.92 * em };
                    window.paint_quad(quad(self.place_rect(caret), px(2. * self.camera.scale), theme.accent.opacity(strength), px(0.), theme.accent, BorderStyle::Solid));
                }
            }
            Tail::Unanswered(reason) => {
                if !has_words {
                    return;
                }
                // The reason was laid out when it was set, because it can be several lines long.
                let mut line_y = y;
                for line in &reason.lines {
                    self.paint_words(reason.document.text[line.range.clone()].trim_end().to_string(), (x, line_y), 12., line.height, theme.dim, window, cx);
                    line_y += line.height;
                }
                if let Some(retry) = card.retry() {
                    let area = self.place_rect(retry);
                    window.paint_quad(fill(area, theme.highlight).corner_radii(px(8. * self.camera.scale)));
                    self.paint_words("Retry", (retry.x + 13., retry.y), 12., RETRY, theme.accent, window, cx);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_is_shown_in_seconds_and_minutes() {
        assert_eq!([2, 3, 59, 125].map(|seconds| waited(Duration::from_secs(seconds))), ["", "3s", "59s", "2m 5s"]);
    }
}
