# Notes and reactions

A person can keep a thought on a passage as a dot in the margin, give a note a place in the canvas view, react with a thumb, or turn a note into a question.

## Sub-features

- `note-docked` keeps a note with its passage.
- `note-open` reads and changes it at its dot.
- `note-placed` gives a note its own card.
- `note-canvas` writes a note in empty space in the canvas view.
- `note-ask` turns a note into the question it asks.
- `react` puts a thumb on a passage and takes it away.

## How to get to it (user POV)

- Select words, write, and press Enter, or Command-Shift-Enter to put the note in the canvas view.
- Choose the dot in the margin or the passage to open a note.
- Double-click empty space in the canvas view, or choose `New note` in the search.
- Double-click a note card to change it.
- Choose `Ask` in the menu of a note card or in an open note.
- Press the up or down arrow, or choose a thumb, while the field at a selection is empty.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Docked note.** Run `u click-words water 2`, `u wait "Thumbs up"`, `u type Wet` and `u key enter`. `u tree` has a link `Note on this passage` and a button `Note: Wet`.
- **Change it.** Run `u press "Note: Wet"`. A window `Note` has `Delete note`, `Ask` and `Place on canvas view`. Run `u key enter`, `u type " indeed"` and `u key enter`. The button is `Note: Wet indeed`.
- **Place it.** Run `u key cmd-shift-enter`. The button is gone, and a card `Note` shows `Wet indeed`.
- **Placed at once.** Run `u click-words land 2`, `u wait "Thumbs up"`, `u type Placed` and `u key cmd-shift-enter`. A card `Note` shows `Placed`.
- **Change a card.** Run `u click-words Placed 2`, `u key cmd-a`, `u type Edited` and `u key enter`. The card shows `Edited`.
- **In the canvas view.** Run `u key cmd-f`, `u type "New note"`, `u key enter`, `u type "Canvas thought"` and `u key enter`. A card `Note` shows `Canvas thought`.
- **With a double-click.** Run `u click 150 600 2`, `u shot field.png`, `u type "Second thought"` and `u key enter`. A card `Note` at that place shows `Second thought`.
- **Turn into a question.** Open the menu of the card `Canvas thought` with `u press "Card menu" N` and run `u press "Ask"`. The card becomes `Stand-in answer` with `“Canvas thought”` above the text.
- **Delete.** Make another docked note `Dock` on `high`. Run `u press "Note: Dock"` and `u press "Delete note"`. The button is gone.
- **React.** Run `u click-words sea 2`, `u wait "Thumbs up"` and `u key up`. The passage is a link `Note on this passage`. Run `u press "Note on this passage" N` and `u press "Remove reaction"`. The link is gone.

## Gotchas

- `Remove reaction` disappears a moment after the pointer leaves. Press it right after the passage.
- After a double-click in the canvas view, take a picture before you type. It waits for the field, and letters typed earlier open the search.
- An empty note keeps the words it had.
- `Ask` is only there for a note that can be a question.
- Not driven yet: bold and italic, pasted pictures, and `Ask` in an open note.
