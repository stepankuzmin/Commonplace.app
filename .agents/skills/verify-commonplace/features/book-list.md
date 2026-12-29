# The list of books

A list at the left shows every saved book, the one that changed last first. A person can open another one, or delete one and take that back.

## Sub-features

- `list-toggle` opens and closes the list.
- `list-open` shows another book.
- `list-delete` deletes one at once.
- `list-undo` brings it back while the message is there.

## How to get to it (user POV)

- Choose `Books · S` at the top left.
- Press `s` on the canvas, in the reader or in the list, or Control-Command-S.
- Choose `Show Books` or `Hide Books` in the `View` menu.

## Driving it with verify

Preconditions:

- The baseline launch, and a second document made with the paste recipe in [start-book.md](./start-book.md).

- **Open the list.** Run `u press "Books · S"`. A group `Books` has a button for each document and one named `Delete` and the title.
- **Keyboard.** Run `u key s` twice. The list closes and opens again. `u key ctrl-cmd-s` does the same.
- **Another document.** Run `u press tour`. The card on the canvas is `tour`.
- **Delete.** Run `u press "Delete Pasted title"`. The row is gone, and a message `Deleted “Pasted title”` has a button `Undo`. The files are in `build/verify/NAME/data/removed`.
- **Undo.** Run `u press Undo`. The row is there again.

## Gotchas

- `Undo` works only while its message is there. Another deletion ends it.
- Deleting the open document shows the next one, or the empty canvas after the last one.
- Not driven yet: the item in the `View` menu, which does nothing in a window in the background, and the last document.
