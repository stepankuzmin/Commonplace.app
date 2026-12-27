//! Keeps showing frames for a moment after each input, so that the next one appears without delay.
//!
//! After a pause, macOS drops the first frame an app presents, and the input shows up one refresh later.
//! The pointer nearly always moves before a scroll, a pinch or a click, so by then frames are flowing again.

use super::Canvas;
use gpui::{Context, Window};
use std::time::{Duration, Instant};

const AWAKE: Duration = Duration::from_secs(1);

impl Canvas {
    /// Every input calls this.
    pub(super) fn stay_awake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awake_until.replace(Instant::now() + AWAKE).is_none() {
            show_next_frame(window, cx);
        }
    }
}

fn show_next_frame(window: &mut Window, cx: &mut Context<Canvas>) {
    cx.notify();
    cx.on_next_frame(window, |canvas, window, cx| {
        if canvas.awake_until.is_some_and(|until| until > Instant::now()) {
            show_next_frame(window, cx);
        } else {
            canvas.awake_until = None;
        }
    });
}
