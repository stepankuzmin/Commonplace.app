//! Measures the running app against the limits in CONSTRAINTS.md.
//! Usage: commonplace-bench APP [TEST...]
//!        commonplace-bench canvases FOLDER     only writes the test canvases

mod app;
mod canvases;
mod score;
mod server;

use anyhow::{Result, bail};
use app::{App, ONE, now, pause, wait_until};
use canvases::{CARD, STEP, Size};
use objc2_core_foundation::CGPoint;
use objc2_core_graphics::{CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGEvent, CGEventType, CGMainDisplayID, CGPreflightPostEventAccess, CGWarpMouseCursorPosition};
use score::Motion;
use server::Server;
use std::{collections::BTreeMap, path::{Path, PathBuf}};

/// "stream" watches an answer arrive, and "pan-stream" pans meanwhile. "pan-save" pans while the app saves a change, "pan-far" starts from a view of as many cards as fit, and "zoom-full" uses a window that fills the display.
const TESTS: [&str; 12] = ["launch", "open", "pan", "pan-save", "pan-far", "zoom", "zoom-full", "drag", "scroll", "select", "stream", "pan-stream"];
const RUNS: usize = 5;
/// The zoom the movements start from.
const SCALE: f64 = 0.9;
/// Twice as many inputs as refreshes, as a fast trackpad sends.
const INPUTS_PER_REFRESH: f64 = 2.;

/// One measurement of all runs: the test, the canvas and what was measured.
type Key = (usize, &'static str, &'static str);

struct Limit {
    value: f64,
    /// How the runs are judged.
    by: By,
}

#[derive(Clone, Copy, PartialEq)]
enum By {
    Median,
    Worst,
}

struct Bench {
    bundle: PathBuf,
    folder: PathBuf,
    interval: f64,
    server: Server,
    results: BTreeMap<Key, Vec<f64>>,
}

fn main() {
    let result = run();
    if let Err(error) = &result {
        eprintln!("{error:#}");
    }
    std::process::exit(if matches!(result, Ok(true)) { 0 } else { 1 });
}

fn run() -> Result<bool> {
    let mut arguments = std::env::args().skip(1);
    let Some(bundle) = arguments.next() else { bail!("Usage: commonplace-bench APP [TEST...]\nTests: {}", TESTS.join(" ")) };
    let selected: Vec<String> = arguments.collect();
    if bundle == "books" {
        let folder = PathBuf::from(selected.first().map_or(".", String::as_str));
        return Size::ALL.iter().try_for_each(|size| canvases::file(*size, &folder).map(drop)).map(|()| true);
    }
    if let Some(unknown) = selected.iter().find(|test| !TESTS.contains(&test.as_str())) {
        bail!("There is no test called {unknown}. Tests: {}", TESTS.join(" "));
    }
    if !CGPreflightPostEventAccess() {
        bail!("Allow your terminal app in System Settings > Privacy & Security > Accessibility, then restart it.");
    }
    let open = app::count_open(Path::new(&bundle))?;
    if open > 0 {
        bail!("Copies of the benchmark app that are open: {open}. Quit them first, because they would slow the Mac down.");
    }
    let is_selected = |test: &str| selected.is_empty() || selected.iter().any(|name| name == test);
    let rate = refresh_rate();
    // The canvases and logs of the last benchmark stay here, so a surprising number can be looked into.
    let folder = PathBuf::from("build/bench-logs");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder)?;
    let folder = folder.canonicalize()?;
    let pointer = CGEvent::location(CGEvent::new(None).as_deref());
    let mut bench = Bench { bundle: bundle.into(), folder, interval: 1. / rate, server: Server::start()?, results: BTreeMap::new() };
    let result = (1..=RUNS).try_for_each(|run| {
        eprintln!("Run {run} of {RUNS}");
        bench.run(&is_selected)
    });
    CGWarpMouseCursorPosition(pointer);
    result?;
    Ok(bench.report(rate))
}

/// The rate the display runs at now, which can be lower than the most it can do.
fn refresh_rate() -> f64 {
    let mode = CGDisplayCopyDisplayMode(CGMainDisplayID());
    let rate = CGDisplayMode::refresh_rate(mode.as_deref());
    if rate > 0. { rate } else { 60. }
}

impl Bench {
    fn add(&mut self, test: &str, canvas: &'static str, measure: &'static str, values: impl IntoIterator<Item = f64>) {
        let at = TESTS.iter().position(|name| *name == test).expect("a known test");
        self.results.entry((at, canvas, measure)).or_default().extend(values);
    }

    fn run(&mut self, is_selected: &impl Fn(&str) -> bool) -> Result<()> {
        if is_selected("launch") || is_selected("open") {
            let small = canvases::store(Size::Small, None, &self.server.address, &self.folder)?;
            let (app, requested) = App::launch(&self.bundle, &small, &self.folder, false)?;
            app.settle()?;
            app.check_focus()?;
            self.ready("launch", Size::Small, &app, requested)?;
            if is_selected("open") {
                let large = canvases::file(Size::Large, &self.folder)?;
                let requested = app.open(&large)?;
                app.settle()?;
                self.ready("open", Size::Large, &app, requested)?;
            }
            app.quit()?;
        }
        for size in Size::ALL {
            let display = CGDisplayBounds(CGMainDisplayID()).size;
            let views: [(&[&str], _, _); 3] = [
                (&["pan", "pan-save", "zoom", "drag", "scroll", "select", "stream", "pan-stream"], Some(self.camera(size, 1280., 800.)), false),
                (&["pan-far"], None, false),
                (&["zoom-full"], Some(self.camera(size, display.width, display.height)), true),
            ];
            for (tests, camera, is_full) in views {
                let tests: Vec<&str> = tests.iter().copied().filter(|test| is_selected(test)).collect();
                if tests.is_empty() {
                    continue;
                }
                let store = canvases::store(size, camera, &self.server.address, &self.folder)?;
                let (mut app, _) = App::launch(&self.bundle, &store, &self.folder, is_full)?;
                for test in tests {
                    app.settle()?;
                    app.check_focus()?;
                    app.find_window();
                    if test == "stream" { self.stream(size, &app)? } else { self.movement(test, size, &app)? }
                    app.check_focus()?;
                }
                app.quit()?;
            }
        }
        Ok(())
    }

    /// Puts the middle card in the middle of a window.
    fn camera(&self, size: Size, width: f64, height: f64) -> (f64, f64, f64) {
        let (column, row) = size.middle();
        let center = (column as f64 * STEP.0 + CARD.0 / 2., row as f64 * STEP.1 + CARD.1 / 2.);
        (width / 2. - center.0 * SCALE, height / 2. - center.1 * SCALE, SCALE)
    }

    /// Ready means that the display shows every card and the main thread is free to react.
    fn ready(&mut self, test: &str, size: Size, app: &App, requested: f64) -> Result<()> {
        let log = app.log()?;
        let is_whole = |frame: &&app::Frame| frame.shown > requested && frame.state.last() == Some(&(size.cards() as f64));
        let Some(frame) = log.frames.iter().find(is_whole) else { bail!("The display never showed the whole canvas during {test}.") };
        let free = log.busy.iter().find(|busy| busy.start <= frame.shown && busy.end >= frame.shown).map_or(frame.shown, |busy| busy.end);
        self.add(test, size.name(), "ready, ms", [(free - requested) * 1000.]);
        self.add(test, size.name(), "longest block, ms", [score::longest_block(&log, requested, free)]);
        Ok(())
    }

    /// Asks a quick question about words of the middle card, and returns when the answer starts to arrive.
    fn ask(&self, app: &App, word: CGPoint) -> Result<f64> {
        self.server.forget();
        // A double click on an answer edits it, so the words are selected by dragging.
        app.activate(word)?;
        app.mouse(CGEventType::LeftMouseDown, word);
        let end = CGPoint { x: word.x + 60., y: word.y };
        app.mouse(CGEventType::LeftMouseDragged, end);
        app.mouse(CGEventType::LeftMouseUp, end);
        pause(0.3);
        app.press(ONE);
        let deadline = now() + 5.;
        loop {
            if let (Some(start), _) = self.server.times() {
                return Ok(start);
            }
            if now() > deadline {
                bail!("The app asked nothing, so no answer could be measured.");
            }
            pause(0.01);
        }
    }

    /// Watches an answer from its first letter to its last. Nobody touches the app meanwhile.
    fn stream(&mut self, size: Size, app: &App) -> Result<()> {
        let start = self.ask(app, self.on_middle_card(size, app, 60., 80.)?)?;
        let deadline = now() + 30.;
        let end = loop {
            if let (_, Some(end)) = self.server.times() {
                break end;
            }
            if now() > deadline {
                bail!("The answer did not end within 30 s.");
            }
            pause(0.05);
        };
        app.settle()?;
        // The last part is laid out after the answer has ended.
        self.add("stream", size.name(), "longest block, ms", [score::longest_block(&app.log()?, start, end + 0.2)]);
        Ok(())
    }

    /// Where a point of the middle card is on the screen.
    fn on_middle_card(&self, size: Size, app: &App, x: f64, y: f64) -> Result<CGPoint> {
        let state = app.log()?.frames.last().map(|frame| frame.state.clone()).unwrap_or_default();
        let (column, row) = size.middle();
        // The window has a title bar of 32 points above the canvas.
        Ok(app.place(&state, app.size().1 - 32., column as f64 * STEP.0 + x, row as f64 * STEP.1 + y))
    }

    fn movement(&mut self, test: &str, size: Size, app: &App) -> Result<()> {
        let corner = self.on_middle_card(size, app, 0., 0.)?;
        let unit = self.on_middle_card(size, app, 1., 0.)?.x - corner.x;
        let place = |x: f64, y: f64| CGPoint { x: corner.x + x * unit, y: corner.y + y * unit };
        let (start, end) = match test {
            "pan" | "pan-save" | "pan-far" | "pan-stream" => {
                if test == "pan-save" {
                    // A moved card is saved 0.4 s later, which is in the middle of the pan.
                    let head = place(CARD.0 / 2., 16.);
                    app.activate(head)?;
                    app.mouse(CGEventType::LeftMouseDown, head);
                    for step in 1..=8 {
                        app.mouse(CGEventType::LeftMouseDragged, CGPoint { x: head.x, y: head.y + step as f64 });
                        wait_until(now() + self.interval);
                    }
                    app.mouse(CGEventType::LeftMouseUp, CGPoint { x: head.x, y: head.y + 8. });
                }
                if test == "pan-stream" {
                    self.ask(app, place(60., 80.))?;
                }
                app.point(place(CARD.0 + 32., 100.)); // Empty canvas between two cards.
                self.inputs(1., |time, step, count| {
                    let angle = time * std::f64::consts::TAU;
                    app.scroll((14. * angle.cos()).round() as i32, (14. * angle.sin()).round() as i32, phase(step, count));
                })
            }
            "zoom" | "zoom-full" => {
                app.point(place(CARD.0 / 2., CARD.1 / 2.));
                // Out until every card is a few letters wide, then back in.
                let each = (6f64.ln() / (0.6 / self.interval * INPUTS_PER_REFRESH)).exp();
                self.inputs(1.2, |time, step, count| app.pinch(if time < 0.6 { 1. / each - 1. } else { each - 1. }, phase(step, count)))
            }
            "drag" | "select" => {
                let from = if test == "drag" { place(CARD.0 / 2., 16.) } else { place(60., 80.) };
                app.activate(from)?;
                app.mouse(CGEventType::LeftMouseDown, from);
                let mut at = from;
                let times = self.inputs(0.9, |time, _, _| {
                    let angle = time / 0.9 * std::f64::consts::TAU;
                    at = if test == "drag" {
                        CGPoint { x: at.x + 5. * angle.cos(), y: at.y + 5. * angle.sin() }
                    } else {
                        CGPoint { x: from.x + 100. + 100. * (angle * 3.).sin(), y: from.y + 250. * time / 0.9 }
                    };
                    app.mouse(CGEventType::LeftMouseDragged, at);
                });
                app.mouse(CGEventType::LeftMouseUp, at);
                times
            }
            _ => {
                app.activate(place(CARD.0 / 2., 250.))?;
                self.inputs(1., |time, step, count| app.scroll(0, if time < 0.5 { -8 } else { 8 }, phase(step, count)))
            }
        };
        if test == "pan-stream" && self.server.times().1.is_some() {
            bail!("The answer ended before the pan did.");
        }
        app.settle()?;
        let log = app.log()?;
        if test == "pan-save" && !log.saves.iter().any(|save| (start..end).contains(save)) {
            bail!("The app saved nothing during the pan.");
        }
        let Some(motion) = score::motion(&log, start, end, self.interval, test == "select") else { bail!("Nothing moved during {test}.") };
        if motion.frames < 20 {
            bail!("Only {} frames moved during {test} on the {} canvas, so the input did not reach what it should move.", motion.frames, size.name());
        }
        let Motion { missed, nothing_due, late, worst_gap, delays, delays_from_sent, .. } = motion;
        let canvas = size.name();
        let refreshes: Vec<f64> = delays.iter().map(|delay| (delay / 1000. / self.interval).round()).collect();
        self.add(test, canvas, "missed refreshes", [missed as f64]);
        self.add(test, canvas, "worst gap, refreshes", [worst_gap]);
        self.add(test, canvas, "late, ms per s", [late]);
        self.add(test, canvas, "delay, refreshes", refreshes);
        self.add(test, canvas, "delay, ms", delays);
        self.add(test, canvas, "delay from sending, ms", delays_from_sent);
        self.add(test, canvas, "refreshes without input", [nothing_due as f64]);
        self.add(test, canvas, "longest block, ms", [score::longest_block(&log, start, end)]);
        Ok(())
    }

    /// Sends inputs at an even pace and returns when the first and the last were sent.
    fn inputs(&self, seconds: f64, mut send: impl FnMut(f64, usize, usize)) -> (f64, f64) {
        let pace = self.interval / INPUTS_PER_REFRESH;
        let count = (seconds / pace).round() as usize;
        let start = now() + 0.01;
        for step in 0..count {
            wait_until(start + step as f64 * pace);
            send(step as f64 * pace, step, count);
        }
        (start - 0.001, now() + 0.001)
    }

    /// Prints every measurement. Returns whether all limits hold.
    fn report(&self, rate: f64) -> bool {
        println!("Display at {rate:.0} Hz. {RUNS} runs. Canvases of {} and {} cards, {} bytes of Markdown per card.", Size::Small.cards(), Size::Large.cards(), canvases::answer("1-1").len());
        println!("{:<10} {:<6} {:<24} {:>8} {:>8} {:>8} {:>14}", "TEST", "CANVAS", "MEASURE", "MEDIAN", "P99", "WORST", "LIMIT");
        let mut is_good = true;
        for ((test, canvas, measure), values) in &self.results {
            let mut values = values.clone();
            values.sort_by(f64::total_cmp);
            let (median, worst) = (values[values.len() / 2], values[values.len() - 1]);
            let p99 = values[((values.len() as f64 * 0.99).ceil() as usize).max(1) - 1];
            let verdict = limit(TESTS[*test], measure).map(|limit| {
                let (judged, by) = match limit.by {
                    By::Median => (median, "median"),
                    By::Worst => (worst, "worst"),
                };
                let holds = judged <= limit.value;
                is_good &= holds;
                format!("{by} {:>5} {}", limit.value, if holds { "ok" } else { "MISS" })
            });
            println!("{:<10} {:<6} {:<24} {:>8.1} {:>8.1} {:>8.1} {:>14}", TESTS[*test], canvas, measure, median, p99, worst, verdict.unwrap_or_default());
        }
        is_good
    }
}

/// The limits of CONSTRAINTS.md.
fn limit(test: &str, measure: &str) -> Option<Limit> {
    let (value, by) = match (test, measure) {
        ("launch", "ready, ms") => (260., By::Median),
        ("stream" | "pan-stream", "longest block, ms") => (10., By::Median),
        ("open", "ready, ms") => (200., By::Median),
        ("launch" | "open", "longest block, ms") => return None,
        (_, "longest block, ms") => (14., By::Median),
        (_, "missed refreshes") => (0., By::Worst),
        (_, "late, ms per s") => (0.1, By::Worst),
        (_, "worst gap, refreshes") => (1.1, By::Worst),
        (_, "delay, refreshes") => (2., By::Worst),
        (_, "delay, ms") => (33., By::Worst),
        _ => return None,
    };
    Some(Limit { value, by })
}

/// A gesture starts with one phase, goes on with another and ends with a third.
fn phase(step: usize, count: usize) -> i64 {
    match step {
        0 => 1,
        step if step + 1 == count => 4,
        _ => 2,
    }
}
