//! Compiled only into the benchmark build. It writes down five things, all in seconds of the same clock:
//!
//!   event ID SENT RECEIVED TYPE X Y   an input reached the app, and how far it moves things
//!   shown ID TIME DRAWN STATE...      the display showed a frame that was drawn after input ID was handled
//!   busy START END LONGEST            the main thread worked, and its longest step in that time
//!   gpu START END                     the graphics processor drew a frame
//!   saved TIME                        changes reached the disk
//!
//! GPUI does not say when a frame reached the display. Every frame it draws starts with `-[CAMetalLayer nextDrawable]`,
//! so this replaces that one method and asks each drawable for its presentation time.

use block2::RcBlock;
use objc2::{
    encode::{Encode, Encoding},
    ffi, msg_send,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType};
use objc2_core_foundation::{CFRunLoop, CFRunLoopActivity, CFRunLoopObserver, kCFRunLoopCommonModes};
use objc2_quartz_core::CACurrentMediaTime;
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
    io::Write as _,
    ptr::NonNull,
    sync::{Mutex, OnceLock, mpsc},
};

static LOG: OnceLock<Mutex<mpsc::Sender<String>>> = OnceLock::new();
static NEXT_DRAWABLE: OnceLock<Imp> = OnceLock::new();
static COMMAND_BUFFER: OnceLock<Imp> = OnceLock::new();

thread_local! {
    static LAST_EVENT: Cell<u64> = const { Cell::new(0) };
    static STATE: RefCell<Option<String>> = const { RefCell::new(None) };
    /// When the current stretch of work began, when its current step began, and its longest step.
    static WORK: Cell<(f64, f64, f64)> = const { Cell::new((0., 0., 0.)) };
}

fn write(line: String) {
    if let Some(log) = LOG.get() {
        let _ = log.lock().expect("the log is not poisoned").send(line);
    }
}

pub fn now() -> f64 {
    CACurrentMediaTime()
}

/// What the frame that is being drawn shows. The runner uses it to tell a frame that moved from one that did not.
pub fn drawing(state: impl FnOnce(&mut String)) {
    let mut text = String::new();
    state(&mut text);
    STATE.set(Some(text));
}

pub fn note(line: String) {
    write(line);
}

#[repr(transparent)]
struct Activity(CFRunLoopActivity);
unsafe impl Encode for Activity {
    const ENCODING: Encoding = Encoding::ULong;
}

unsafe extern "C-unwind" fn next_drawable(layer: *mut AnyObject, selector: Sel) -> *mut AnyObject {
    watch_command_buffers(layer);
    let original = NEXT_DRAWABLE.get().expect("the method was replaced");
    // SAFETY: This is the method that was replaced, which has this signature.
    let original: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject = unsafe { std::mem::transmute(*original) };
    let drawable = unsafe { original(layer, selector) };
    if !drawable.is_null()
        && std::env::var_os("COMMONPLACE_BENCH_NO_FRAMES").is_none()
        && let Some(state) = STATE.take()
    {
        let (id, drawn) = (LAST_EVENT.get(), now());
        let shown = RcBlock::new(move |drawable: NonNull<AnyObject>| {
            // SAFETY: Metal passes a live drawable to its presented handler.
            let time: f64 = unsafe { msg_send![drawable.as_ref(), presentedTime] };
            write(format!("shown {id} {time:.6} {drawn:.6} {state}"));
        });
        // SAFETY: The object is a CAMetalDrawable, and Metal copies the block.
        unsafe {
            let _: () = msg_send![drawable, addPresentedHandler: &*shown];
        }
    }
    drawable
}

unsafe extern "C-unwind" fn command_buffer(queue: *mut AnyObject, selector: Sel) -> *mut AnyObject {
    let original = COMMAND_BUFFER.get().expect("the method was replaced");
    // SAFETY: This is the method that was replaced, which has this signature.
    let original: unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject = unsafe { std::mem::transmute(*original) };
    let buffer = unsafe { original(queue, selector) };
    let done = RcBlock::new(|buffer: NonNull<AnyObject>| {
        // SAFETY: Metal passes the finished command buffer, which knows when it ran.
        let (start, end): (f64, f64) = unsafe { (msg_send![buffer.as_ref(), GPUStartTime], msg_send![buffer.as_ref(), GPUEndTime]) };
        write(format!("gpu {start:.6} {end:.6}"));
    });
    if !buffer.is_null() {
        // SAFETY: The object is a new MTLCommandBuffer, and Metal copies the block.
        unsafe {
            let _: () = msg_send![buffer, addCompletedHandler: &*done];
        }
    }
    buffer
}

/// Finds the class of command queues with the first frame. Asking for the graphics processor earlier would make the start slower.
fn watch_command_buffers(layer: *mut AnyObject) {
    if COMMAND_BUFFER.get().is_some() {
        return;
    }
    // SAFETY: The layer is live, and GPUI has given it a device.
    let queue: Option<Retained<AnyObject>> = unsafe {
        let device: *mut AnyObject = msg_send![layer, device];
        msg_send![device, newCommandQueue]
    };
    let queue = queue.expect("the graphics processor has queues");
    let method = queue.class().instance_method(sel!(commandBuffer)).expect("a command queue makes command buffers");
    let _ = COMMAND_BUFFER.set(method.implementation());
    // SAFETY: The replacement has the signature of the original and calls it.
    unsafe {
        let replacement: Imp = std::mem::transmute(command_buffer as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject);
        ffi::method_setImplementation(method as *const _ as *mut _, replacement);
    }
}

/// Starts writing to the file in COMMONPLACE_BENCH_LOG.
pub fn install() {
    let Some(path) = std::env::var_os("COMMONPLACE_BENCH_LOG") else { return };
    let mut file = std::fs::File::create(path).expect("the benchmark log can be written");
    let (sender, lines) = mpsc::channel::<String>();
    let _ = LOG.set(Mutex::new(sender));
    // Writing happens on its own thread, so that it costs the main thread almost nothing.
    std::thread::spawn(move || {
        while let Ok(first) = lines.recv() {
            let mut text = first + "\n";
            lines.try_iter().for_each(|line| text += &(line + "\n"));
            file.write_all(text.as_bytes()).expect("the benchmark log can be written");
        }
    });
    let start = now();
    WORK.set((start, start, 0.));
    write(format!("start {start:.6}"));

    let class = AnyClass::get(c"CAMetalLayer").expect("QuartzCore is loaded");
    let method = class.instance_method(sel!(nextDrawable)).expect("CAMetalLayer hands out drawables");
    let _ = NEXT_DRAWABLE.set(method.implementation());
    // SAFETY: The replacement has the signature of the original and calls it.
    unsafe {
        let replacement: Imp = std::mem::transmute(next_drawable as unsafe extern "C-unwind" fn(*mut AnyObject, Sel) -> *mut AnyObject);
        ffi::method_setImplementation(method as *const _ as *mut _, replacement);
    }

    let mask = NSEventMask::ScrollWheel | NSEventMask::LeftMouseDown | NSEventMask::LeftMouseDragged | NSEventMask::LeftMouseUp | NSEventMask::Magnify | NSEventMask::KeyDown;
    let monitor = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit passes a live event.
        let live = unsafe { event.as_ref() };
        let id = LAST_EVENT.get() + 1;
        LAST_EVENT.set(id);
        let (x, y) = match live.r#type() {
            NSEventType::ScrollWheel => (live.scrollingDeltaX(), live.scrollingDeltaY()),
            NSEventType::LeftMouseDragged => (live.deltaX(), live.deltaY()),
            NSEventType::Magnify => (live.magnification(), 0.),
            _ => (1., 0.),
        };
        write(format!("event {id} {:.6} {:.6} {} {x} {y}", live.timestamp(), now(), live.r#type().0));
        event.as_ptr()
    });
    // SAFETY: The block returns the event it was given.
    let monitor: Option<Retained<AnyObject>> = unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &monitor) };
    std::mem::forget(monitor);

    // The main thread is busy from the moment the run loop wakes until it is about to sleep again. In between it works
    // in steps, and it can react to input only between two of them. The orders put both observers outside
    // Core Animation's own, so the time to draw and commit counts.
    type Observer<T> = block2::Block<dyn Fn(*mut CFRunLoopObserver, T)>;
    let wakes = RcBlock::new(|_: *mut CFRunLoopObserver, _: Activity| {
        let time = now();
        WORK.set((time, time, 0.));
    });
    let steps = RcBlock::new(|_: *mut CFRunLoopObserver, activity: Activity| {
        let (began, step, longest) = WORK.get();
        if began == 0. {
            return;
        }
        let time = now();
        let longest = longest.max(time - step);
        WORK.set((began, time, longest));
        if activity.0 == CFRunLoopActivity::BeforeWaiting {
            write(format!("busy {began:.6} {time:.6} {longest:.6}"));
            WORK.set((0., 0., 0.));
        }
    });
    let ends = CFRunLoopActivity::Entry | CFRunLoopActivity::BeforeTimers | CFRunLoopActivity::BeforeWaiting;
    for (activities, order, block) in [(CFRunLoopActivity::AfterWaiting, isize::MIN, &wakes), (ends, isize::MAX, &steps)] {
        // SAFETY: The block has the signature CoreFoundation expects, and CoreFoundation copies it.
        unsafe {
            let observer = CFRunLoopObserver::with_handler(None, activities.0, true, order, Some(std::mem::transmute::<&Observer<Activity>, &Observer<CFRunLoopActivity>>(block)));
            CFRunLoop::main().expect("there is a main run loop").add_observer(observer.as_deref(), kCFRunLoopCommonModes);
        }
    }
}

/// The parts of a state, separated by spaces.
pub fn numbers(text: &mut String, numbers: &[f32]) {
    for number in numbers {
        let _ = write!(text, "{number} ");
    }
}

/// Moves the canvas view without real input and prints how long the main thread takes for each frame.
/// It says nothing about the display. It finds slow code without taking over the pointer.
pub fn print_costs<V: gpui::Render>(window: gpui::WindowHandle<V>, advance: fn(&mut V, &str, usize, &mut gpui::Context<V>), cx: &mut gpui::App) {
    if std::env::var_os("COMMONPLACE_BENCH_COSTS").is_none() {
        return;
    }
    cx.spawn(async move |cx| {
        cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
        for kind in ["pan", "pan-far", "zoom", "drag", "scroll"] {
            let mut costs = vec![];
            for step in 0..120 {
                let cost = gpui::AnyWindowHandle::from(window).update(cx, |view, window, cx| {
                    let started = now();
                    let view = view.downcast::<V>().expect("the window shows a canvas");
                    view.update(cx, |view, cx| advance(view, kind, step, cx));
                    window.draw(cx).clear(cx);
                    (now() - started) * 1000.
                });
                costs.push(cost.expect("the window is open"));
                cx.background_executor().timer(std::time::Duration::from_millis(4)).await;
            }
            let first = costs[0];
            let slowest = (0..costs.len()).max_by(|a, b| costs[*a].total_cmp(&costs[*b])).expect("there are costs");
            let slow: Vec<_> = costs.iter().enumerate().filter(|(_, cost)| **cost > 8.).map(|(step, cost)| (step, cost.round())).collect();
            costs.sort_by(f64::total_cmp);
            println!("{kind:<8} ms per frame: median {:.2}, p95 {:.2}, worst {:.2}, first {first:.2}, slowest was step {slowest}, steps over 8 ms: {slow:?}", costs[60], costs[114], costs[119]);
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Plays the clicks and keys in the file COMMONPLACE_BENCH_SCRIPT without taking over the pointer. One step per line:
/// `wait MS`, `move X Y`, `drag X Y X Y`, `click X Y [COUNT]`, `scroll X Y DX DY`, `type TEXT`, `key KEYSTROKE`,
/// `appearance dark|light|system` for what a window does when the theme of the Mac changes, or `motion` for changes of Reduce Motion.
pub fn play_script(window: gpui::AnyWindowHandle, draw_now: fn(&mut gpui::Window), cx: &mut gpui::App) {
    use gpui::{Keystroke, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, ScrollDelta, ScrollEvent, TouchPhase, point, px};
    let Some(file) = std::env::var_os("COMMONPLACE_BENCH_SCRIPT") else { return };
    let script: &str = std::fs::read_to_string(file).expect("the script can be read").leak();
    let pause = |ms: u64| std::time::Duration::from_millis(ms);
    // macOS does not ask for frames while other windows cover this one.
    cx.spawn(async move |cx| {
        while window.update(cx, |_, window, _| draw_now(window)).is_ok() {
            cx.background_executor().timer(pause(33)).await;
        }
    })
    .detach();
    cx.spawn(async move |cx| {
        for line in script.lines().filter(|line| !line.is_empty()) {
            let (step, rest) = line.split_once(' ').unwrap_or((line, ""));
            let numbers: Vec<f32> = rest.split(' ').filter_map(|part| part.parse().ok()).collect();
            let at = |index: usize| point(px(numbers[index]), px(numbers[index + 1]));
            let down = |index, click_count| PlatformInput::MouseDown(MouseDownEvent { button: MouseButton::Left, position: at(index), click_count, ..Default::default() });
            let up = |index, click_count| PlatformInput::MouseUp(MouseUpEvent { button: MouseButton::Left, position: at(index), click_count, ..Default::default() });
            let moved = |index, pressed_button| PlatformInput::MouseMove(MouseMoveEvent { position: at(index), pressed_button, ..Default::default() });
            let events = match step {
                "wait" => {
                    cx.background_executor().timer(pause(numbers[0] as u64)).await;
                    vec![]
                }
                "move" => vec![moved(0, None)],
                "drag" => vec![moved(0, None), down(0, 1), moved(2, Some(MouseButton::Left)), up(2, 1)],
                "click" => {
                    let count = numbers.get(2).map_or(1, |count| *count as usize);
                    std::iter::once(moved(0, None)).chain((1..=count).flat_map(|count| [down(0, count), up(0, count)])).collect()
                }
                // Outside of any update of the app, as macOS does it.
                "appearance" => {
                    set_appearance(rest);
                    vec![]
                }
                "motion" => {
                    check_motion(cx).await;
                    vec![]
                }
                "scroll" => vec![PlatformInput::Scroll(ScrollEvent { position: at(0), delta: ScrollDelta::Pixels(at(2)), touch_phase: TouchPhase::Moved, ..Default::default() })],
                "type" | "key" => {
                    let keys: Vec<Keystroke> = if step == "key" {
                        vec![Keystroke::parse(rest).expect("the keystroke is known")]
                    } else {
                        rest.chars().map(|c| Keystroke { key: if c == ' ' { "space".into() } else { c.to_lowercase().to_string() }, key_char: Some(c.to_string()), ..Default::default() }).collect()
                    };
                    for key in keys {
                        let _ = window.update(cx, |_, window, cx| window.dispatch_keystroke(key, cx));
                    }
                    vec![]
                }
                _ => panic!("the script has an unknown step: {line}"),
            };
            for event in events {
                let _ = window.update(cx, |_, window, cx| window.dispatch_event(event, cx));
                cx.background_executor().timer(pause(30)).await;
            }
        }
    })
    .detach();
}

/// Gives the windows another appearance, which reaches the app in the same way as a change of the whole Mac.
fn set_appearance(name: &str) {
    use objc2_app_kit::{NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication};
    let main = objc2::MainThreadMarker::new().expect("scripts run on the main thread");
    // SAFETY: These names are constants of AppKit.
    let name = unsafe {
        match name {
            "dark" => Some(NSAppearanceNameDarkAqua),
            "light" => Some(NSAppearanceNameAqua),
            _ => None,
        }
    };
    let appearance = name.and_then(NSAppearance::appearanceNamed);
    NSApplication::sharedApplication(main).windows().iter().for_each(|window| window.setAppearance(appearance.as_deref()));
}

/// Lets the Mac answer the opposite of its setting for a moment, only inside this process, and notes what the app makes of the message about it.
async fn check_motion(cx: &mut gpui::AsyncApp) {
    use objc2::{class, runtime::{AnyObject, Bool, Imp, Sel}, sel};
    use objc2_app_kit::{NSWorkspace, NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification};
    extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    extern "C-unwind" fn no(_: &AnyObject, _: Sel) -> Bool {
        Bool::NO
    }
    let method = class!(NSWorkspace).instance_method(sel!(accessibilityDisplayShouldReduceMotion)).expect("every Mac has it");
    let answer = || NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
    type Answer = extern "C-unwind" fn(&AnyObject, Sel) -> Bool;
    let opposite: Answer = if answer() { no } else { yes };
    // SAFETY: Both functions have the signature of the method: an object, a selector and a boolean.
    let own = unsafe { method.set_implementation(std::mem::transmute::<Answer, Imp>(opposite)) };
    for is_restored in [false, true] {
        if is_restored {
            // SAFETY: This is what the method was before.
            unsafe { method.set_implementation(own) };
        }
        // SAFETY: The name is a constant of AppKit.
        unsafe { NSWorkspace::sharedWorkspace().notificationCenter().postNotificationName_object(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification, None) };
        cx.background_executor().timer(std::time::Duration::from_millis(200)).await;
        note(format!("motion: the Mac says {}, the app has {}", answer(), cx.update(|cx| cx.reduce_motion())));
    }
}
