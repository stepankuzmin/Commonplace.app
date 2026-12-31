//! The menu bar of the Mac.

use crate::{
    canvas::{
        CanvasView,
        commands::{ActualSize, CopyDocument, CopyTrail, ReadOrReturn, Save, SaveAs, Settings, Shown, Help, Tidy, ToggleTheme, ZoomIn, ZoomOut},
        library::{NewCanvas, OpenFile},
        palette,
    },
    window::{self, Source},
};
use gpui::{Action, App, Context, Entity, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType, Window, actions};
use gpui_base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSAboutPanelOptionVersion, NSApplication};
use objc2_foundation::{NSDictionary, NSString};
use std::{cell::RefCell, path::{Path, PathBuf}, rc::Rc};

actions!(app, [About, Quit, Hide, HideOthers, ShowAll, CloseWindow, Minimize, Zoom, NewWindow]);

/// Opens one of the files that were opened last.
#[derive(Clone, PartialEq, Action)]
#[action(namespace = app, no_json)]
pub struct OpenRecent(PathBuf);

/// Shows the usual window with the name, the version, the commit and the license.
pub fn about() {
    let Some(main) = MainThreadMarker::new() else { return };
    // SAFETY: The value of the option is a string, as macOS expects.
    unsafe { NSApplication::sharedApplication(main).orderFrontStandardAboutPanelWithOptions(&about_options(option_env!("COMMONPLACE_COMMIT").unwrap_or_default())) };
}

/// macOS shows the commit in brackets after the version.
fn about_options(commit: &str) -> Retained<NSDictionary<NSString, AnyObject>> {
    let commit = NSString::from_str(commit);
    // SAFETY: AppKit defines this name.
    NSDictionary::from_slices(&[unsafe { NSAboutPanelOptionVersion }], &[commit.as_ref() as &AnyObject])
}

pub fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-shift-n", NewWindow, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.on_action(|_: &About, _| about());
    cx.on_action(|_: &Quit, cx| cx.defer(window::quit));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &NewWindow, cx| window::open(Source::Empty, cx).detach());
    cx.on_action(|recent: &OpenRecent, cx| {
        let file = recent.0.clone();
        cx.defer(|cx| window::show(Source::File(file), cx));
    });
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // Without a window, these open one first. With a window, the canvas view gets them.
    reopen::<NewCanvas>(cx, |canvas_view, window, cx| canvas_view.new_canvas(window, cx));
    reopen::<OpenFile>(cx, |canvas_view, window, cx| canvas_view.choose_file(window, cx));
    reopen::<Settings>(cx, |canvas_view, window, cx| canvas_view.toggle_settings(window, cx));
    // Some items say what they will do, so their words follow the window.
    let shown = front(cx).map_or(Shown::default(), |canvas_view| canvas_view.read(cx).shown(cx));
    cx.set_menus(menus(&shown));
    let last = Rc::new(RefCell::new(shown));
    for canvas_view in window::all(cx).into_iter().filter_map(|window| window.entity(cx).ok()).collect::<Vec<_>>() {
        follow(&canvas_view, last.clone(), cx);
    }
    cx.observe_new(move |_: &mut CanvasView, _, cx| follow(&cx.entity(), last.clone(), cx)).detach();
}

fn front(cx: &App) -> Option<Entity<CanvasView>> {
    window::front(cx)?.entity(cx).ok()
}

/// `last` is what the menu bar says now, for all windows.
fn follow(canvas_view: &Entity<CanvasView>, last: Rc<RefCell<Shown>>, cx: &mut App) {
    cx.observe(canvas_view, move |canvas_view, cx| {
        let shown = canvas_view.read(cx).shown(cx);
        if front(cx) == Some(canvas_view) && *last.borrow() != shown {
            cx.set_menus(menus(&shown));
            last.replace(shown);
        }
    })
    .detach();
}

pub fn menus(shown: &Shown) -> [Menu; 6] {
    [
        Menu::new("Commonplace").items([
            MenuItem::action("About Commonplace", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", Settings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Commonplace", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Commonplace", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Canvas…", NewCanvas),
            MenuItem::action("New Window", NewWindow),
            MenuItem::action("Open…", OpenFile),
            MenuItem::submenu(Menu::new("Open Recent").items(recent(&shown.recent))),
            MenuItem::separator(),
            MenuItem::action("Close", CloseWindow),
            MenuItem::action("Save", Save),
            MenuItem::action("Save As…", SaveAs),
        ]),
        // macOS itself runs Cut, Copy, Paste and Select All, so that they also work in its own panels.
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::action("Copy Document as Markdown", CopyDocument),
            MenuItem::action("Copy Trail as Markdown", CopyTrail),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Find…", palette::Find),
        ]),
        Menu::new("View").items([
            MenuItem::action("Command Palette…", palette::Commands),
            MenuItem::separator(),
            MenuItem::action(if shown.has_reader { "Back to Canvas View" } else { "Open in Reader" }, ReadOrReturn),
            MenuItem::separator(),
            MenuItem::action("Actual Size", ActualSize),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Tidy Up", Tidy),
            MenuItem::separator(),
            MenuItem::action(if shown.is_dark { "Use Light Appearance" } else { "Use Dark Appearance" }, ToggleTheme),
            MenuItem::separator(),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Zoom", Zoom)]),
        Menu::new("Help").items([MenuItem::action("Keyboard Shortcuts", Help)]),
    ]
}

/// Files with one name also say in which folder they are.
fn recent(files: &[PathBuf]) -> Vec<MenuItem> {
    let name = |path: &Path| path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let item = |path: &PathBuf| {
        let own = name(path);
        let is_alone = files.iter().filter(|other| name(other) == own).count() == 1;
        MenuItem::action(if is_alone { own } else { format!("{own} — {}", name(path.parent().unwrap_or(path))) }, OpenRecent(path.clone()))
    };
    files.iter().map(item).collect()
}

#[test]
fn recent_files_with_one_name_say_where_they_are() {
    let names = |files: &[&str]| -> Vec<String> {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        recent(&files).into_iter().filter_map(|item| if let MenuItem::Action { name, .. } = item { Some(name.to_string()) } else { None }).collect()
    };
    assert_eq!(names(&["/a/river.canvas", "/b/river.canvas", "/b/sea.canvas"]), ["river.canvas — a", "river.canvas — b", "sea.canvas"]);
}

fn reopen<A: Action>(cx: &mut App, act: fn(&mut CanvasView, &mut Window, &mut Context<CanvasView>)) {
    cx.on_action(move |_: &A, cx| {
        let opening = match window::front(cx) {
            Some(canvas_view) => gpui::Task::ready(Some(canvas_view)),
            None => window::open(Source::Last, cx),
        };
        cx.spawn(async move |cx| {
            if let Some(canvas_view) = opening.await {
                let _ = canvas_view.update(cx, act);
            }
        })
        .detach();
    });
}

#[test]
fn about_shows_the_commit() {
    // SAFETY: AppKit defines this name.
    let commit = about_options("203468e").objectForKey(unsafe { NSAboutPanelOptionVersion }).unwrap();
    assert_eq!(commit.downcast::<NSString>().unwrap().to_string(), "203468e");
}
