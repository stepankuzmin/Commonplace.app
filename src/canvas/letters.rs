//! Draws the letters of each zoom level ahead of time, a few per frame.
//!
//! Drawing a letter for the first time takes far longer than showing it again. When the zoom changes, every
//! letter is needed at a new size at once, which would miss frames. So a card keeps showing letters of
//! a size that is ready, slightly stretched apart, until all letters of the new size are ready too.

use super::card::EM;
use crate::{
    text::layout::{Letter, TextLayout},
    theme::Theme,
};
use gpui::{Bounds, ContentMask, Pixels, Window, point, px};
use rustc_hash::{FxHashMap, FxHashSet};
use std::time::{Duration, Instant};

/// Levels per doubling of the zoom. The size of letters is at most 0.6% off.
const FINE: f32 = 64.;
/// While the zoom changes, only every sixteenth level is used, so that levels are used again.
const COARSE: i32 = 16;
/// The share of a frame that drawing ahead may take.
const BUDGET: Duration = Duration::from_micros(1500);

/// Text smaller than this on the screen cannot be read.
const READABLE: f32 = 3.4;

pub type Level = i32;

/// The smallest zoom that shows letters. Below it, each line of text is a bar.
/// The number of letters on the screen grows with its area, so a large window switches to bars a little earlier.
/// That keeps the time to draw a frame about the same in every window.
pub fn readable_scale(width: f32, height: f32) -> f32 {
    (READABLE / EM).max((width * height / 26e6).sqrt())
}

pub fn level_for(scale: f32, is_changing: bool) -> Level {
    let level = (scale.log2() * FINE).round() as Level;
    if is_changing { (level as f32 / COARSE as f32).round() as Level * COARSE } else { level }
}

pub fn scale_of(level: Level) -> f32 {
    (level as f32 / FINE).exp2()
}

#[derive(Default)]
pub struct Letters {
    ready: FxHashMap<Level, FxHashSet<Letter>>,
    /// The level most texts were shown at last.
    last: Level,
}

/// The levels at which all letters of one text are known to be ready. Ready letters stay ready.
#[derive(Default, Debug)]
pub struct ReadyLevels(FxHashSet<Level>);

impl Letters {
    fn is_ready(&self, level: Level, text: &TextLayout, known: &mut ReadyLevels) -> bool {
        known.0.contains(&level) || (self.ready.get(&level).is_some_and(|ready| text.letters.iter().all(|letter| ready.contains(letter))) && known.0.insert(level))
    }

    /// The level to show a text at: the wanted one, or a close one that is ready.
    pub fn level(&mut self, wanted: Level, text: &TextLayout, known: &mut ReadyLevels) -> Option<Level> {
        let is_close = (self.last - wanted).abs() <= 2 * FINE as i32;
        let level = [wanted, self.last, wanted - COARSE, wanted + COARSE].into_iter().find(|level| (*level != self.last || is_close) && self.is_ready(*level, text, known))?;
        self.last = level;
        Some(level)
    }

    /// Notes that a text was drawn at a level, which made its letters ready.
    pub fn drew(&mut self, level: Level, text: &TextLayout, known: &mut ReadyLevels) {
        if known.0.insert(level) {
            self.ready.entry(level).or_default().extend(&text.letters);
        }
    }

    /// Draws missing letters where nobody sees them, until the time is up. Returns whether all are ready.
    pub fn prepare<'a>(&mut self, level: Level, texts: impl Iterator<Item = &'a TextLayout>, until: Instant, theme: &Theme, window: &mut Window) -> bool {
        let ready = self.ready.entry(level).or_default();
        let (scale, step) = (scale_of(level), 1. / (4. * window.scale_factor()));
        let nowhere = ContentMask { bounds: Bounds::<Pixels>::default() };
        window.with_content_mask(Some(nowhere), |window| {
            for text in texts {
                for letter in &text.letters {
                    if ready.contains(letter) {
                        continue;
                    }
                    if Instant::now() >= until {
                        return false;
                    }
                    // GPUI keeps four pictures of a letter, for four positions between two pixels.
                    for part in 0..4 {
                        let at = point(px(part as f32 * step), px(0.));
                        let _ = window.paint_glyph(at, letter.font, letter.id, px(f32::from_bits(letter.size) * scale), theme.ink(letter.ink));
                    }
                    ready.insert(*letter);
                }
            }
            true
        })
    }

    pub fn deadline() -> Instant {
        Instant::now() + BUDGET
    }

    /// The coarse levels around a zoom, closest first.
    pub fn neighbours(scale: f32, readable: f32) -> impl Iterator<Item = Level> {
        // From far away, the closest letters that will be needed are the smallest readable ones.
        let middle = level_for(scale.max(readable), true);
        (0..=4).flat_map(move |step| [middle - step * COARSE, middle + step * COARSE])
            .filter(move |level| (readable * 0.9..=super::camera::MAX_SCALE * 1.1).contains(&scale_of(*level)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_larger_window_shows_bars_at_a_larger_zoom() {
        assert!((readable_scale(1280., 800.) - 0.243).abs() < 0.001);
        assert!((readable_scale(2560., 1440.) - 0.3766).abs() < 0.001);
    }

    #[test]
    fn letters_have_the_right_size_when_the_zoom_rests() {
        assert_eq!(scale_of(level_for(1., false)), 1.);
        for step in 0..100 {
            let scale = 0.15 + step as f32 * 0.0235;
            assert!((scale_of(level_for(scale, false)) / scale - 1.).abs() < 0.006);
            assert!((scale_of(level_for(scale, true)) / scale - 1.).abs() < 0.1);
        }
    }
}
