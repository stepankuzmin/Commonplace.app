//! How things move and fade, as in the original.

use std::time::{Duration, Instant};

/// Keeps the canvas in step with macOS after GPUI reads Reduce Motion at startup.
pub fn follow_system(cx: &mut gpui::App) {
    use block2::RcBlock;
    use futures::{StreamExt, channel::mpsc};
    use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};

    let center = NSWorkspace::sharedWorkspace().notificationCenter();
    let (changed, mut changes) = mpsc::unbounded();
    let send = RcBlock::new(move |_| {
        let _ = changed.unbounded_send(());
    });
    // SAFETY: The callback only sends to a thread-safe channel. It makes no AppKit or GPUI calls.
    let observer = unsafe { center.addObserverForName_object_queue_usingBlock(Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification), None, None, &send) };
    cx.spawn(async move |cx| {
        while changes.next().await.is_some() {
            cx.update(gpui_base::apply_system_reduce_motion);
        }
    })
    .detach();
    cx.on_app_quit(move |_| {
        // SAFETY: This is the observer returned by this notification center.
        unsafe { center.removeObserver((*observer).as_ref()) };
        async {}
    })
    .detach();
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at `x`.
fn bezier((x1, y1, x2, y2): (f32, f32, f32, f32), x: f32) -> f32 {
    let at = |t: f32, a: f32, b: f32| 3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t;
    let (mut low, mut high) = (0., 1.);
    for _ in 0..16 {
        let middle = (low + high) / 2.;
        if at(middle, x1, x2) < x { low = middle } else { high = middle }
    }
    at(low, y1, y2)
}

/// Fast at first, then slower.
pub fn ease_out(share: f32) -> f32 {
    bezier((0.23, 1., 0.32, 1.), share.clamp(0., 1.))
}

/// Slow at both ends.
pub fn ease_in_out(share: f32) -> f32 {
    bezier((0.77, 0., 0.175, 1.), share.clamp(0., 1.))
}

/// The movement of the reader out of its card and back into it.
pub fn flight(share: f32) -> f32 {
    bezier((0.4, 0., 0.2, 1.), share.clamp(0., 1.))
}

/// How high something that hops is at a share of its hop, in pixels, and how tall it is drawn.
pub fn hop(share: f32) -> (f32, f32) {
    let step = |from: f32, to: f32, curve| bezier(curve, ((share - from) / (to - from)).clamp(0., 1.));
    match share {
        ..0.18 => {
            let up = step(0., 0.18, (0.24, 0.72, 0.22, 1.));
            (3. * up, 1. + 0.02 * up)
        }
        ..0.34 => {
            let down = step(0.18, 0.34, (0.42, 0., 0.65, 0.34));
            (3. * (1. - down), 1.02 - 0.1 * down)
        }
        _ => (0., 0.92 + 0.08 * step(0.34, 0.42, (0.2, 0.8, 0.2, 1.))),
    }
}

/// The usual curve of a web page, for colors and for what appears and goes away.
fn ease(share: f32) -> f32 {
    bezier((0.25, 0.1, 0.25, 1.), share.clamp(0., 1.))
}

/// Something that appears or goes away. If it turns round half way, it goes back from there.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    is_on: bool,
    since: Option<Instant>,
    time: Duration,
}

impl Fade {
    pub fn new(is_on: bool, time: Duration) -> Fade {
        Fade { is_on, since: None, time }
    }

    fn share(&self) -> f32 {
        self.since.map_or(1., |since| (since.elapsed().as_secs_f32() / self.time.as_secs_f32()).min(1.))
    }

    pub fn set(&mut self, is_on: bool, moves: bool) {
        if self.is_on != is_on {
            self.since = moves.then(|| Instant::now() - self.time.mul_f32(1. - self.share()));
            self.is_on = is_on;
        }
    }

    /// 0 when nothing can be seen, and 1 when all of it can.
    pub fn amount(&self) -> f32 {
        if self.is_on { ease(self.share()) } else { 1. - ease(self.share()) }
    }

    pub fn is_moving(&self) -> bool {
        self.share() < 1.
    }

    pub fn is_gone(&self) -> bool {
        !self.is_on && !self.is_moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_start_at_zero_and_end_at_one() {
        for curve in [ease_out, ease_in_out, flight, ease] {
            assert!(curve(0.) < 0.001 && curve(1.) > 0.999);
        }
        assert!(ease_out(0.3) > 0.8 && ease_in_out(0.3) < 0.2);
    }

    #[test]
    fn a_hop_leaves_the_ground_and_comes_back() {
        let near = |(rise, stretch): (f32, f32), other: (f32, f32)| (rise - other.0).abs() < 0.01 && (stretch - other.1).abs() < 0.001;
        assert!(near(hop(0.), (0., 1.)) && near(hop(0.18), (3., 1.02)) && near(hop(0.34), (0., 0.92)) && near(hop(0.42), (0., 1.)) && near(hop(0.99), (0., 1.)));
    }

    #[test]
    fn a_fade_that_turns_round_goes_back_from_where_it_was() {
        let mut fade = Fade::new(false, Duration::from_secs(100));
        fade.set(true, true);
        assert!(fade.amount() < 0.01 && fade.is_moving());
        fade.set(false, true);
        assert!(fade.amount() < 0.01, "it had hardly begun");
        fade.set(true, false);
        assert!(fade.amount() == 1. && !fade.is_moving(), "without movement it is there at once");
    }
}
