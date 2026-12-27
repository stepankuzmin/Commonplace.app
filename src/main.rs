use gpui::{App, AppContext, Bounds, Context, Focusable, KeyBinding, QuitMode, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, px, size};
use rabbithole::{
    canvas::{self, Canvas, camera::Camera, card::read_cards},
    theme::Theme,
};
use std::path::{Path, PathBuf};

fn main() {
    #[cfg(feature = "bench")]
    rabbithole::bench::install();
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
        let opening = cx.open_window(options, |window, cx| {
            let canvas = cx.new(Canvas::new);
            window.focus(&canvas.focus_handle(cx), cx);
            if let Some(file) = first {
                canvas.update(cx, |_, cx| open(file, cx));
            }
            canvas
        });
        cx.spawn(async move |cx| {
            let window: WindowHandle<Canvas> = opening.await.expect("a window can be opened");
            #[cfg(feature = "bench")]
            cx.update(|cx| rabbithole::bench::print_costs(window, cx));
            use futures::StreamExt;
            while let Some(list) = received.next().await {
                if let Some(file) = list.iter().rev().find_map(|address| file_from(address)) {
                    let _ = window.update(cx, |_, _, cx| open(file, cx));
                }
            }
        })
        .detach();
    });
}

fn open(file: PathBuf, cx: &mut Context<Canvas>) {
    let text_system = cx.text_system().clone();
    let reading = cx.background_executor().spawn(async move { read(&file, &text_system) });
    cx.spawn(async move |canvas, cx| match reading.await {
        Ok((cards, camera)) => {
            let _ = canvas.update(cx, |canvas, cx| canvas.show(cards, camera, cx));
        }
        Err(error) => eprintln!("The file could not be opened. {error:#}"),
    })
    .detach();
}

fn read(file: &Path, text_system: &std::sync::Arc<gpui::TextSystem>) -> anyhow::Result<(Vec<canvas::card::Card>, Option<Camera>)> {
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
