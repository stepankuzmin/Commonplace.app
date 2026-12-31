//! After input stops, draw for one second, then keep the display timer running for one more second.
//! That lets a new gesture start on a display tick without forcing an extra draw between ticks.

use super::{CanvasView, pace};
use crate::window::layer;
use gpui::{Context, Window};
use std::time::{Duration, Instant};

pub(super) const AWAKE: Duration = Duration::from_secs(1);

impl CanvasView {
    /// Every input calls this.
    pub(super) fn stay_awake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.awake_until.replace(Instant::now() + AWAKE).is_none() {
            cx.notify();
            self.show_next_frame(0, window, cx);
        }
    }

    /// `shown` counts the frames since the pause.
    fn show_next_frame(&mut self, shown: usize, window: &mut Window, cx: &mut Context<Self>) {
        let last_input = self.awake_until;
        cx.on_next_frame(window, move |canvas_view, window, cx| {
            let Some(until) = canvas_view.awake_until else { return };
            let now = Instant::now();
            if until > now {
                if shown == 1 && let Some(layer) = layer(window) {
                    pace::second_frame_begins(&layer, canvas_view.awake_until == last_input);
                }
                cx.notify();
                canvas_view.show_next_frame(shown + 1, window, cx);
            } else if until + AWAKE > now {
                // Keep receiving display ticks without repainting. Input can use the next tick directly.
                canvas_view.show_next_frame(0, window, cx);
            } else {
                canvas_view.awake_until = None;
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
