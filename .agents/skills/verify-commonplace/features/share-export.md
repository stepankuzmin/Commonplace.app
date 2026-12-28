# Share and export

A person can copy a document or its whole trail as Markdown, save a page that opens in any browser, or export a JSON Canvas file.

## Sub-features

- `share-copy-document` copies the current document.
- `share-copy-trail` copies it with everything above it.
- `share-copy-selection` copies selected words.
- `share-snapshot` saves an HTML page.
- `share-export` saves a `.canvas` file.

## How to get to it (user POV)

- Choose `Share and export` at the top right.
- Choose `Copy as Markdown` in the menu of a card.
- Press Command-Shift-C for the document, Command-Shift-E to export, or Command-C for a selection.
- Choose the items in the `File` menu.

## Driving it with verify

Preconditions:

- The baseline launch, and the answer to `Why there?` from [ask.md](./ask.md).

- **Menu.** Run `u press "Share and export"`. It has four items.
- **Trail.** Run `u copied press "Copy trail as Markdown"`. It prints the Markdown, and a message says what was copied.
- **Document.** Run `u copied key cmd-shift-c`. It prints the current document.
- **Selection.** Run `u click-words water 3`, `u key escape` and `u copied key cmd-c`. It prints the paragraph.
- **Snapshot.** Open the menu and run `u press "Save snapshot (.html)…"` and `u wait "Save As:"`. Run `u fill "Save As:" verify-NAME.html && u press Save` and `u wait Saved`. Then run `mv ~/Downloads/verify-NAME.html build/verify/NAME/evidence/`. The page contains `River tour`.
- **Export.** Do the same with `Export JSON Canvas (.canvas)…` and `verify-NAME.canvas`. Check that the file has two text nodes and one edge from the document to the answer. Run `$V stop NAME`, then `$V launch NAME "$PWD/build/verify/NAME/evidence/verify-NAME.canvas"`. Wait for `River tour` and `stand-in answered`.

## Gotchas

- Always run something that copies through `copied`. Otherwise the person loses what is on the clipboard.
- The panel always starts in the person's Downloads folder. Fill in a name of your own first, and move the file away afterwards. Press `Cancel` if `fill` fails.
- A picture of the whole screen or of the panel shows the person's files. Do not keep one as evidence.
- `Show in Finder` opens a window for the person. Leave it.
- Not driven yet: the items in the `File` menu, `Copy as Markdown` in the menu of a card, Command-Shift-E, and opening a snapshot in a browser or importing it again.
