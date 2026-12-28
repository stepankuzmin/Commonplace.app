//! The menu bar of the Mac.

use crate::{
    canvas::{
        Canvas,
        commands::{ActualSize, CopyDocument, CopyTrail, Export, ReadOrReturn, SaveSnapshot, Settings, ToggleTheme, ZoomIn, ZoomOut},
        keys::{Help, Tidy},
        library::{NewDocument, OpenFile, ToggleRail},
        palette,
    },
    window::{self, Source},
};
use gpui::{Action, App, Context, KeyBinding, Menu, MenuItem, SystemMenuType, Window, actions};
use gpui_base::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

actions!(app, [About, Quit, Hide, HideOthers, ShowAll, CloseWindow, Minimize, Zoom, Project]);

/// The original project, from which this app is rebuilt.
pub const PROJECT: &str = "https://github.com/shlokkhemani/rabbithole";

/// Shows the usual window with the name, the version and the license.
pub fn about() {
    let Some(main) = MainThreadMarker::new() else { return };
    NSApplication::sharedApplication(main).orderFrontStandardAboutPanel(None);
}

pub fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.on_action(|_: &About, _| about());
    cx.on_action(|_: &Project, cx| cx.open_url(PROJECT));
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // Without a window, these open one first. With a window, the canvas gets them.
    reopen::<NewDocument>(cx, |canvas, window, cx| canvas.new_document(window, cx));
    reopen::<OpenFile>(cx, |canvas, window, cx| canvas.choose_file(window, cx));
    reopen::<Settings>(cx, |canvas, window, cx| canvas.toggle_settings(window, cx));
    cx.set_menus([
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
            MenuItem::action("New Rabbithole…", NewDocument),
            MenuItem::action("Open…", OpenFile),
            MenuItem::separator(),
            MenuItem::action("Copy Document as Markdown", CopyDocument),
            MenuItem::action("Copy Trail as Markdown", CopyTrail),
            MenuItem::separator(),
            MenuItem::action("Save Snapshot…", SaveSnapshot),
            MenuItem::action("Export Rabbithole…", Export),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Undo", Undo),
            MenuItem::action("Redo", Redo),
            MenuItem::separator(),
            MenuItem::action("Cut", Cut),
            MenuItem::action("Copy", Copy),
            MenuItem::action("Paste", Paste),
            MenuItem::action("Select All", SelectAll),
            MenuItem::separator(),
            MenuItem::action("Search…", palette::Toggle),
        ]),
        Menu::new("View").items([
            MenuItem::action("Rabbitholes", ToggleRail),
            MenuItem::action("Read or Return to Canvas", ReadOrReturn),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Actual Size", ActualSize),
            MenuItem::action("Tidy Up", Tidy),
            MenuItem::separator(),
            MenuItem::action("Light or Dark", ToggleTheme),
        ]),
        Menu::new("Window").items([MenuItem::action("Minimize", Minimize), MenuItem::action("Zoom", Zoom)]),
        Menu::new("Help").items([MenuItem::action("Keys", Help), MenuItem::action("The Original on GitHub", Project)]),
    ]);
}

fn reopen<A: Action>(cx: &mut App, act: fn(&mut Canvas, &mut Window, &mut Context<Canvas>)) {
    cx.on_action(move |_: &A, cx| {
        let opening = match window::front(cx) {
            Some(canvas) => gpui::Task::ready(Some(canvas)),
            None => window::open(Source::Last, cx),
        };
        cx.spawn(async move |cx| {
            if let Some(canvas) = opening.await {
                let _ = canvas.update(cx, act);
            }
        })
        .detach();
    });
}
