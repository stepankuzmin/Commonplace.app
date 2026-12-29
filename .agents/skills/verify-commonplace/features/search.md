# Search

Command-K searches titles and texts of the open book and offers commands for the canvas.

## Sub-features

- `search-open` opens and closes the search.
- `search-match` finds documents by words.
- `search-go` goes to a result.
- `search-command` runs a command.
- `search-empty` says that nothing matches.

## How to get to it (user POV)

- Press Command-K, Control-K or Command-F anywhere, also in a field.
- Choose `Find…` in the `Edit` menu.
- Choose a result with a click or Enter. Click beside the search to close it.

## Driving it with verify

Preconditions:

- The baseline launch, and the answer to `Why there?` from [ask.md](./ask.md).

- **Open.** Run `u key cmd-k`. A window `Search this book` has a field and a list `Search results`.
- **Match.** Run `u type harbour`. The only result is `Stand-in answer`.
- **Go.** Run `u key enter`. The search closes and the card is in the middle of the window.
- **Click.** Run `u key cmd-f`, `u type harbour` and `u click X Y` with the place of the result. The search closes and the card is in the middle.
- **Command.** Run `u key cmd-k` and `u type fit`. The only result is `Zoom to fit`. Enter shows all cards.
- **Nothing.** Run `u key cmd-k` and `u type volcano`. `u read` shows `Nothing in this book matches that.`
- **Close.** Run `u key escape`. The window is gone. Open it again and run `u click 30 400`. It is gone too.

## Gotchas

- Without an open book the search does not open.
- In the reader only `Open settings` is offered as a command, and a result opens there.
- Command-K closes an open search.
- Not driven yet: the item in the `Edit` menu.
