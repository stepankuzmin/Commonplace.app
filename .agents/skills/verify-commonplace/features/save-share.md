# Save and share

The app saves by itself. A person can also save at once, choose the file of a document, write a web page, or copy a document or its whole trail as Markdown.

## Sub-features

- `save-now` writes the open book to its `.canvas` file, or asks for a place if it has none, with a title or a note that is still being written.
- `save-ask` asks about a document without a file before it is closed.
- `save-as` moves the document to a `.canvas` file, or writes a copy as an HTML page that opens in any browser.
- `share-copy-document` copies the current document.
- `share-copy-trail` copies it with everything above it.
- `share-copy-selection` copies selected words.

## How to get to it (user POV)

- Press Command-S to save, which asks for a place when the document has no file, or Shift-Command-S to choose another file. Both are in the `File` menu.
- Choose `Share` at the top right. It has `Copy trail as Markdown`, `Copy document as Markdown` and `Save as…`.
- Choose `Copy as Markdown` in the menu of a card.
- Press Command-Shift-C for the document, or Command-C for a selection. The items for Markdown are in the `Edit` menu.

## Driving it with verify

Preconditions:

- The baseline launch, and the answer to `Why there?` from [ask.md](./ask.md).

- **Save.** Launch with a `.canvas` file, change something, and run `u key cmd-s` and `u wait "Saved "`. The file in `build/verify/NAME/files` has the change. A document without a file opens the panel of macOS.
- **Menu.** Run `u press Share`. It has the three items.
- **Trail.** Run `u copied press "Copy trail as Markdown"`. It prints the Markdown, and a message says what was copied.
- **Document.** Run `u copied key cmd-shift-c`. It prints the current document. So does `u press "Card menu"` and `u copied press "Copy as Markdown"`.
- **Selection.** Run `u click-words water 3`, `u key escape` and `u copied key cmd-c`. It prints the paragraph.
- **Ask.** After the baseline launch, run `u key cmd-w`. `u tree` has `Do you want to keep “tour”?`. `u press Cancel` keeps the window.
- **Old library.** Put a fixture as `x-y-z.canvas` into `build/verify/NAME/data` before a launch. The app asks for a folder for it. The panel starts in `~/Downloads`, so look at its folder before you press `Save Books Here`.
- **Web page.** Run `u key cmd-shift-s` and `u wait "Save As:"`. `u tree` has `File Format:` with `JSON Canvas`. Run `u fill "Save As:" verify-NAME.html && u press Save` and `u wait "Saved verify"`. Then run `mv ~/Downloads/verify-NAME.html build/verify/NAME/evidence/`. The page contains `River tour`.
- **JSON Canvas.** Do the same with `verify-NAME.canvas`, and open the panel with `u press Share` and `u press "Save as…"`. Check that the file has two text nodes and one edge from the document to the answer. Run `$V stop NAME`, then `$V launch NAME "$PWD/build/verify/NAME/evidence/verify-NAME.canvas"`. Wait for `River tour` and `stand-in answered`. The `.html` file opens in the same way.

## Gotchas

- Always run something that copies through `copied`. Otherwise the person loses what is on the clipboard.
- The panel starts in the folder that was used last, or in the one macOS chooses. `u tree` shows it at `Where:`. The recipes expect `Downloads`. Fill in a name of your own first, and move the file away afterwards. Press `Cancel` if `fill` fails.
- A picture of the whole screen or of the panel shows the person's files. Do not keep one as evidence.
- `Show in Finder` opens a window for the person. Leave it.
- Not driven yet: the items in the `File` and `Edit` menus, choosing the other format in the panel, and opening a saved page in a browser.
