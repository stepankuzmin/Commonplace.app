use futures::StreamExt;
use gpui::{App, QuitMode};
use commonplace::{
    canvas, composer, controls,
    icons::Icons,
    menu_bar, settings, settings_sheet,
    store::Store,
    theme::Theme,
    window::{self, Source},
};
use objc2_core_graphics::{CGDisplayCopyDisplayMode, CGMainDisplayID};
use std::path::PathBuf;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        if let Err(error) = commonplace::mcp::run(Store::standard(), std::io::stdin().lock(), std::io::stdout()) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("tool") {
        let words: Vec<String> = std::env::args().skip(2).collect();
        let is_done = match commonplace::mcp::line::run(&Store::standard(), &words, &mut std::io::stdin()) {
            Ok(result) => {
                println!("{result}");
                !result["error"].is_string()
            }
            Err(error) => {
                eprintln!("{error:#}");
                false
            }
        };
        std::process::exit(i32::from(!is_done));
    }
    canvas::pace::watch();
    #[cfg(feature = "bench")]
    commonplace::bench::install();
    // Finding the graphics processor takes a while, and GPUI does it when the window opens. By then it is known.
    std::thread::spawn(|| drop(objc2_metal::MTLCopyAllDevices()));
    // The first question about a display connects to macOS, which goes on while GPUI reads the keyboard layout.
    std::thread::spawn(|| drop(CGDisplayCopyDisplayMode(CGMainDisplayID())));
    // Closing the window leaves the app in the Dock, where agents still reach it.
    let app = gpui_platform::application().with_assets(Icons).with_quit_mode(QuitMode::Explicit);
    let (urls, mut received) = futures::channel::mpsc::unbounded::<Vec<String>>();
    app.on_open_urls(move |list| {
        let _ = urls.unbounded_send(list);
    });
    app.on_reopen(|cx| window::show(Source::Last, cx));
    let first = std::env::args().nth(1).map(PathBuf::from);
    app.run(move |cx: &mut App| {
        cx.set_global(Theme::for_appearance(cx.window_appearance()));
        gpui_base::init(cx);
        commonplace::motion::follow_system(cx);
        cx.bind_keys(composer::keys());
        cx.bind_keys(canvas::keys());
        cx.bind_keys(controls::keys());
        cx.bind_keys(settings_sheet::keys());
        let store = Store::standard();
        canvas::card::set_reading_scale(settings::reading_scale(&store));
        canvas::card::load_fonts(&store, cx.text_system());
        window::prepare(store.clone(), cx);
        canvas::agent::prepare(&store, cx);
        let first = first.or_else(|| received.try_recv().ok().and_then(|list| last_file(&list)));
        let opening = window::open(first.map_or(Source::Last, Source::File), cx);
        cx.spawn(async move |cx| {
            let _window = opening.await.expect("a window can be opened");
            #[cfg(feature = "bench")]
            cx.update(|cx| {
                commonplace::bench::print_costs(_window, canvas::CanvasView::bench_step, cx);
                commonplace::bench::play_script(_window.into(), window::draw_now, cx);
            });
            // Neither the menu bar nor agents are needed for the first frame.
            cx.update(menu_bar::install);
            cx.update(|cx| canvas::agent::listen(&store, cx));
            window::open_drafts(&store, cx).await;
            while let Some(list) = received.next().await {
                if let Some(file) = last_file(&list) {
                    cx.update(|cx| window::show(Source::File(file), cx));
                }
            }
        })
        .detach();
    });
}

/// The last file in a list of file:// addresses.
fn last_file(list: &[String]) -> Option<PathBuf> {
    list.iter().rev().find_map(|address| Some(commonplace::ingest::decode(address.strip_prefix("file://")?)?.into()))
}
