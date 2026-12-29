//! Keeps showing frames for a moment after each input, so that the next one appears without delay.
//!
//! After a pause, macOS drops the first frame an app presents, and the input shows up one refresh later. So that frame is
//! drawn at once, without waiting for the display timer to start.
//! The pointer nearly always moves before a scroll, a pinch or a click, so by then frames are flowing again.

use super::{Canvas, pace};
use crate::window::{draw_now, layer};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

pub(super) const AWAKE: Duration = Duration::from_secs(1);

impl Canvas {
    /// Every input calls this.
    pub(super) fn stay_awake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awake_until.replace(Instant::now() + AWAKE).is_none() {
            draw_now(window);
            self.show_next_frame(0, window, cx);
        }
    }

    /// `shown` counts the frames since the pause.
    fn show_next_frame(&mut self, shown: usize, window: &mut Window, cx: &mut Context<Self>) {
        let last_input = self.awake_until;
        cx.notify();
        cx.on_next_frame(window, move |canvas, window, cx| {
            if canvas.awake_until.is_some_and(|until| until > Instant::now()) {
                if let (1, Some(layer)) = (shown, layer(window)) {
                    pace::second_frame_begins(&layer, canvas.awake_until == last_input);
                }
                canvas.show_next_frame(shown + 1, window, cx);
            } else {
                canvas.awake_until = None;
            }
        });
    }

    /// Every frame starts with this. While frames keep coming, one that is late does not hold up the others.
    pub(super) fn pace(&self, window: &Window, cx: &mut Context<Self>) {
        const SOON: Duration = Duration::from_millis(100);
        if let Some(refresh) = window.refresh_interval(cx) {
            pace::frame_begins(refresh.as_secs_f64(), self.awake_until.is_some_and(|until| until > Instant::now() + SOON));
        }
    }
}
