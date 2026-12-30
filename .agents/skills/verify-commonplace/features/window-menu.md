# Window and menu bar

The app has one or more windows, each with another document, the usual menus of a Mac app, and a small menu about the project. After a restart the window shows the last document where the person left it.

## Sub-features

- `window-restore` shows the last document again.
- `window-place` keeps the place and the size of the window.
- `menu-app` has About, Settings, Hide and Quit.
- `menu-canvas` has the commands for the document and the canvas. `Show Books`, `Open in Reader` and `Use Dark Appearance` say the opposite after they were used.
- `project-menu` leads to About.

## How to get to it (user POV)

- Quit with Command-Q and open the app again, or close the window with Command-W and click the icon in the Dock.
- Use the menu bar.
- Choose `About Commonplace` at the top left.

## Driving it with verify

Preconditions:

- The baseline launch, and the placed note from [notes.md](./notes.md).

- **Restore.** Run `$V quit NAME` and `$V launch NAME` without a file. The same cards are there, at the same zoom.
- **Close.** Run `u key cmd-w`. `u tree` fails, because there is no window. Run `u menu Commonplace Settings…` and `u shot back.png`. The window is back with the same cards. Run `$V quit NAME` and `$V launch NAME` before the next recipe.
- **Second window.** Run `u key cmd-shift-n`. `u tree` has two windows `Commonplace`, and the new one offers `New Book` and the files that were opened last. Opening the file of the first window brings that window to the front.
- **About.** Run `u menu Commonplace "About Commonplace"`. `u tree` has `Version`, the short commit hash and the license.
- **Settings.** Run `u menu Commonplace Settings…`. The window `Settings` opens.
- **Project menu.** Run `u press "About Commonplace"`. The menu has `About Commonplace`.

## Gotchas

- In a window in the background, menu items that act on the canvas do nothing. `Use Dark Appearance` and `Zoom In` were tried. Use their keys or buttons and report the menu item as not verified.
- `Hide Others` and `Show All` change what the person sees. Do not use them.
- A window that was closed and came back is drawn only after input. `u tree` can fail there, and a picture can miss the settings.
- `launch` does not move the window. macOS puts it in the middle at the first start.
- With two windows, `u tree` lists both, and `u shot` and places belong to the first one.
- Not driven yet: reopening the window from the Dock, its place and size, full screen, Minimize and Hide.
