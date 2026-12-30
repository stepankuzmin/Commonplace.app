//! A running copy of the benchmark build, driven with the same events a mouse, a trackpad and a keyboard send.

use anyhow::{Context, Result, bail};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_core_foundation::{CFDictionary, CFNumber, CFRunLoop, CFString, CGPoint, CGRect, kCFRunLoopDefaultMode};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, CGRectMakeWithDictionaryRepresentation, CGScrollEventUnit, CGWarpMouseCursorPosition,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSError, NSString, NSURL};
use objc2_quartz_core::CACurrentMediaTime;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

pub fn now() -> f64 {
    CACurrentMediaTime()
}

/// Sleeps until a time, and spins for the last bit because sleeping is not exact.
pub fn wait_until(time: f64) {
    let left = time - now();
    if left > 0.002 {
        std::thread::sleep(Duration::from_secs_f64(left - 0.0015));
    }
    while now() < time {
        std::hint::spin_loop();
    }
}

/// Waits, and lets macOS tell this process which apps are running and which is in front.
pub fn pause(seconds: f64) {
    // SAFETY: The mode is a constant of CoreFoundation.
    CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, seconds, false);
    std::thread::sleep(Duration::from_secs_f64(seconds));
}

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub id: u64,
    pub sent: f64,
    pub received: f64,
    /// How far it moves things. A pinch has one number.
    pub moved: (f64, f64),
}

/// A frame the app drew.
#[derive(Clone, Debug)]
pub struct Frame {
    /// The last input that was handled before the frame was drawn.
    pub event: u64,
    /// When the display showed it.
    pub shown: f64,
    /// Camera x, y and scale, the front card's x and y, the scroll of the card under the pointer, the selection, and the number of cards.
    pub state: Vec<f64>,
}

#[derive(Clone, Copy, Debug)]
pub struct Busy {
    pub start: f64,
    pub end: f64,
    pub longest: f64,
}

#[derive(Default, Debug)]
pub struct Log {
    pub events: Vec<Event>,
    pub frames: Vec<Frame>,
    /// Frames the display never showed.
    pub dropped: Vec<Frame>,
    pub busy: Vec<Busy>,
    /// When changes reached the disk.
    pub saves: Vec<f64>,
}

/// The key with the 1.
pub const ONE: u16 = 18;

pub struct App {
    process: Retained<NSRunningApplication>,
    bundle: PathBuf,
    log: PathBuf,
    /// The window on the screen, from its top left corner.
    frame: CGRect,
}

/// Asks macOS to open the app, with a file or without.
fn open(bundle: &Path, file: Option<&Path>, environment: &[(&str, &str)], is_new: bool) -> Result<Retained<NSRunningApplication>> {
    let address = |path: &Path| NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setCreatesNewApplicationInstance(is_new);
    configuration.setAddsToRecentItems(false);
    let (names, values): (Vec<_>, Vec<_>) = environment.iter().map(|(name, value)| (NSString::from_str(name), NSString::from_str(value))).unzip();
    let names: Vec<&NSString> = names.iter().map(|name| &**name).collect();
    configuration.setEnvironment(&NSDictionary::from_retained_objects(&names, &values));
    let (sender, receiver) = std::sync::mpsc::channel();
    let done = RcBlock::new(move |app: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: AppKit passes live objects or null.
        let result = unsafe { Retained::retain(app) }.ok_or_else(|| unsafe { error.as_ref() }.map_or("no reason given".into(), |error| error.localizedDescription().to_string()));
        let _ = sender.send(result.map(|app| Retained::into_raw(app) as usize));
    });
    let workspace = NSWorkspace::sharedWorkspace();
    match file {
        Some(file) => {
            let files = NSArray::from_retained_slice(&[address(file)]);
            workspace.openURLs_withApplicationAtURL_configuration_completionHandler(&files, &address(bundle), &configuration, Some(&done));
        }
        None => workspace.openApplicationAtURL_configuration_completionHandler(&address(bundle), &configuration, Some(&done)),
    }
    let app = receiver.recv_timeout(Duration::from_secs(30)).context("macOS did not open the app")?;
    let app = app.map_err(|error| anyhow::anyhow!("macOS could not open the app: {error}"))?;
    // SAFETY: The pointer came from `Retained::into_raw` above and is used once.
    Ok(unsafe { Retained::from_raw(app as *mut NSRunningApplication) }.expect("the app is not null"))
}

/// How many copies of the app are open, such as after a benchmark that was killed.
pub fn count_open(bundle: &Path) -> Result<usize> {
    let bundle = NSBundle::bundleWithPath(&NSString::from_str(&bundle.canonicalize()?.to_string_lossy())).context("There is no app at this place")?;
    let id = bundle.bundleIdentifier().context("The app has no identifier")?;
    Ok(NSRunningApplication::runningApplicationsWithBundleIdentifier(&id).count())
}

/// A run that fails ends in the middle, and must not leave its app open.
impl Drop for App {
    fn drop(&mut self) {
        if !self.process.isTerminated() {
            self.process.forceTerminate();
        }
    }
}

impl App {
    /// Starts the app with its own folder in `store`. Returns the app and when it was asked to start.
    pub fn launch(bundle: &Path, store: &Path, folder: &Path, is_full: bool) -> Result<(App, f64)> {
        let log = folder.join(format!("log-{}", (now() * 1000.) as u64));
        let bundle = bundle.canonicalize()?;
        let requested = now();
        let path = log.to_string_lossy().to_string();
        let store = store.to_string_lossy();
        let mut environment = vec![("COMMONPLACE_BENCH_LOG", path.as_str()), ("COMMONPLACE_APP_DIR", &store)];
        if is_full {
            environment.push(("COMMONPLACE_BENCH_LARGE_WINDOW", "1"));
        }
        let process = open(&bundle, None, &environment, true)?;
        let mut app = App { process, bundle, log, frame: CGRect::default() };
        let deadline = now() + 20.;
        while !app.find_window() {
            if now() > deadline {
                bail!("The app did not open a window within 20 s.");
            }
            pause(0.01);
        }
        Ok((app, requested))
    }

    /// Reads where the window is. While it opens, macOS animates it, so its place is read again before each movement.
    pub fn find_window(&mut self) -> bool {
        let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(windows) = CGWindowListCopyWindowInfo(options, 0) else { return false };
        for at in 0..windows.count() {
            // SAFETY: The list holds dictionaries with the documented keys and types.
            unsafe {
                let info = &*(windows.value_at_index(at) as *const CFDictionary);
                let value = |name: &'static str| info.value(&*CFString::from_static_str(name) as *const CFString as *const _);
                let number = |name| (value(name) as *const CFNumber).as_ref().and_then(|number| number.as_i32());
                if number("kCGWindowOwnerPID") == Some(self.process.processIdentifier()) && number("kCGWindowLayer") == Some(0) {
                    let bounds = value("kCGWindowBounds") as *const CFDictionary;
                    return bounds.as_ref().is_some_and(|bounds| CGRectMakeWithDictionaryRepresentation(Some(bounds), &mut self.frame));
                }
            }
        }
        false
    }

    /// Opens another file in the running app. Returns when it was asked to.
    pub fn open(&self, file: &Path) -> Result<f64> {
        let requested = now();
        open(&self.bundle, Some(file), &[], false)?;
        Ok(requested)
    }

    pub fn log(&self) -> Result<Log> {
        let mut log = Log::default();
        for line in std::fs::read_to_string(&self.log)?.lines() {
            let mut parts = line.split_ascii_whitespace();
            let kind = parts.next().unwrap_or_default();
            let numbers: Vec<f64> = parts.filter_map(|part| part.parse().ok()).collect();
            match (kind, numbers.as_slice()) {
                ("event", &[id, sent, received, _, x, y]) => log.events.push(Event { id: id as u64, sent, received, moved: (x, y) }),
                ("shown", &[event, shown, _, ref state @ ..]) => {
                    let frame = Frame { event: event as u64, shown, state: state.to_vec() };
                    if shown > 0. { log.frames.push(frame) } else { log.dropped.push(frame) }
                }
                ("saved", &[time]) => log.saves.push(time),
                ("busy", &[start, end, longest]) => log.busy.push(Busy { start, end, longest }),
                _ => {}
            }
        }
        log.frames.sort_by(|a, b| a.shown.total_cmp(&b.shown));
        Ok(log)
    }

    /// Waits until the app has not drawn or worked for a moment.
    pub fn settle(&self) -> Result<()> {
        let start = now();
        loop {
            let log = self.log()?;
            let last = log.busy.iter().rfind(|busy| busy.end - busy.start > 0.001).map_or(start, |busy| busy.end);
            if now() - last.max(start) > 0.4 {
                return Ok(());
            }
            if now() > start + 30. {
                bail!("The app stayed busy for 30 s.");
            }
            pause(0.05);
        }
    }

    pub fn check_focus(&self) -> Result<()> {
        pause(0.01);
        let front = NSWorkspace::sharedWorkspace().frontmostApplication().map(|app| app.processIdentifier());
        if front != Some(self.process.processIdentifier()) {
            bail!("The app lost focus, so this run does not count. Leave the Mac alone while the benchmark runs.");
        }
        Ok(())
    }

    pub fn quit(self) -> Result<()> {
        self.process.terminate();
        let deadline = now() + 10.;
        while !self.process.isTerminated() {
            if now() > deadline {
                bail!("The app did not quit within 10 s.");
            }
            pause(0.02);
        }
        Ok(())
    }

    /// Where a point of the canvas is on the screen. The title bar is what the window has above its content.
    pub fn place(&self, state: &[f64], content_height: f64, x: f64, y: f64) -> CGPoint {
        let top = self.frame.origin.y + self.frame.size.height - content_height;
        CGPoint { x: self.frame.origin.x + state[0] + x * state[2], y: top + state[1] + y * state[2] }
    }

    pub fn size(&self) -> (f64, f64) {
        (self.frame.size.width, self.frame.size.height)
    }

    pub fn point(&self, at: CGPoint) {
        CGWarpMouseCursorPosition(at);
        // A warp sends no event, so send one move for the app to see the pointer.
        self.mouse(CGEventType::MouseMoved, at);
        pause(0.12);
    }

    /// One step of two fingers on a trackpad.
    pub fn scroll(&self, dx: i32, dy: i32, phase: i64) {
        let event = CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0);
        CGEvent::set_flags(event.as_deref(), CGEventFlags(0));
        CGEvent::set_integer_value_field(event.as_deref(), CGEventField::ScrollWheelEventIsContinuous, 1);
        CGEvent::set_integer_value_field(event.as_deref(), CGEventField::ScrollWheelEventScrollPhase, phase);
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    }

    /// One step of a pinch. CoreGraphics has no public way to make one, so this fills in the fields of the event itself.
    pub fn pinch(&self, magnification: f64, phase: i64) {
        const GESTURE: u32 = 29;
        const MAGNIFY: i64 = 8;
        let event = CGEvent::new(None);
        let event = event.as_deref();
        CGEvent::set_type(event, CGEventType(GESTURE));
        CGEvent::set_flags(event, CGEventFlags(0));
        CGEvent::set_integer_value_field(event, CGEventField(110), MAGNIFY);
        CGEvent::set_double_value_field(event, CGEventField(113), magnification);
        CGEvent::set_integer_value_field(event, CGEventField(132), phase);
        CGEvent::post(CGEventTapLocation::HIDEventTap, event);
    }

    /// Only an active card can be dragged and scrolled, and a click makes it active.
    pub fn activate(&self, at: CGPoint) -> Result<()> {
        self.point(at);
        self.click(at);
        self.settle()
    }

    fn click(&self, at: CGPoint) {
        for kind in [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
            let event = CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Left);
            CGEvent::set_flags(event.as_deref(), CGEventFlags(0));
            CGEvent::set_integer_value_field(event.as_deref(), CGEventField::MouseEventClickState, 1);
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
            pause(0.01);
        }
    }

    pub fn press(&self, key: u16) {
        for is_down in [true, false] {
            let event = CGEvent::new_keyboard_event(None, key, is_down);
            CGEvent::set_flags(event.as_deref(), CGEventFlags(0));
            CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
        }
    }

    pub fn mouse(&self, kind: CGEventType, at: CGPoint) {
        let event = CGEvent::new_mouse_event(None, kind, at, CGMouseButton::Left);
        CGEvent::set_flags(event.as_deref(), CGEventFlags(0));
        CGEvent::post(CGEventTapLocation::HIDEventTap, event.as_deref());
    }
}

/// The app here has no window, no place in the Dock and no keyboard, so the test takes nothing away from the person at this Mac.
#[test]
fn a_run_that_fails_leaves_no_app_open() {
    let folder = std::env::temp_dir().join(format!("commonplace-bench-test-{}", std::process::id()));
    let bundle = folder.join("Sleeper.app");
    std::fs::create_dir_all(&folder).unwrap();
    let is_done = |program: &str, arguments: &[&str]| std::process::Command::new(program).args(arguments).output().unwrap().status.success();
    let path = bundle.to_str().unwrap();
    assert!(is_done("osacompile", &["-o", path, "-e", "delay 60"]));
    assert!(is_done("plutil", &["-replace", "LSBackgroundOnly", "-bool", "YES", &format!("{path}/Contents/Info.plist")]));
    assert!(is_done("plutil", &["-replace", "CFBundleIdentifier", "-string", "com.github.stepankuzmin.Commonplace.Sleeper", &format!("{path}/Contents/Info.plist")]));
    assert!(is_done("codesign", &["--force", "--sign", "-", path]));
    // Every run has another folder but the same identifier, as the builds of two worktrees do.
    assert_eq!(count_open(&bundle).unwrap(), 0);
    let process = open(&bundle, None, &[], true).unwrap();
    assert_eq!(count_open(&bundle).unwrap(), 1);
    let id = process.processIdentifier().to_string();
    let is_running = || is_done("ps", &["-p", &id]);
    assert!(is_running());
    let fail = || -> Result<()> {
        let _app = App { process, bundle, log: folder.join("log"), frame: CGRect::default() };
        bail!("The app lost focus")
    };
    assert!(fail().is_err());
    let deadline = now() + 5.;
    while is_running() && now() < deadline {
        pause(0.02);
    }
    let is_left = is_running();
    is_done("kill", &["-9", &id]);
    std::fs::remove_dir_all(folder).unwrap();
    assert!(!is_left);
}
