//! Shows the first input after a pause as fast as every other input.
//!
//! GPUI stops its display timer when nothing changes. After that, the first change waits for the timer to start again,
//! which takes one to three refreshes. So the first input draws right away, and the timer keeps running for a while.

use super::Canvas;
use gpui::{Context, Window};
use objc2::{msg_send, runtime::AnyObject};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::{Duration, Instant};

const AWAKE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Wake {
    until: Option<Instant>,
}

impl Canvas {
    /// Every input calls this.
    pub(super) fn stay_awake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_awake = self.wake.until.replace(Instant::now() + AWAKE).is_some();
        if !was_awake {
            draw_now(window);
            keep_ticking(window, cx);
        }
    }
}

fn keep_ticking(window: &mut Window, cx: &mut Context<Canvas>) {
    // Waiting for the next frame keeps the timer running. It draws nothing by itself.
    cx.on_next_frame(window, |canvas, window, cx| {
        if canvas.wake.until.is_some_and(|until| until > Instant::now()) {
            keep_ticking(window, cx);
        } else {
            canvas.wake.until = None;
        }
    });
}

/// Asks AppKit to draw the window at the end of this turn of the event loop.
fn draw_now(window: &Window) {
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return };
    // SAFETY: The handle holds the live view of this window, and windows are used on the main thread only.
    unsafe {
        let view: &AnyObject = handle.ns_view.cast().as_ref();
        let _: () = msg_send![view, setNeedsDisplay: true];
    }
}
