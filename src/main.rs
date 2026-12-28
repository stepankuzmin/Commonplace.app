mod actions;
mod board;
mod card;
mod cli;
mod document;
#[cfg(feature = "drive")]
mod drive;
mod editor;
mod files;
mod history;
mod icons;
mod markdown;
mod mindmap;
mod panels;
mod provider;
mod settings;
mod settings_window;
#[cfg(test)]
mod tests;
mod text;
mod theme;
mod transfer;

use crate::{mindmap::MindMap, settings::Settings};
use gpui::{App, AppContext, Bounds, QuitMode, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, px, size};
use std::path::PathBuf;

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if arguments.first().is_some_and(|first| first == "ask" || first == "--help") {
        if let Err(error) = cli::run(&arguments) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    let (opened, files) = std::sync::mpsc::channel::<PathBuf>();
    let app = gpui_platform::application().with_assets(icons::Icons).with_quit_mode(QuitMode::LastWindowClosed);
    // Finder sends files as file:// addresses, before the window exists or later.
    let (urls, mut received) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |list| {
        let _ = urls.unbounded_send(list);
    });
    if let Some(file) = arguments.first().filter(|argument| !argument.starts_with('-')) {
        let _ = opened.send(PathBuf::from(file));
    }
    app.run(move |cx: &mut App| {
        cx.set_global(Settings::load(&settings::folder()));
        settings::apply_theme(cx.window_appearance(), cx);
        actions::install(cx);
        cx.on_action(|_: &actions::OpenSettings, cx| settings_window::open(cx));
        // A test keeps its window hidden, so it does not get in the way of the person at the Mac.
        #[cfg(feature = "drive")]
        let (shows, focuses) = (std::env::var_os("MINDMAP_DRIVE_SHOW").is_some(), false);
        #[cfg(not(feature = "drive"))]
        let (shows, focuses) = (true, true);
        let options = WindowOptions {
            show: shows,
            focus: focuses,
            // GPUI halves the frame rate of windows in the background, which would spoil a measurement.
            #[cfg(feature = "drive")]
            inactive_frame_interval: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1024.), px(728.)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("MindMap GPUI".into()), ..Default::default() }),
            window_min_size: Some(size(px(520.), px(418.))),
            ..Default::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            let map = cx.new(|cx| MindMap::new(window, cx));
            let closing = map.downgrade();
            window.on_window_should_close(cx, move |window, cx| closing.update(cx, |map, cx| map.flush(window, cx)).unwrap_or(true));
            map.update(cx, |map, cx| {
                let last = cx.global::<Settings>().text("lastCanvas");
                let file = files.try_recv().ok().or_else(|| (!last.is_empty()).then(|| PathBuf::from(last)));
                match file {
                    Some(file) => drop(map.open(&file, window, cx)),
                    None => window.focus(&gpui::Focusable::focus_handle(map.welcome.read(cx), cx), cx),
                }
            });
            map
        });
        cx.spawn(async move |cx| {
            let window: WindowHandle<MindMap> = match opening.await {
                Ok(window) => window,
                Err(error) => {
                    eprintln!("The window could not be opened. {error:#}");
                    std::process::exit(1);
                }
            };
            cx.update(|cx| {
                if focuses {
                    cx.activate(true);
                }
                cx.on_action(move |_: &actions::Quit, cx| quit(window, cx));
                // The Dock and a logout quit the app without the menu command, so save here too.
                cx.on_app_quit(move |cx| {
                    let _ = window.update(cx, |map, window, cx| {
                        map.flush(window, cx);
                        map.history.finish();
                    });
                    async {}
                })
                .detach();
                #[cfg(feature = "drive")]
                drive::start(window, cx);
            });
            use futures::StreamExt;
            while let Some(list) = received.next().await {
                let paths = list.iter().filter_map(|address| file_from(address));
                if let Some(file) = paths.last() {
                    let _ = window.update(cx, |map, window, cx| map.open(&file, window, cx));
                }
            }
        })
        .detach();
    });
}

fn quit(window: WindowHandle<MindMap>, cx: &mut App) {
    // Saving can fail, for example when another app changed the file. Then the window stays open and says so.
    let is_saved = window.update(cx, |map, window, cx| {
        let is_saved = map.flush(window, cx);
        map.history.finish();
        is_saved
    });
    if is_saved.unwrap_or(true) {
        cx.quit();
    }
}

/// The path in a file:// address.
fn file_from(address: &str) -> Option<PathBuf> {
    let bytes = address.strip_prefix("file://")?.as_bytes();
    let mut path = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| address.strip_prefix("file://")?.get(i + 1..i + 3)).flatten();
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => (path.push(byte), i += 3).1,
            None => (path.push(bytes[i]), i += 1).1,
        }
    }
    Some(PathBuf::from(String::from_utf8(path).ok()?))
}

