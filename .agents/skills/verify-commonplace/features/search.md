# Search

Command-F searches titles and texts of the open canvas. Shift-Command-P opens the same field as a command palette, which starts with every command that works at the moment.

## Sub-features

- `search-open` opens and closes the search.
- `search-match` finds documents by words.
- `search-go` goes to a result.
- `search-command` runs a command, also on the card, the note or the field that had the keyboard.
- `search-empty` says that nothing matches.

## How to get to it (user POV)

- Press Command-F anywhere, also in a field, or type a letter while no field has the keyboard.
- Press Shift-Command-P anywhere, or choose `Command Palette…` in the `View` menu.
- Choose `Find…` in the `Edit` menu.
- Choose a result with a click or Enter. Click beside the search to close it.

## Driving it with verify

Preconditions:

- The baseline launch, and the answer to `Why there?` from [ask.md](./ask.md).

- **Open.** Run `u key cmd-f`. A window `Search this canvas` has a field and a list `Search results`.
- **Match.** Run `u type harbour`. The only result is `Stand-in answer`. Without `u key cmd-f` before it, the same letters open the search by themselves.
- **Go.** Run `u key enter`. The search closes and the card is in the middle of the window.
- **Click.** Run `u key cmd-f`, `u type harbour` and `u click X Y` with the place of the result. The search closes and the card is in the middle.
- **Command.** Run `u key cmd-f` and `u type fit`. The only result is `Zoom to Fit`. Enter shows all cards.
- **Palette.** Click the card `Stand-in answer`, run `u key cmd-shift-p` and `u type rename`. The only command is `Rename`. Enter opens the field for the title of that card.
- **Nothing.** Run `u key cmd-f` and `u type volcano`. `u read` shows `Nothing matches that.`
- **Close.** Run `u key escape`. The window is gone. Open it again and run `u click 30 400`. It is gone too.

## Gotchas

- Without an open canvas the search does not open.
- In the reader the commands of the canvas view are not offered, and a result opens there.
- Command-F closes an open search.
- Not driven yet: the item in the `Edit` menu.
