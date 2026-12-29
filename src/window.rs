//! The window: where it stands, what it shows first, and how it comes back after someone closed it.

use crate::{
    canvas::{
        Canvas,
        card::{Card, read_cards},
        library,
    },
    book::Book,
    settings::questions::Questions,
    store::{Saver, Store},
    text::layout::set_dark,
    theme::Theme,
};
use futures::StreamExt;
use gpui::{App, AppContext, AsyncApp, Bounds, Context, Focusable, Global, PathPromptOptions, Pixels, PromptButton, PromptLevel, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, point, px, size};
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

/// A book and its cards.
type Contents = (Book, Vec<Card>);
type Reading = Task<anyhow::Result<Contents>>;

/// How long the window may wait for its first document before it opens empty.
const FIRST_FRAME: Duration = Duration::from_millis(100);
/// macOS drops the first frame of a new window, and one that comes sooner after it. The display timer would draw the next one only after 35 ms.
const SECOND_FRAME: Duration = Duration::from_millis(20);
/// The preference with the place of the window.
const PLACE: &str = "window";
const STEP: Pixels = px(28.);

/// What the window shows.
pub enum Source {
    /// The book that was open last.
    Last,
    /// A file from elsewhere. The app works on its own copy.
    File(PathBuf),
    /// A book that the app has, by its id.
    Book(String),
    /// Nothing. The person chooses or creates a book there.
    Empty,
}

/// What stays when there is no window.
struct Desk {
    store: Store,
    saver: Saver,
    /// Where the window is now, and on which display.
    place: Rc<RefCell<Option<Value>>>,
    is_opening: bool,
    /// A file that arrived while the window was opening.
    next: Option<PathBuf>,
}

impl Global for Desk {}

pub fn prepare(store: Store, cx: &mut App) {
    store.tidy();
    let (sender, mut results) = futures::channel::mpsc::unbounded();
    let saver = Saver::new(store.clone(), move |error| {
        #[cfg(feature = "bench")]
        crate::bench::note(format!("saved {:.6}", crate::bench::now()));
        let _ = sender.unbounded_send(error.map(|error| format!("{error:#}")));
    });
    cx.set_global(Desk { store, saver, place: Default::default(), is_opening: false, next: None });
    cx.spawn(async move |cx| {
        let mut last = None;
        while let Some(result) = results.next().await {
            // The app tries again every two seconds, and says it once.
            if result != last
                && let Some(error) = &result
            {
                eprintln!("The book could not be saved. {error}");
                cx.update(|cx| front(cx).map(|window| window.update(cx, |canvas, _, cx| canvas.say_unsaved(error, cx))));
            }
            last = result;
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        // Quitting from the Dock or a logout closes no window, so both ways save.
        for window in all(cx) {
            let _ = window.update(cx, |canvas, window, cx| canvas.close(window, cx));
        }
        crate::canvas::agent::leave(cx);
        cx.global::<Desk>().saver.flush();
        keep_place(cx);
        async {}
    })
    .detach();
}

/// Saves a document that no window shows.
pub fn save(book: Book, cx: &App) {
    cx.global::<Desk>().saver.save(book, false);
}

pub fn all(cx: &App) -> Vec<WindowHandle<Canvas>> {
    cx.windows().into_iter().filter_map(|window| window.downcast::<Canvas>()).collect()
}

/// The window that the person works in, or else any one.
pub fn front(cx: &App) -> Option<WindowHandle<Canvas>> {
    let windows = all(cx);
    let active = cx.active_window().filter(|active| windows.iter().any(|window| window.window_id() == active.window_id()));
    active.and_then(|window| window.downcast::<Canvas>()).or_else(|| windows.first().copied())
}

/// The window that shows a book. A window that is being changed now is not found.
pub fn showing(book: &str, cx: &App) -> Option<WindowHandle<Canvas>> {
    all(cx).into_iter().find(|window| window.read(cx).is_ok_and(|canvas| canvas.has_book(book)))
}

/// Does the same in every other window, such as after a setting has changed.
pub fn in_others(window: &Window, cx: &mut App, act: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>)) {
    for other in all(cx).into_iter().filter(|other| other.window_id() != window.window_handle().window_id()) {
        let _ = other.update(cx, &act);
    }
}

/// Ends the app after every window has said that its book may leave the screen.
pub fn quit(cx: &mut App) {
    let windows = all(cx);
    cx.spawn(async move |cx| {
        for window in windows {
            // A window that was closed in the meantime has nothing to say.
            let settled = window.update(cx, |canvas, window, cx| {
                if canvas.needs_answer() {
                    window.activate_window();
                }
                canvas.let_go(window, cx)
            });
            if let Ok(settled) = settled
                && !settled.await
            {
                return;
            }
        }
        cx.update(|cx| cx.quit());
    })
    .detach();
}

/// Opens a window for every book that no file has and no window shows, such as after the app was ended.
pub async fn open_drafts(store: &Store, cx: &mut AsyncApp) {
    for id in store.drafts() {
        if cx.update(|cx| showing(&id, cx).is_none()) {
            cx.update(|cx| open(Source::Book(id), cx)).await;
        }
    }
}

/// Asks once for a folder for the books of the old library, and saves them there as files.
pub async fn move_old_books(store: &Store, cx: &mut AsyncApp) {
    let (own, looking) = (store.clone(), store.clone());
    let count = cx.background_spawn(async move { looking.old_books().len() }).await;
    let Some(window) = cx.update(|cx| front(cx)).filter(|_| count > 0) else { return };
    let books = if count == 1 { "your book".to_string() } else { format!("your {count} books") };
    let detail = format!("Commonplace has no library of its own any more. Choose a folder for {books}. Each becomes a .canvas file there. The old library stays where it is, in {}.", store.folder().display());
    let buttons = [PromptButton::ok("Choose Folder…"), PromptButton::cancel("Not Now")];
    let Ok(answer) = window.update(cx, |_, window, cx| window.prompt(PromptLevel::Info, "Your books are files now", Some(&detail), &buttons, cx)) else { return };
    if answer.await != Ok(0) {
        return;
    }
    let chosen = cx.update(|cx| cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Save Books Here".into()) }));
    let Ok(Ok(Some(folder))) = chosen.await else { return };
    let Some(folder) = folder.into_iter().next() else { return };
    let place = folder.clone();
    let moved = cx.background_spawn(async move { own.move_library(&place) }).await;
    let _ = window.update(cx, |canvas, _, cx| canvas.say_moved(moved, folder, cx));
}

/// Shows something in the window, or in a new one.
pub fn show(source: Source, cx: &mut App) {
    let Some(window) = front(cx) else { return open(source, cx).detach() };
    let _ = window.update(cx, |canvas, window, cx| {
        window.activate_window();
        if let Source::File(file) = source {
            canvas.open_path(file, window, cx);
        }
    });
}

/// Opens a window. One opens at a time, so it returns none while another is opening.
pub fn open(source: Source, cx: &mut App) -> Task<Option<WindowHandle<Canvas>>> {
    let desk = cx.global_mut::<Desk>();
    if desk.is_opening {
        if let Source::File(file) = source {
            desk.next = Some(file);
        }
        return Task::ready(None);
    }
    desk.is_opening = true;
    let (store, saver, place) = (desk.store.clone(), desk.saver.clone(), desk.place.clone());
    let saved = store.preferences().get(PLACE).and_then(|place| serde_json::from_str(place.as_str()?).ok());
    let options = options(saved.unwrap_or_default(), cx);
    // Reading starts before the window opens, so that the first frame already shows the document.
    let reading = start_reading(source, &store, cx);
    let opening = cx.open_window(options, move |window, cx| {
        let canvas = cx.new(|cx| Canvas::new(store, saver, cx));
        window.focus(&canvas.focus_handle(cx), cx);
        // GPUI tells VoiceOver where the focus is only if the window gets the keyboard after it was made.
        window.activate_window();
        if let Some(reading) = reading {
            // A long document may take longer. Then it appears when it is ready.
            match cx.foreground_executor().block_with_timeout(FIRST_FRAME, reading) {
                Ok(result) => canvas.update(cx, |canvas, cx| show_contents(result, canvas, window, cx)),
                Err(rest) => canvas.update(cx, |_, cx| show_later(rest, window, cx)),
            }
        }
        canvas.update(cx, |canvas, cx| canvas.look_for_recent(cx));
        canvas.update(cx, |_, cx| {
            // The menu bar follows the window that the person works in, and a file may have another name after a visit to Finder.
            cx.observe_window_activation(window, |canvas, _, cx| canvas.look_for_recent(cx)).detach();
            let own_place = place.clone();
            cx.observe_window_bounds(window, move |_, window, cx| note_place(&own_place, window, cx)).detach();
            note_place(&place, window, cx);
        });
        let closing = canvas.downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            closing.update(cx, |canvas, cx| canvas.may_close(window, cx)).unwrap_or(true)
        });
        canvas
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| cx.global_mut::<Desk>().is_opening = false);
        let window = opened.map_err(|error| eprintln!("The window could not be opened. {error:#}")).ok()?;
        let _ = window.update(cx, |_, window, _| draw_now(window));
        cx.background_executor().timer(SECOND_FRAME).await;
        let _ = window.update(cx, |_, window, _| draw_now(window));
        if let Some(file) = cx.update(|cx| cx.global_mut::<Desk>().next.take()) {
            cx.update(|cx| show(Source::File(file), cx));
        }
        Some(window)
    })
}

/// Writes down the place of the window, on the display it is on.
fn note_place(place: &RefCell<Option<Value>>, window: &Window, cx: &App) {
    let mut place = place.borrow_mut();
    if window.is_fullscreen() {
        // It comes back full, and goes back to the place it had before.
        if let Some(place) = place.as_mut() {
            place["full"] = true.into();
        }
        return;
    }
    // The title bar counts for the place of a window, but not for the size with which it opens.
    let (origin, size) = (window.bounds().origin, window.viewport_size());
    let [x, y, w, h] = [origin.x, origin.y, size.width, size.height].map(f32::from);
    if let Some(display) = window.display(cx).and_then(|display| display.uuid().ok()) {
        *place = Some(json!({ "x": x, "y": y, "w": w, "h": h, "full": false, "display": display.to_string() }));
    }
}

/// Remembers where the window stands.
pub fn keep_place(cx: &mut App) {
    let desk = cx.global::<Desk>();
    let place = desk.place.borrow().clone();
    if let Some(place) = place {
        let _ = desk.store.set_preference(PLACE, Some(&place.to_string()));
    }
}

/// Puts a saved place on a display of a size. It is none when too little of the window would be there.
fn fit(place: &Value, display: gpui::Size<Pixels>) -> Option<Bounds<Pixels>> {
    let part = |name: &str| place[name].as_f64().map(|part| px(part as f32));
    let bounds = Bounds { origin: point(part("x")?, part("y")?), size: size(part("w")?.max(px(640.)), part("h")?.max(px(420.))) };
    let seen = bounds.intersect(&Bounds { origin: Default::default(), size: display });
    // The title bar has to be there, or nobody could move the window.
    let has_title = bounds.origin.y >= px(0.) && bounds.origin.y < display.height - px(60.);
    (seen.size.width >= px(200.) && has_title).then_some(bounds)
}

fn options(place: Value, cx: &App) -> WindowOptions {
    let usual = size(px(1280.), px(800.));
    // The benchmark can also measure a window that fills the display.
    #[cfg(feature = "bench")]
    let usual = if std::env::var_os("COMMONPLACE_BENCH_LARGE_WINDOW").is_some() { cx.primary_display().map_or(usual, |display| display.bounds().size) } else { usual };
    let display = cx.displays().into_iter().find(|display| display.uuid().is_ok_and(|id| id.to_string() == place["display"]));
    let saved = display.and_then(|display| Some((fit(&place, display.bounds().size)?, display.id())));
    let bounds = saved.map_or_else(|| Bounds::centered(None, usual, cx), |(bounds, _)| bounds);
    // A second window stands a little lower than the first, so that both can be seen.
    let has_window = !all(cx).is_empty();
    let bounds = if has_window { bounds + point(STEP, STEP) } else { bounds };
    WindowOptions {
        window_bounds: Some(if place["full"] == true && !has_window { WindowBounds::Fullscreen(bounds) } else { WindowBounds::Windowed(bounds) }),
        display_id: saved.map(|(_, id)| id),
        titlebar: Some(TitlebarOptions { title: Some("Commonplace".into()), ..Default::default() }),
        window_min_size: Some(size(px(640.), px(420.))),
        // `open` gives it the keyboard.
        focus: false,
        ..Default::default()
    }
}

fn start_reading(source: Source, store: &Store, cx: &App) -> Option<Reading> {
    let (store, text_system) = (store.clone(), cx.text_system().clone());
    set_dark(crate::settings::is_dark(&store).unwrap_or(cx.global::<Theme>().is_dark));
    let last = match &source {
        Source::Last => Some(library::first(&store)?),
        Source::Book(id) => Some(id.clone()),
        Source::File(_) => None,
        Source::Empty => return None,
    };
    if last.as_ref().is_some_and(|id| library::has_ended_app(&store, id)) {
        return Some(Task::ready(Err(anyhow::anyhow!("Commonplace ended while it opened the last document, so it started without it. You can open it again from the list."))));
    }
    Some(cx.background_executor().spawn(async move {
        let book = match (source, last) {
            (Source::File(file), _) => crate::ingest::open(&store, &file, &|_| {})?,
            (_, last) => library::open_saved(&store, &last.unwrap_or_default())?,
        };
        library::note_opening(&store, &book.id)?;
        // The cards show what the quick questions are called now.
        Questions::load(&store);
        let cards = read_cards(&book, &text_system);
        Ok((book, cards))
    }))
}

fn show_contents(result: anyhow::Result<Contents>, canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>) {
    match result {
        Ok((book, cards)) => canvas.show(book, cards, window, cx),
        Err(error) => canvas.file_error(error, cx),
    }
}

fn show_later(reading: impl Future<Output = anyhow::Result<Contents>> + 'static, window: &mut Window, cx: &mut Context<Canvas>) {
    cx.spawn_in(window, async move |canvas, cx| {
        let result = reading.await;
        let _ = canvas.update_in(cx, |canvas, window, cx| show_contents(result, canvas, window, cx));
    })
    .detach();
}

/// Gives the title bar and the panels of the Mac the theme of the app, or the theme of the Mac if the person has chosen none.
pub fn set_appearance(is_dark: Option<bool>) {
    let Some(main) = MainThreadMarker::new() else { return };
    // SAFETY: These names are constants of AppKit.
    let name = is_dark.map(|is_dark| unsafe { if is_dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } });
    NSApplication::sharedApplication(main).setAppearance(name.and_then(NSAppearance::appearanceNamed).as_deref());
}

/// Draws the window at the end of this turn of the event loop.
pub fn draw_now(window: &mut Window) {
    window.refresh();
    if let Some(view) = view(window) {
        // SAFETY: Every view has this method, and this runs on the main thread.
        unsafe {
            let _: () = msg_send![&*view, setNeedsDisplay: true];
        }
    }
}

/// The layer that GPUI draws the window into, a CAMetalLayer.
pub fn layer(window: &Window) -> Option<Retained<AnyObject>> {
    // SAFETY: Every view has this method, and this runs on the main thread.
    view(window).and_then(|view| unsafe { msg_send![&*view, layer] })
}

fn view(window: &Window) -> Option<Retained<AnyObject>> {
    let Ok(RawWindowHandle::AppKit(handle)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) else { return None };
    // SAFETY: The handle holds the live view of this window.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn the_app_starts_without_a_document_that_ended_it(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(Theme::light()));
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        let book = Book::new("Title", "Text", None);
        store.save(&book, &book.updated_at).unwrap();
        let start = |cx: &mut gpui::TestAppContext| cx.update(|cx| start_reading(Source::Last, &store, cx)).unwrap();
        assert!(start(cx).await.is_ok(), "the first start opens it");
        assert!(start(cx).await.err().unwrap().to_string().contains("started without it"), "nothing said that it was shown");
        library::note_opened(&store, "another");
        assert!(start(cx).await.is_err());
        library::note_opened(&store, &book.id);
        assert!(start(cx).await.is_ok());
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[test]
    fn a_window_comes_back_only_where_someone_can_reach_it() {
        let place = |x: i32, y: i32| fit(&json!({ "x": x, "y": y, "w": 900, "h": 100 }), size(px(1440.), px(900.)));
        assert_eq!(place(100, 50), Some(Bounds { origin: point(px(100.), px(50.)), size: size(px(900.), px(420.)) }));
        assert_eq!([place(1300, 50), place(-800, 50), place(100, 880), place(100, -40)], [None; 4]);
        assert_eq!(fit(&Value::Null, size(px(1440.), px(900.))), None);
    }
}
