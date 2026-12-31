//! Keeps frames from waiting in line for the display.
//!
//! When the app or macOS is late once, a frame has to wait for the display. Then every frame after it waits too, for as
//! long as frames keep coming, and each input shows up one refresh later than it could. Leaving out one frame empties the
//! line. Nobody sees a gap, because the display still has the frame that waited.
//!
//! GPUI does not say when a frame was shown and cannot leave one out. Every frame it presents starts with
//! `-[CAMetalLayer nextDrawable]`, so this replaces that one method. Without a drawable, GPUI presents nothing.

use block2::RcBlock;
use objc2::{
    ffi, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_quartz_core::CACurrentMediaTime;
use std::{
    cell::Cell,
    ptr::NonNull,
    sync::{Arc, Mutex, OnceLock},
};

/// Frames in a row that are late before one is left out.
const LATE: u32 = 2;
/// Late frames after one was left out that show that it did not help. Two or three were on their way already.
const NO_HELP: u32 = 8;
/// After this many times without help, no frame is left out any more.
const GIVE_UP: u32 = 3;

static NEXT_DRAWABLE: OnceLock<Imp> = OnceLock::new();

thread_local! {
    static FRAME: Cell<Option<Frame>> = const { Cell::new(None) };
    static LINE: Arc<Mutex<Line>> = Arc::new(Mutex::new(Line::new()));
    /// When the last frame asked for its drawable.
    static ASKED: Cell<f64> = const { Cell::new(0.) };
    /// What the frame that is about to be drawn gets, if that was settled before. `Some(None)` leaves it out.
    /// The address says for which window it is.
    static TAKEN: Cell<Option<(usize, Option<Retained<AnyObject>>)>> = const { Cell::new(None) };
}

/// A frame of the canvas view that another one is sure to follow.
#[derive(Clone, Copy)]
struct Frame {
    began: f64,
    /// The time between two refreshes of the display.
    refresh: f64,
}

/// What is known about the frames that were shown.
struct Line {
    /// Whole refreshes from the start of a frame to the display when nothing waits. At first the least that macOS allows a
    /// window, because the line can be too long from the first frame on.
    usual: u32,
    late: u32,
    /// Whether a frame was left out and no frame has been on time since.
    is_trying: bool,
    without_help: u32,
    leaves_out_next: bool,
}

impl Line {
    fn new() -> Self {
        Self { usual: 1, late: 0, is_trying: false, without_help: 0, leaves_out_next: false }
    }

    /// Takes how many refreshes a frame needed until it was shown.
    fn shown(&mut self, refreshes: f64) {
        // A frame that starts with a refresh is shown a hair before a later one, or a hair after it.
        let waited = (refreshes - 0.05).max(0.) as u32;
        if waited <= self.usual {
            (self.usual, self.late, self.is_trying) = (waited, 0, false);
            return;
        }
        self.late += 1;
        if self.is_trying && self.late >= NO_HELP {
            // The display takes this long now.
            (self.usual, self.late, self.is_trying) = (waited, 0, false);
            self.without_help += 1;
        }
        if !self.is_trying && self.late >= LATE && self.without_help < GIVE_UP {
            (self.late, self.is_trying, self.leaves_out_next) = (0, true, true);
        }
    }

    /// The line empties itself in a pause.
    fn pause(&mut self) {
        (self.late, self.is_trying, self.leaves_out_next) = (0, false, false);
    }
}

/// Says that the canvas view starts to draw a frame. Only a frame that another one is sure to follow can be left out.
pub(super) fn frame_begins(refresh: f64, is_followed: bool) {
    FRAME.set(is_followed.then(|| Frame { began: CACurrentMediaTime(), refresh }));
    if !is_followed {
        LINE.with(|line| line.lock().expect("no thread panics with it").pause());
    }
}

/// Prepares the second frame after a pause, before it is drawn into this layer. Another one has to follow.
///
/// macOS drops the first frame when the second one asks for its drawable 2 to 3 ms after a refresh, which is how long the
/// canvas view takes to draw. So the second one gets its drawable now. When the refresh came while the first one was being drawn,
/// macOS drops it anyway, and the second one would wait in line. Then the second one is left out, unless it shows something
/// new and the first one still has a chance.
pub(super) fn second_frame_begins(layer: &AnyObject, shows_the_same: bool) {
    let too_soon = if shows_the_same { 0.004 } else { 0.0025 };
    let taken = if CACurrentMediaTime() - ASKED.get() < too_soon {
        None
    } else {
        // SAFETY: The layer is a CAMetalLayer.
        unsafe { msg_send![layer, nextDrawable] }
    };
    TAKEN.set(Some((std::ptr::from_ref(layer).addr(), taken)));
}

unsafe extern "C-unwind" fn next_drawable(layer: *mut AnyObject, selector: Sel) -> *mut AnyObject {
    let frame = FRAME.take();
    ASKED.set(CACurrentMediaTime());
    let taken = TAKEN.take().filter(|(own, _)| *own == layer.addr()).map(|(_, taken)| taken);
    let line = LINE.with(Arc::clone);
    if frame.is_some() && std::mem::take(&mut line.lock().expect("no thread panics with it").leaves_out_next) {
        return std::ptr::null_mut();
    }
    let original = NEXT_DRAWABLE.get().expect("the method was replaced");
    // SAFETY: This is the method that was replaced, which has this signature.
    let original: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject = unsafe { std::mem::transmute(*original) };
    let drawable = match taken {
        Some(taken) => taken.map_or(std::ptr::null_mut(), Retained::autorelease_ptr),
        None => unsafe { original(layer, selector) },
    };
    if let Some(Frame { began, refresh }) = frame.filter(|_| !drawable.is_null()) {
        let shown = RcBlock::new(move |drawable: NonNull<AnyObject>| {
            // SAFETY: Metal passes a live drawable to its presented handler.
            let time: f64 = unsafe { msg_send![drawable.as_ref(), presentedTime] };
            // Zero stands for a frame that was never shown.
            if time > 0. {
                line.lock().expect("no thread panics with it").shown((time - began) / refresh);
            }
        });
        // SAFETY: The object is a CAMetalDrawable, and Metal copies the block.
        unsafe {
            let _: () = msg_send![drawable, addPresentedHandler: &*shown];
        }
    }
    drawable
}

/// Starts to watch the frames. The app calls it once, before it opens a window.
pub fn watch() {
    let class = AnyClass::get(c"CAMetalLayer").expect("QuartzCore is loaded");
    let method = class.instance_method(sel!(nextDrawable)).expect("CAMetalLayer hands out drawables");
    if NEXT_DRAWABLE.set(method.implementation()).is_ok() {
        // SAFETY: The replacement has the signature of the original and calls it.
        unsafe {
            let replacement: Imp = std::mem::transmute(next_drawable as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject);
            ffi::method_setImplementation(method as *const _ as *mut _, replacement);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which of the frames asked to leave out the next one.
    fn left_out(line: &mut Line, refreshes: &[f64]) -> Vec<usize> {
        let mut leaves_out = |refreshes: f64| {
            line.shown(refreshes);
            std::mem::take(&mut line.leaves_out_next)
        };
        refreshes.iter().enumerate().filter(|(_, refreshes)| leaves_out(**refreshes)).map(|(at, _)| at).collect()
    }

    #[test]
    fn frames_in_time_are_all_shown() {
        // A frame after a key press starts in the middle of a refresh, and some start a little late.
        assert_eq!(left_out(&mut Line::new(), &[1.97, 1.99, 2.03, 1.5, 1.2, 1.97, 1.7].repeat(20)), [0; 0]);
    }

    #[test]
    fn a_single_late_frame_is_nothing_to_act_on() {
        assert_eq!(left_out(&mut Line::new(), &[1.97, 1.97, 2.97, 1.97, 2.97, 1.97]), [0; 0]);
    }

    #[test]
    fn a_line_that_does_not_empty_itself_leaves_out_one_frame() {
        let mut line = Line::new();
        // Three frames were on their way when the fifth asked.
        assert_eq!(left_out(&mut line, &[1.97, 1.97, 1.97, 2.97, 2.97, 2.97, 2.97, 2.97, 1.97, 1.97]), [4]);
        assert_eq!(left_out(&mut line, &[2.97, 2.97, 2.97, 1.97]), [1], "the next time it does the same");
    }

    #[test]
    fn a_line_that_is_too_long_from_the_start_is_emptied_too() {
        assert_eq!(left_out(&mut Line::new(), &[2.97, 2.97, 2.97, 2.97, 1.97, 1.97]), [1]);
    }

    #[test]
    fn a_pause_before_the_frame_is_left_out_is_not_a_failure() {
        let mut line = Line::new();
        for _ in 0..10 {
            assert_eq!(left_out(&mut line, &[2.97, 2.97]), [1]);
            line.pause();
        }
    }

    #[test]
    fn a_slower_display_is_soon_left_alone() {
        let mut line = Line::new();
        assert_eq!(left_out(&mut line, &[2.97; 100]).len(), 1);
        let back_and_forth = [&[1.97; 3][..], &[2.97; 20][..]].concat().repeat(10);
        assert_eq!(left_out(&mut line, &back_and_forth).len(), 2, "it gives up after three times without help");
    }

    fn layer() -> Retained<objc2_quartz_core::CAMetalLayer> {
        watch();
        let device = objc2_metal::MTLCreateSystemDefaultDevice().expect("a Mac has a graphics processor");
        let layer = objc2_quartz_core::CAMetalLayer::new();
        layer.setDevice(Some(&device));
        layer.setDrawableSize(objc2_core_foundation::CGSize { width: 8., height: 8. });
        layer
    }

    #[test]
    fn the_second_frame_after_a_pause_gets_its_drawable_first_or_is_left_out() {
        let layer = layer();
        let next = || unsafe { msg_send![&*layer, nextDrawable] };
        let first: Option<Retained<AnyObject>> = next();
        assert!(first.is_some());
        // Making the first drawable can take longer than the second frame may wait.
        ASKED.set(CACurrentMediaTime());
        second_frame_begins(&layer, true);
        let second: Option<Retained<AnyObject>> = next();
        assert!(second.is_none(), "it came while the first one was drawn");
        std::thread::sleep(std::time::Duration::from_millis(3));
        second_frame_begins(&layer, false);
        let taken = TAKEN.take().and_then(|(_, taken)| taken).expect("it is taken before the frame is drawn");
        TAKEN.set(Some((std::ptr::from_ref(&*layer).addr(), Some(taken.clone()))));
        assert!(next().is_some_and(|given| std::ptr::eq(&*given, &*taken)));
        let third: Option<Retained<AnyObject>> = next();
        assert!(third.is_some(), "only the second frame is prepared");
    }

    #[test]
    fn a_layer_hands_out_no_drawable_for_the_frame_that_is_left_out() {
        let layer = layer();
        let has_drawable = |frame: Option<bool>| {
            if let Some(is_followed) = frame {
                frame_begins(1. / 60., is_followed);
            }
            // A layer has three drawables, and gets each one back when nobody holds it.
            objc2::rc::autoreleasepool(|_| layer.nextDrawable().is_some())
        };
        let leave_out_next = || LINE.with(|line| line.lock().unwrap().leaves_out_next = true);
        assert!(has_drawable(Some(true)));
        leave_out_next();
        assert!(has_drawable(None), "a frame of something else is not ours to leave out");
        assert!(!has_drawable(Some(true)));
        assert!(has_drawable(Some(true)), "only one frame is left out");
        leave_out_next();
        assert!(has_drawable(Some(false)), "the last frame has to be shown");
        assert!(has_drawable(Some(true)), "a pause empties the line");
    }
}
