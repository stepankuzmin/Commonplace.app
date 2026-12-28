//! Reads commands from the file in MINDMAP_DRIVE and sends them to the window as events, for testing the real app.
//! It is compiled only with the `drive` feature. scripts/drive.sh explains the commands.

use crate::{mindmap::MindMap, settings::Settings};
use gpui::{
    AnyWindowHandle, App, AsyncApp, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, PlatformInput, Point,
    ScrollDelta, ScrollEvent, TouchPhase, Window, WindowHandle, point, px,
};
use serde_json::json;
use std::time::{Duration, Instant};

pub fn start(window: WindowHandle<MindMap>, cx: &mut App) {
    let Ok(file) = std::env::var("MINDMAP_DRIVE") else { return };
    let script: &str = std::fs::read_to_string(file).expect("the script can be read").leak();
    cx.spawn(async move |cx| {
        for line in script.lines().filter(|line| !line.trim().is_empty() && !line.starts_with('#')) {
            println!("> {line}");
            run(line, window, cx).await;
            if std::env::var_os("MINDMAP_DRIVE_SHOW").is_none() {
                draw(window, cx);
            }
        }
    })
    .detach();
}

/// A hidden window gets no frames from the display, so ask for one.
fn draw(window: WindowHandle<MindMap>, cx: &mut AsyncApp) {
    let _ = AnyWindowHandle::from(window).update(cx, |_, window, cx| window.draw(cx).clear(cx));
}

fn send(event: PlatformInput, window: &mut Window, cx: &mut App) {
    window.dispatch_event(event, cx);
}

fn mouse(kind: &str, position: Point<gpui::Pixels>, clicks: usize, modifiers: Modifiers) -> PlatformInput {
    let button = MouseButton::Left;
    match kind {
        "down" => PlatformInput::MouseDown(MouseDownEvent { button, position, modifiers, click_count: clicks, first_mouse: false }),
        "up" => PlatformInput::MouseUp(MouseUpEvent { button, position, modifiers, click_count: clicks }),
        "drag" => PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: Some(button), modifiers }),
        _ => PlatformInput::MouseMove(MouseMoveEvent { position, pressed_button: None, modifiers }),
    }
}

async fn run(line: &'static str, window: WindowHandle<MindMap>, cx: &mut AsyncApp) {
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let n: Vec<f32> = rest.split(' ').filter_map(|n| n.parse().ok()).collect();
    let at = |i: usize| point(px(n[i]), px(n[i + 1]));
    let executor = cx.background_executor().clone();
    let pause = |ms: u64| executor.timer(Duration::from_millis(ms));
    let dispatch = |event: PlatformInput, cx: &mut AsyncApp| AnyWindowHandle::from(window).update(cx, |_, window, cx| send(event, window, cx)).expect("the window is open");
    let plain = Modifiers::default();
    match command {
        "wait" => pause(n[0] as u64).await,
        "move" => dispatch(mouse("move", at(0), 0, plain), cx),
        "press" => dispatch(mouse("down", at(0), 1, plain), cx),
        "release" => dispatch(mouse("up", at(0), 1, plain), cx),
        "click" => {
            let clicks = n.get(2).map_or(1, |n| *n as usize);
            dispatch(mouse("move", at(0), 0, plain), cx);
            draw(window, cx);
            pause(20).await;
            for click in 1..=clicks {
                dispatch(mouse("down", at(0), click, plain), cx);
                pause(20).await;
                dispatch(mouse("up", at(0), click, plain), cx);
                pause(20).await;
            }
        }
        "right-click" => {
            let event = MouseDownEvent { button: MouseButton::Right, position: at(0), modifiers: plain, click_count: 1, first_mouse: false };
            dispatch(PlatformInput::MouseDown(event), cx);
        }
        "sh" => assert!(std::process::Command::new("sh").args(["-c", rest]).status().expect("sh runs").success()),
        // Imports a file as if the user had picked it. The system dialog cannot be scripted from here.
        "import" => {
            let text = crate::transfer::read(rest.as_ref()).expect("a readable file");
            window.update(cx, |map, window, cx| map.import(&text, window, cx)).expect("the window is open");
        }
        "webpage" => {
            window.update(cx, |map, window, cx| {
                map.address.update(cx, |field, cx| field.set_text(rest, cx));
                map.import_webpage(window, cx);
            })
            .expect("the window is open");
        }
        "drag" => {
            let (from, to) = (at(0), at(2));
            dispatch(mouse("move", from, 0, plain), cx);
            pause(20).await;
            dispatch(mouse("down", from, 1, plain), cx);
            for step in 1..=10 {
                draw(window, cx);
                pause(16).await;
                dispatch(mouse("drag", from + (to - from) * (step as f32 / 10.), 1, plain), cx);
            }
            pause(20).await;
            dispatch(mouse("up", to, 1, plain), cx);
        }
        // scroll X Y DX DY COUNT: one trackpad gesture. wheel: the same without gesture phases.
        "scroll" | "wheel" => {
            let count = n.get(4).map_or(1, |n| *n as usize);
            for step in 0..count + 1 {
                let touch_phase = match step {
                    _ if command == "wheel" => TouchPhase::Moved,
                    0 => TouchPhase::Started,
                    s if s == count => TouchPhase::Ended,
                    _ => TouchPhase::Moved,
                };
                let amount = if step == count { point(px(0.), px(0.)) } else { at(2) };
                let event = ScrollEvent { position: at(0), delta: ScrollDelta::Pixels(amount), touch_phase, ..Default::default() };
                dispatch(PlatformInput::Scroll(event), cx);
                draw(window, cx);
                pause(16).await;
            }
        }
        "pinch" => dispatch(PlatformInput::Pinch(PinchEvent { position: at(0), delta: n[2], ..Default::default() }), cx),
        "key" => {
            let keystroke = Keystroke::parse(rest).expect("a keystroke");
            AnyWindowHandle::from(window).update(cx, |_, window, cx| { window.dispatch_keystroke(keystroke, cx); }).expect("the window is open");
        }
        "type" => {
            for letter in rest.chars() {
                let key = if letter == ' ' { "space".into() } else { letter.to_lowercase().to_string() };
                let keystroke = Keystroke { modifiers: plain, key, key_char: Some(letter.into()), ..Default::default() };
                AnyWindowHandle::from(window).update(cx, |_, window, cx| { window.dispatch_keystroke(keystroke, cx); }).expect("the window is open");
                draw(window, cx);
                pause(8).await;
            }
        }
        "set" => {
            let (key, value) = rest.split_once(' ').expect("a name and a value");
            let value: serde_json::Value = serde_json::from_str(value).expect("JSON");
            cx.update(|cx| {
                cx.global_mut::<Settings>().set(key, value).expect("settings can be saved");
                crate::settings::apply_theme(cx.window_appearance(), cx);
            });
        }
        "session-key" => cx.update(|cx| cx.global_mut::<Settings>().session_key = Some(rest.into())),
        "shot" => {
            let path = rest.to_string();
            AnyWindowHandle::from(window).update(cx, |_, window, _| window.render_to_image().expect("a picture").save(path).expect("the picture can be saved")).expect("the window is open");
        }
        // Pictures any other window of the app.
        "shot-front" => {
            let path = rest.to_string();
            cx.update(|cx| {
                let front = cx.windows().into_iter().find(|w| w.window_id() != window.window_id()).expect("a second window");
                front.update(cx, |_, window, cx| window.draw(cx).clear(cx)).expect("open");
                front.update(cx, |_, window, _| window.render_to_image().expect("a picture").save(path).expect("the picture can be saved")).expect("open");
            });
        }
        "window" => {
            let seen = AnyWindowHandle::from(window).update(cx, |_, window, _| (window.visibility(), window.is_window_active(), window.scale_factor()));
            println!("{:?}", seen.expect("the window is open"));
        }
        "settings" => cx.update(crate::settings_window::open),
        "state" => {
            let state = window.read_with(cx, |map, cx| {
                let cards = map.cards.iter().take(12).map(|card| {
                    json!({"name": card.name.as_ref(), "x": card.frame.x, "y": card.frame.y, "w": card.frame.w, "h": card.frame.h, "scroll": card.scroll,
                           "editing": card.editor.is_some(), "answering": card.is_generating(), "failure": card.failure,
                           "selected": map.focused.as_ref() == Some(&card.id), "hidden": card.hidden, "passages": card.passages})
                });
                json!({"count": map.cards.len(), "cards": cards.collect::<Vec<_>>(), "links": map.links, "view": [map.view.x, map.view.y, map.view.scale],
                       "asking": map.owner.is_some(), "quote": map.owner_quote(), "question": map.composer.read(cx).text(), "status": map.status,
                       "reading": map.reading.is_some(), "file": map.files.file})
            });
            println!("{}", state.expect("the window is open"));
        }
        // measure pan|zoom|read FRAMES: sends one event for each frame of the display and reports how frames were spaced.
        "measure" => measure(rest, window, cx).await,
        // cost pan|zoom|read COUNT: the time to handle one event and draw the frame, without the display or the GPU.
        "cost" => {
            let (kind, count) = rest.split_once(' ').expect("what and how often");
            let mut costs = vec![];
            for i in 0..count.parse().expect("a number") {
                let started = Instant::now();
                AnyWindowHandle::from(window).update(cx, |_, window, cx| drop(window.dispatch_event(motion(kind, i, window), cx))).expect("the window is open");
                draw(window, cx);
                costs.push(started.elapsed().as_secs_f64() * 1000.);
                pause(4).await;
            }
            costs.sort_by(f64::total_cmp);
            let at = |part: f64| (costs[((costs.len() - 1) as f64 * part) as usize] * 100.).round() / 100.;
            println!("ms: median {}, 99th percentile {}, worst {}", at(0.5), at(0.99), at(1.));
        }
        // Puts the window above the others without taking the keyboard.
        "raise" => AnyWindowHandle::from(window).update(cx, |_, window, _| raise(window)).expect("the window is open"),
        "quit" => cx.update(|cx| cx.dispatch_action(&crate::actions::Quit)),
        _ => panic!("unknown command {command}"),
    }
}

async fn measure(what: &str, window: WindowHandle<MindMap>, cx: &mut AsyncApp) {
    let (kind, frames) = what.split_once(' ').expect("what and how many frames");
    let (kind, frames) = (kind.to_string(), frames.parse::<usize>().expect("a number"));
    let (done, finished) = futures::channel::oneshot::channel();
    fn step(i: usize, frames: usize, kind: String, mut times: Vec<Instant>, done: futures::channel::oneshot::Sender<Vec<Instant>>, window: &mut Window) {
        window.on_next_frame(move |window, cx| {
            times.push(Instant::now());
            if i == frames {
                let _ = done.send(times);
                return;
            }
            let event = motion(&kind, i, window);
            window.dispatch_event(event, cx);
            step(i + 1, frames, kind, times, done, window);
        });
    }
    AnyWindowHandle::from(window)
        .update(cx, |_, window, _| {
            step(0, frames, kind.clone(), vec![], done, window);
            window.refresh();
        })
        .expect("the window is open");
    let times = finished.await.expect("frames arrive");
    let mut gaps: Vec<f64> = times.windows(2).map(|pair| (pair[1] - pair[0]).as_secs_f64() * 1000.).collect();
    gaps.sort_by(f64::total_cmp);
    let late = gaps.iter().filter(|gap| **gap > 25.).count();
    let report = json!({"measure": kind, "frames": gaps.len(), "median gap ms": gaps[gaps.len() / 2], "worst gap ms": gaps[gaps.len() - 1], "gaps over 25 ms": late});
    println!("{report}");
    let draws = AnyWindowHandle::from(window).update(cx, |_, window, _| {
        let draws = window.frame_duration_snapshot().draw_duration_histogram;
        [0.5, 0.99, 1.].map(|part| draws.value_at_quantile(part) as f64 / 1e6)
    });
    println!("draws since the start, ms: median, 99th percentile, worst {:?}", draws.expect("the window is open"));
}

/// The next event of a movement that goes back and forth.
fn motion(kind: &str, i: usize, window: &Window) -> PlatformInput {
    let position = window.viewport_size().center();
    let forward = if i % 60 < 30 { 1. } else { -1. };
    let touch_phase = if i == 0 { TouchPhase::Started } else { TouchPhase::Moved };
    if kind == "zoom" {
        return PlatformInput::Pinch(PinchEvent { position, delta: 0.02 * forward, phase: touch_phase, ..Default::default() });
    }
    let delta = if kind == "read" { point(px(0.), px(-12. * forward)) } else { point(px(14. * forward), px(9. * forward)) };
    PlatformInput::Scroll(ScrollEvent { position, delta: ScrollDelta::Pixels(delta), touch_phase, ..Default::default() })
}

fn raise(window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return };
    // SAFETY: The handle holds the live view of this window, and this runs on the main thread.
    unsafe {
        let view: &objc2::runtime::AnyObject = handle.ns_view.cast().as_ref();
        let window: *mut objc2::runtime::AnyObject = objc2::msg_send![view, window];
        let _: () = objc2::msg_send![window, orderFrontRegardless];
    }
}
