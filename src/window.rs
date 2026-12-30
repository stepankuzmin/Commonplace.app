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
use futures::{
    StreamExt,
    channel::{mpsc, oneshot},
};
use gpui::{App, AppContext, AsyncApp, Bounds, Context, Focusable, Global, Pixels, Task, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, point, px, size};
use objc2::{MainThreadMarker, msg_send, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSApplication};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use serde_json::{Value, json};
use std::{cell::RefCell, path::PathBuf, rc::Rc, time::Duration};

/// A book and its cards.
type Contents = (Book, Vec<Card>);
type Reading = Task<anyhow::Result<Contents>>;
type Request = (Source, oneshot::Sender<Option<WindowHandle<Canvas>>>);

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
    /// An agent finished laying out the cards but now needs another window.
    Ready(Box<Contents>),
    /// A new book that was still being typed at logout.
    Form(PathBuf),
    /// Nothing. The person chooses or creates a book there.
    Empty,
}

/// What stays when there is no window.
struct Desk {
    store: Store,
    saver: Saver,
    /// Where the window is now, and on which display.
    place: Rc<RefCell<Option<Value>>>,
    requests: mpsc::UnboundedSender<Request>,
    forms: Vec<PathBuf>,
    /// Only a marker left by the last run is a reason to skip a book.
    skipped: Option<String>,
}

impl Global for Desk {}

pub fn prepare(store: Store, cx: &mut App) {
    store.tidy();
    let known = store.clone();
    cx.background_spawn(async move { known.forget_oldest() }).detach();
    let (sender, mut results) = mpsc::unbounded();
    let saver = Saver::new(store.clone(), move |error| {
        #[cfg(feature = "bench")]
        crate::bench::note(format!("saved {:.6}", crate::bench::now()));
        let _ = sender.unbounded_send(error.map(|error| format!("{error:#}")));
    });
    prepare_windows(store, saver, cx);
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

pub(crate) fn prepare_windows(store: Store, saver: Saver, cx: &mut App) {
    let (requests, mut pending) = mpsc::unbounded();
    let forms = std::fs::read_dir(store.folder().join("forms")).into_iter().flatten().flatten()
        .map(|file| file.path()).filter(|path| path.extension().is_some_and(|ext| ext == "form") && path.is_file()).collect();
    let skipped = store.preferences().get(library::OPENING).and_then(Value::as_str).map(str::to_owned);
    cx.set_global(Desk { store, saver, place: Default::default(), requests, forms, skipped });
    cx.spawn(async move |cx| {
        while let Some((source, reply)) = pending.next().await {
            let opened = cx.update(|cx| open_one(source, cx)).await;
            let _ = reply.send(opened);
        }
    })
    .detach();
}

/// A successful retry lets agents open the book again too.
pub(crate) fn opened(id: &str, cx: &mut App) {
    if cx.has_global::<Desk>() && cx.global::<Desk>().skipped.as_deref() == Some(id) {
        cx.global_mut::<Desk>().skipped = None;
    }
}

pub fn saver(cx: &App) -> Option<Saver> {
    cx.try_global::<Desk>().map(|desk| desk.saver.clone())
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

/// Another window may have finished opening this book while we were reading it.
pub fn activate_book(id: &str, cx: &mut App) -> bool {
    let Some(other) = showing(id, cx) else { return false };
    other.update(cx, |_, window, _| window.activate_window()).is_ok()
}

/// Does the same in every other window, such as after a setting has changed.
pub fn in_others(window: &Window, cx: &mut App, act: impl Fn(&mut Canvas, &mut Window, &mut Context<Canvas>)) {
    for other in all(cx).into_iter().filter(|other| other.window_id() != window.window_handle().window_id()) {
        let _ = other.update(cx, &act);
    }
}

/// Ends the app after every window has said that its book may leave the screen.
pub fn quit(cx: &mut App) {
    cx.spawn(async move |cx| {
        // While one window asks, another may open or have new words.
        while let Some(window) = cx.update(|cx| all(cx).into_iter().find(|window| window.read(cx).is_ok_and(|canvas| canvas.needs_answer_to_leave(cx)))) {
            let settled = window.update(cx, |canvas, window, cx| {
                window.activate_window();
                canvas.let_go(window, cx)
            });
            if let Ok(settled) = settled && !settled.await {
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
        // The window that is there can offer it. Another empty one would say the same.
        if cx.update(|cx| cx.global::<Desk>().skipped.as_ref() == Some(&id))
            && let Some(window) = cx.update(|cx| front(cx))
        {
            let _ = window.update(cx, |canvas, _, cx| if !canvas.has_book(&id) { canvas.offer_reopen(id, cx) });
        } else if cx.update(|cx| showing(&id, cx).is_none()) {
            cx.update(|cx| open(Source::Book(id), cx)).await;
        }
    }
    // Bring unfinished forms to the front, once per start.
    let forms = cx.update(|cx| std::mem::take(&mut cx.global_mut::<Desk>().forms));
    for path in forms {
        let empty = cx.update(|cx| front(cx).filter(|window| window.read(cx).is_ok_and(|canvas| canvas.is_empty_for_opening())));
        match empty {
            Some(window) => drop(window.update(cx, |canvas, window, cx| canvas.restore_entry(path, window, cx))),
            None => drop(cx.update(|cx| open(Source::Form(path), cx)).await),
        }
    }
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

/// Opens windows in the order they were requested. Each caller waits for its own window.
pub fn open(source: Source, cx: &mut App) -> Task<Option<WindowHandle<Canvas>>> {
    let (reply, result) = oneshot::channel();
    let _ = cx.global::<Desk>().requests.unbounded_send((source, reply));
    cx.spawn(async move |_| result.await.ok().flatten())
}

fn open_one(source: Source, cx: &mut App) -> Task<Option<WindowHandle<Canvas>>> {
    // These were for the case that there is no window. One may have opened since then.
    if matches!(source, Source::Last | Source::File(_))
        && let Some(window) = front(cx)
    {
        show(source, cx);
        return Task::ready(Some(window));
    }
    let desk = cx.global::<Desk>();
    let id = match &source {
        Source::Book(id) => Some(id.clone()),
        Source::Ready(contents) => Some(contents.0.id.clone()),
        Source::Last | Source::File(_) | Source::Form(_) | Source::Empty => None,
    };
    if let Some(window) = id.as_deref().and_then(|id| showing(id, cx)) {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        return Task::ready(Some(window));
    }
    let (store, saver, place) = (desk.store.clone(), desk.saver.clone(), desk.place.clone());
    let saved = store.preferences().get(PLACE).and_then(|place| serde_json::from_str(place.as_str()?).ok());
    let options = options(saved.unwrap_or_default(), cx);
    let is_new = matches!(source, Source::File(_));
    // Reading starts before the window opens, so that the first frame already shows the document.
    let form = match &source {
        Source::Form(path) => Some(path.clone()),
        _ => None,
    };
    let reading = start_reading(source, &store, cx);
    let opening = cx.open_window(options, move |window, cx| {
        let canvas = cx.new(|cx| Canvas::new(store, saver, cx));
        window.focus(&canvas.focus_handle(cx), cx);
        // GPUI tells VoiceOver where the focus is only if the window gets the keyboard after it was made.
        window.activate_window();
        if let Some(path) = form {
            canvas.update(cx, |canvas, cx| canvas.restore_entry(path, window, cx));
        } else if let Some(Err(id)) = reading {
            canvas.update(cx, |canvas, cx| canvas.offer_reopen(id, cx));
        } else if let Some(Ok(reading)) = reading {
            // A long document may take longer. Then it appears when it is ready.
            match cx.foreground_executor().block_with_timeout(FIRST_FRAME, reading) {
                // The main thread never waits for an agent, because the agent may wait for the main thread.
                Ok(result) => match cx.global::<Desk>().store.turn_now() {
                    Some(_turn) => canvas.update(cx, |canvas, cx| show_contents(result, canvas, window, cx)),
                    None => canvas.update(cx, |_, cx| show_later(Task::ready(result), is_new, window, cx)),
                },
                Err(rest) => canvas.update(cx, |_, cx| show_later(rest, is_new, window, cx)),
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
        let window = opened.map_err(|error| eprintln!("The window could not be opened. {error:#}")).ok()?;
        let _ = window.update(cx, |_, window, _| draw_now(window));
        cx.background_executor().timer(SECOND_FRAME).await;
        let _ = window.update(cx, |_, window, _| draw_now(window));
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

fn start_reading(source: Source, store: &Store, cx: &App) -> Option<Result<Reading, String>> {
    let (store, text_system) = (crate::canvas::agent::store_for_opening(store, cx), cx.text_system().clone());
    set_dark(crate::settings::is_dark(&store).unwrap_or(cx.global::<Theme>().is_dark));
    let last = match source {
        Source::Ready(contents) => return Some(Ok(Task::ready(Ok(*contents)))),
        Source::Last => Some(library::first(&store)?),
        Source::Book(ref id) => Some(id.clone()),
        Source::File(_) => None,
        Source::Form(_) | Source::Empty => return None,
    };
    if let Some(id) = &last && cx.global::<Desk>().skipped.as_ref() == Some(id) {
        return Some(Err(id.clone()));
    }
    let saver = cx.global::<Desk>().saver.clone();
    Some(Ok(cx.background_executor().spawn(async move {
        // Another window may just have let go of it, and that must not happen after the reading.
        saver.flush();
        let book = match (source, last) {
            (Source::File(file), _) => crate::ingest::open(&store, &file, &|_| {})?,
            (_, last) => library::open_saved(&store, &last.unwrap_or_default())?,
        };
        library::note_opening(&store, &book.id)?;
        // The cards show what the quick questions are called now.
        Questions::load(&store);
        let cards = read_cards(&book, &text_system);
        Ok((book, cards))
    })))
}

/// The caller holds the turn, because an agent that has heard that nobody has the book may still be writing.
fn show_contents(result: anyhow::Result<Contents>, canvas: &mut Canvas, window: &mut Window, cx: &mut Context<Canvas>) {
    match result {
        Ok((book, cards)) => {
            if activate_book(&book.id, cx) {
                return;
            }
            let store = &cx.global::<Desk>().store;
            if store.is_current(&book) {
                canvas.show(book, cards, window, cx);
            } else if let Some(Ok(reading)) = start_reading(Source::Book(book.id), store, cx) {
                show_later(reading, false, window, cx);
            }
        }
        Err(error) => canvas.file_error(error, cx),
    }
}

/// `is_new` says that the book was made from a file for this window.
fn show_later(reading: impl Future<Output = anyhow::Result<Contents>> + 'static, is_new: bool, window: &mut Window, cx: &mut Context<Canvas>) {
    let store = cx.global::<Desk>().store.clone();
    cx.spawn_in(window, async move |canvas, cx| {
        let result = reading.await;
        let made = result.as_ref().ok().filter(|_| is_new).map(|(book, _)| library::Made::new(&store, book));
        let _turn = cx.background_spawn(async move { store.turn_soon() }).await;
        let shown = canvas.update_in(cx, |canvas, window, cx| match result {
            Ok(contents) if !canvas.is_empty_for_opening() => open(Source::Ready(Box::new(contents)), cx).detach(),
            result => show_contents(result, canvas, window, cx),
        });
        // Otherwise the person has closed the window that waited for it.
        if shown.is_ok() {
            made.into_iter().for_each(library::Made::keep);
        }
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
    fn a_late_book_gets_its_own_window_when_another_book_is_open(cx: &mut gpui::TestAppContext) {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        cx.update(|cx| {
            cx.set_global(Theme::light());
            cx.set_global(Questions::default());
            gpui_base::init(cx);
            crate::canvas::agent::prepare(&store, cx);
            prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx);
        });
        let window = cx.add_window(|_, cx| Canvas::new(store.clone(), Saver::new(store, |_| {}), cx));
        let first = Book::new("First", "One", None);
        let late = Book::new("Late", "Two", None);
        let id = late.id.clone();
        window.update(cx, |canvas, window, cx| {
            let cards = read_cards(&late, cx.text_system());
            show_later(Task::ready(Ok((late, cards))), true, window, cx);
            canvas.show(first.clone(), read_cards(&first, cx.text_system()), window, cx);
        }).unwrap();
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(window.read(cx).unwrap().has_book(&first.id));
            assert!(showing(&id, cx).is_some());
        });
    }

    #[gpui::test]
    fn a_window_shows_the_card_that_an_agent_is_still_adding(cx: &mut gpui::TestAppContext) {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        cx.update(|cx| {
            cx.set_global(Theme::light());
            cx.set_global(Questions::default());
            gpui_base::init(cx);
            crate::canvas::agent::prepare(&store, cx);
            prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx);
        });
        let window = cx.add_window(|_, cx| Canvas::new(store.clone(), Saver::new(store.clone(), |_| {}), cx));
        let mut newer = crate::ingest::save(&store, Book::new("Older", "Text", None)).unwrap();
        // The cards are ready, and the agent has its turn and saves a moment later.
        let read = store.load(&newer.id).unwrap().unwrap();
        let (turn, agent) = (store.wait_for_turn().unwrap(), store.clone());
        let saving = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            newer.title = "Newer".into();
            agent.save(&newer, &newer.updated_at).unwrap();
            drop(turn);
        });
        window.update(cx, |_, window, cx| {
            let cards = read_cards(&read, cx.text_system());
            show_later(Task::ready(Ok((read, cards))), false, window, cx);
        }).unwrap();
        cx.run_until_parked();
        saving.join().unwrap();
        let title = window.read_with(cx, |canvas, _| canvas.shown_title()).unwrap();
        assert_eq!(title.as_deref(), Some("Newer"));
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[gpui::test]
    fn a_new_book_does_not_come_back_after_its_window_was_closed(cx: &mut gpui::TestAppContext) {
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        cx.update(|cx| {
            cx.set_global(Theme::light());
            cx.set_global(Questions::default());
            gpui_base::init(cx);
            crate::canvas::agent::prepare(&store, cx);
            prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx);
        });
        // The first one was made from a file for this window. The second one is a draft that the app had before.
        let left = [true, false].map(|is_new| {
            let window = cx.add_window(|_, cx| Canvas::new(store.clone(), Saver::new(store.clone(), |_| {}), cx));
            let book = crate::ingest::save(&store, Book::new("Late", "Text", None)).unwrap();
            let id = book.id.clone();
            window.update(cx, |_, window, cx| {
                show_later(Task::ready(Ok((book, vec![]))), is_new, window, cx);
                window.remove_window();
            }).unwrap();
            cx.run_until_parked();
            store.exists(&id)
        });
        assert_eq!(left, [false, true]);
        std::fs::remove_dir_all(store.folder()).unwrap();
    }

    #[gpui::test]
    async fn the_app_starts_without_a_document_that_ended_it(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| cx.set_global(Theme::light()));
        let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
        let book = Book::new("Title", "Text", None);
        store.save(&book, &book.updated_at).unwrap();
        let start = |cx: &mut gpui::TestAppContext| cx.update(|cx| {
            prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx);
            start_reading(Source::Last, &store, cx)
        }).unwrap();
        assert!(start(cx).unwrap().await.is_ok(), "the first start opens it");
        assert!(start(cx).err() == Some(book.id.clone()), "nothing said that it was shown");
        library::note_opened(&store, "another");
        assert!(start(cx).is_err());
        library::note_opened(&store, &book.id);
        assert!(start(cx).unwrap().await.is_ok());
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

#[gpui::test]
async fn opening_the_same_book_twice_in_one_run_is_not_a_crash(cx: &mut gpui::TestAppContext) {
    let store = Store::at(std::env::temp_dir().join(crate::book::ids::uuid()));
    cx.update(|cx| {
        cx.set_global(Theme::light());
        prepare_windows(store.clone(), Saver::new(store.clone(), |_| {}), cx);
    });
    let book = Book::new("Title", "Text", None);
    store.save(&book, &book.updated_at).unwrap();
    for _ in 0..2 {
        let read = cx.update(|cx| start_reading(Source::Book(book.id.clone()), &store, cx)).unwrap().unwrap();
        assert!(read.await.is_ok());
    }
}
