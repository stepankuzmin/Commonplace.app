use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, actions};

actions!(
    mindmap,
    [
        Quit, OpenSettings, NewCanvas, OpenCanvas, Save, SaveAs, ImportPdf, ImportMarkdown, ImportClipboard, ImportWebpage, CopyDocument,
        CopyTrail, ExportHtml, Undo, Redo, Cut, Copy, Paste, Delete, SelectAll, NewCard, Ask, TryAgain, ParentCard, ChildCard, ZoomIn, ZoomOut,
        ActualSize, FitCanvas, LargerText, SmallerText, ResetText, ShowAllBranches, InsertFile, InsertLink, InsertGroup, ToggleReading,
        ToggleSidebar, CloseWindow
    ]
);

pub fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-shift-n", NewCanvas, None),
        KeyBinding::new("cmd-o", OpenCanvas, None),
        KeyBinding::new("cmd-s", Save, None),
        KeyBinding::new("cmd-shift-s", SaveAs, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-n", NewCard, None),
        KeyBinding::new("cmd-enter", Ask, None),
        KeyBinding::new("cmd-r", TryAgain, None),
        KeyBinding::new("cmd-[", ParentCard, None),
        KeyBinding::new("cmd-]", ChildCard, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ActualSize, None),
        KeyBinding::new("cmd-1", FitCanvas, None),
        KeyBinding::new("ctrl-cmd-r", ToggleReading, None),
        KeyBinding::new("ctrl-cmd-s", ToggleSidebar, None),
    ]);
    install_menus(false, false, cx);
}

/// The menu bar. Two titles follow what the window shows.
pub fn install_menus(reading: bool, sidebar: bool, cx: &mut App) {
    let submenu = |name: &'static str, items: Vec<MenuItem>| MenuItem::submenu(Menu::new(name).items(items));
    cx.set_menus([
        Menu::new("MindMap GPUI").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit MindMap GPUI", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Canvas…", NewCanvas),
            MenuItem::action("Open…", OpenCanvas),
            MenuItem::action("Save", Save),
            MenuItem::action("Save As…", SaveAs),
            submenu(
                "Import",
                vec![
                    MenuItem::action("PDF…", ImportPdf),
                    MenuItem::action("Markdown…", ImportMarkdown),
                    MenuItem::action("Clipboard", ImportClipboard),
                    MenuItem::action("Webpage URL…", ImportWebpage),
                ],
            ),
            submenu(
                "Export",
                vec![
                    MenuItem::action("Copy Document as Markdown", CopyDocument),
                    MenuItem::action("Copy Trail as Markdown", CopyTrail),
                    MenuItem::action("HTML Snapshot…", ExportHtml),
                ],
            ),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::action("Delete", Delete),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Canvas").items([
            MenuItem::action("New Card", NewCard),
            MenuItem::action("Ask or Stop", Ask),
            MenuItem::action("Try Again", TryAgain),
            MenuItem::action("Parent Card", ParentCard),
            MenuItem::action("First Child Card", ChildCard),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Actual Size", ActualSize),
            MenuItem::action("Fit Canvas", FitCanvas),
            MenuItem::separator(),
            MenuItem::action("Larger Card Text", LargerText),
            MenuItem::action("Smaller Card Text", SmallerText),
            MenuItem::action("Reset Card Text", ResetText),
            MenuItem::action("Show All Branches", ShowAllBranches),
        ]),
        Menu::new("Insert").items([
            MenuItem::action("Text", NewCard),
            MenuItem::action("File", InsertFile),
            MenuItem::action("Link", InsertLink),
            MenuItem::action("Group", InsertGroup),
        ]),
        Menu::new("View").items([
            MenuItem::action(if reading { "Back to Canvas" } else { "Reading Mode" }, ToggleReading),
            MenuItem::action(if sidebar { "Hide Document Sidebar" } else { "Show Document Sidebar" }, ToggleSidebar),
        ]),
    ]);
}
