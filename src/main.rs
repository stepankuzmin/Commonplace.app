use gpui::{App, AppContext, Bounds, Context, Focusable, KeyBinding, QuitMode, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, px, size};
use objc2::{msg_send, runtime::AnyObject};
use rabbithole::{
    canvas::{self, Canvas, camera::Camera, card::read_cards},
    theme::Theme,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// The cards of a document and where it was last looked at.
type Contents = (Vec<canvas::card::Card>, Option<Camera>);
type Reading = Task<anyhow::Result<Contents>>;

/// How long the window may wait for its first document before it opens empty.
const FIRST_FRAME: Duration = Duration::from_millis(100);

fn main() {
    #[cfg(feature = "bench")]
    rabbithole::bench::install();
    // Finding the graphics processor takes a while, and GPUI does it when the window opens. By then it is known.
    std::thread::spawn(|| drop(objc2_metal::MTLCopyAllDevices()));
    let app = gpui_platform::application().with_quit_mode(QuitMode::LastWindowClosed);
    let (urls, mut received) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |list| {
        let _ = urls.unbounded_send(list);
    });
    let first = std::env::args().nth(1).map(PathBuf::from);
    app.run(move |cx: &mut App| {
        cx.set_global(Theme::for_appearance(cx.window_appearance()));
        cx.bind_keys([KeyBinding::new("cmd-c", canvas::Copy, Some("Canvas")), KeyBinding::new("cmd-a", canvas::SelectAll, Some("Canvas"))]);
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
        let reading = first.map(|file| start_reading(file, cx));
        let opening = cx.open_window(options, |window, cx| {
            let canvas = cx.new(Canvas::new);
            window.focus(&canvas.focus_handle(cx), cx);
            if let Some(reading) = reading {
                // A long document may take longer. Then it appears when it is ready.
                match cx.foreground_executor().block_with_timeout(FIRST_FRAME, reading) {
                    Ok(result) => canvas.update(cx, |canvas, cx| show(result, canvas, cx)),
                    Err(rest) => canvas.update(cx, |_, cx| show_later(rest, cx)),
                }
            }
            canvas
        });
        cx.spawn(async move |cx| {
            let window: WindowHandle<Canvas> = opening.await.expect("a window can be opened");
            let _ = window.update(cx, |_, window, _| draw_now(window));
            #[cfg(feature = "bench")]
            cx.update(|cx| rabbithole::bench::print_costs(window, cx));
            use futures::StreamExt;
            while let Some(list) = received.next().await {
                if let Some(file) = last_file(&list) {
                    let _ = window.update(cx, |_, _, cx| {
                        let reading = start_reading(file, cx);
                        show_later(reading, cx);
                    });
                }
            }
        })
        .detach();
    });
}

fn start_reading(file: PathBuf, cx: &App) -> Reading {
    let text_system = cx.text_system().clone();
    cx.background_executor().spawn(async move { read(&file, &text_system) })
}

fn show(result: anyhow::Result<Contents>, canvas: &mut Canvas, cx: &mut Context<Canvas>) {
    match result {
        Ok((cards, camera)) => canvas.show(cards, camera, cx),
        Err(error) => eprintln!("The file could not be opened. {error:#}"),
    }
}

fn show_later(reading: impl Future<Output = anyhow::Result<Contents>> + 'static, cx: &mut Context<Canvas>) {
    cx.spawn(async move |canvas, cx| {
        let result = reading.await;
        let _ = canvas.update(cx, |canvas, cx| show(result, canvas, cx));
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

fn read(file: &Path, text_system: &std::sync::Arc<gpui::TextSystem>) -> anyhow::Result<Contents> {
    let file: serde_json::Value = serde_json::from_slice(&std::fs::read(file)?)?;
    let hole = &file["hole"];
    let view = &hole["view_state"]["view"];
    let number = |name: &str| view[name].as_f64().map(|n| n as f32);
    let camera = (|| Some(Camera { x: number("x")?, y: number("y")?, scale: number("scale")? }))();
    Ok((read_cards(hole, text_system), camera))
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
