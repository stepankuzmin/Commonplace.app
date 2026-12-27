use anyhow::Context as _;
use gpui::{App, AppContext, Bounds, Context, Focusable, QuitMode, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, px, size};
use objc2::{msg_send, runtime::AnyObject};
use rabbithole::{
    canvas::{
        self, Canvas,
        card::{Card, read_cards},
    },
    composer, controls,
    hole::Hole,
    icons::Icons,
    settings::{self, questions::Questions}, settings_sheet,
    store::{Saver, Store},
    theme::Theme,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::PathBuf,
    time::Duration,
};

/// A Rabbithole and its cards.
type Contents = (Hole, Vec<Card>);
type Reading = Task<anyhow::Result<Contents>>;

/// The Rabbithole that was open last, by its id.
const LAST: &str = "last-hole";

/// How long the window may wait for its first document before it opens empty.
const FIRST_FRAME: Duration = Duration::from_millis(100);

fn main() {
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        if let Err(error) = rabbithole::mcp::run(Store::standard(), std::io::stdin().lock(), std::io::stdout()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(feature = "bench")]
    rabbithole::bench::install();
    // Finding the graphics processor takes a while, and GPUI does it when the window opens. By then it is known.
    std::thread::spawn(|| drop(objc2_metal::MTLCopyAllDevices()));
    let app = gpui_platform::application().with_assets(Icons).with_quit_mode(QuitMode::LastWindowClosed);
    let (urls, mut received) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |list| {
        let _ = urls.unbounded_send(list);
    });
    let first = std::env::args().nth(1).map(PathBuf::from);
    app.run(move |cx: &mut App| {
        cx.set_global(Theme::for_appearance(cx.window_appearance()));
        gpui_base::init(cx);
        cx.bind_keys(composer::keys());
        cx.bind_keys(canvas::keys());
        cx.bind_keys(controls::keys());
        cx.bind_keys(settings_sheet::keys());
        let window_size = size(px(1280.), px(800.));
        // The benchmark can also measure a window that fills the display.
        #[cfg(feature = "bench")]
        let window_size = if std::env::var_os("RABBITHOLE_BENCH_LARGE_WINDOW").is_some() { cx.primary_display().map_or(window_size, |display| display.bounds().size) } else { window_size };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, window_size, cx))),
            titlebar: Some(TitlebarOptions { title: Some("Rabbithole".into()), ..Default::default() }),
            window_min_size: Some(size(px(640.), px(420.))),
            ..Default::default()
        };
        // Reading starts before the window opens, so that the first frame already shows the document.
        let first = first.or_else(|| received.try_recv().ok().and_then(|list| last_file(&list)));
        let store = Store::standard();
        canvas::card::set_reading_scale(settings::reading_scale(&store));
        let last = store.preferences().get(LAST).and_then(|id| id.as_str()).map(str::to_string);
        let source = first.map(Source::File).or(last.map(Source::Saved));
        let reading = source.map(|source| start_reading(source, &store, cx));
        let saver = Saver::new(store.clone(), |error| {
            #[cfg(feature = "bench")]
            rabbithole::bench::note(format!("saved {:.6}", rabbithole::bench::now()));
            if let Some(error) = error {
                eprintln!("The Rabbithole could not be saved. {error:#}");
            }
        });
        canvas::agent::prepare(&store, cx);
        let canvas_store = store.clone();
        let opening = cx.open_window(options, move |window, cx| {
            let canvas = cx.new(|cx| Canvas::new(canvas_store, saver, cx));
            window.focus(&canvas.focus_handle(cx), cx);
            if let Some(reading) = reading {
                // A long document may take longer. Then it appears when it is ready.
                match cx.foreground_executor().block_with_timeout(FIRST_FRAME, reading) {
                    Ok(result) => canvas.update(cx, |canvas, cx| show(result, canvas, window, cx)),
                    Err(rest) => canvas.update(cx, |_, cx| show_later(rest, window, cx)),
                }
            }
            // Quitting from the Dock or a logout closes no window, so both ways save.
            let closing = canvas.downgrade();
            window.on_window_should_close(cx, move |_, cx| closing.update(cx, |canvas, cx| canvas.close(cx)).is_ok());
            let quitting = canvas.downgrade();
            cx.on_app_quit(move |cx| {
                let _ = quitting.update(cx, |canvas, cx| canvas.close(cx));
                async {}
            })
            .detach();
            canvas
        });
        cx.spawn(async move |cx| {
            let window: WindowHandle<Canvas> = opening.await.expect("a window can be opened");
            let _ = window.update(cx, |_, window, _| draw_now(window));
            #[cfg(feature = "bench")]
            cx.update(|cx| {
                rabbithole::bench::print_costs(window, cx);
                rabbithole::bench::play_script(window, draw_now, cx);
            });
            cx.update(|cx| canvas::agent::listen(&store, cx));
            use futures::StreamExt;
            while let Some(list) = received.next().await {
                if let Some(file) = last_file(&list) {
                    let _ = window.update(cx, |_, window, cx| {
                        let reading = start_reading(Source::File(file), &store, cx);
                        show_later(reading, window, cx);
                    });
                }
            }
        })
        .detach();
    });
}

enum Source {
    /// A file from elsewhere. The app works on its own copy.
    File(PathBuf),
    Saved(String),
}

fn start_reading(source: Source, store: &Store, cx: &App) -> Reading {
    let (store, text_system) = (store.clone(), cx.text_system().clone());
    cx.background_executor().spawn(async move {
        let hole = match source {
            Source::File(file) => rabbithole::ingest::open(&store, &file)?,
            Source::Saved(id) => store.load(&id)?.context("It is not in the app's folder any more.")?,
        };
        store.set_preference(LAST, Some(&hole.id))?;
        // The cards show what the quick questions are called now.
        Questions::load(&store);
        let cards = read_cards(&hole, &text_system);
        Ok((hole, cards))
    })
}

fn show(result: anyhow::Result<Contents>, canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>) {
    match result {
        Ok((hole, cards)) => canvas.show(hole, cards, window, cx),
        Err(error) => canvas.file_error(error, cx),
    }
}

fn show_later(reading: impl Future<Output = anyhow::Result<Contents>> + 'static, window: &mut Window, cx: &mut Context<Canvas>) {
    cx.spawn_in(window, async move |canvas, cx| {
        let result = reading.await;
        let _ = canvas.update_in(cx, |canvas, window, cx| show(result, canvas, window, cx));
    })
    .detach();
}

/// Draws the window at the end of this turn of the event loop.
///
/// macOS drops the first frame of a new window, and GPUI draws the second one only after its display timer has started.
fn draw_now(window: &mut Window) {
    window.refresh();
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return };
    // SAFETY: The handle holds the live view of this window, and this runs on the main thread.
    unsafe {
        let view: &AnyObject = handle.ns_view.cast().as_ref();
        let _: () = msg_send![view, setNeedsDisplay: true];
    }
}

/// The last file in a list of file:// addresses.
fn last_file(list: &[String]) -> Option<PathBuf> {
    list.iter().rev().find_map(|address| file_from(address))
}

/// The path in a file:// address.
fn file_from(address: &str) -> Option<PathBuf> {
    let encoded = address.strip_prefix("file://")?;
    let mut path = Vec::with_capacity(encoded.len());
    let mut bytes = encoded.bytes();
    while let Some(byte) = bytes.next() {
        path.push(match byte {
            b'%' => u8::from_str_radix(std::str::from_utf8(&[bytes.next()?, bytes.next()?]).ok()?, 16).ok()?,
            _ => byte,
        });
    }
    Some(PathBuf::from(String::from_utf8(path).ok()?))
}
