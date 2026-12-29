# Ask

A person selects a passage or uses the field below a card, and the answer becomes a new card while it arrives. The passage stays marked and leads to the answer.

## Sub-features

- `ask-passage` asks about selected words.
- `ask-document` asks a follow-up about a whole document.
- `ask-quick` asks a quick question with one key.
- `ask-stop` ends an answer that is arriving.
- `ask-retry` offers to try again after a failure.
- `ask-canvas` asks from a new note on the canvas.

## How to get to it (user POV)

- Select words on a card or in the reader. Dragging over words selects them only on an active card. A double-click selects a word and a triple-click a paragraph, on every card. A field appears at the selection.
- Choose `+ Ask or note` below a card, or the field at the end of a document in the reader.
- Double-click the empty canvas, write, and choose `Ask`.

In a field, Command-Enter or `Ask` asks. The keys 1, 2 and 3 ask a quick question while the field is empty.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Select.** Run `u click-words delta 2` and `u wait "Thumbs up"`. A field `Ask or note` has `Explain`, `ELI5`, `Go deeper`, `Thumbs up` and `Thumbs down` below it.
- **Ask.** Run `u type "Why there?"` and `u key cmd-enter`, then `u wait "stand-in answered"`. A card `Stand-in answer` shows `“Why there?”`, and `tour` has a link `Answer: Stand-in answer`. The last line of `provider.jsonl` contains `delta` and `Why there?`.
- **Drag.** Run `u click-words "River tour"` and `u select carries land`. The same field appears. Run `u key escape` twice.
- **Quick question.** Run `u click-words land 2`, `u wait "Thumbs up"` and `u key 1`. Another answer card appears.
- **Follow-up.** Run `u press "Ask or note about this document"`, `u type "And then?"` and `u key cmd-enter`. A card appears below `tour`.
- **Stop.** Ask `SLOW please` in the same way and run `u wait Stop`. Run `u press Stop`. The button becomes `Retry`, and the text that had arrived stays.
- **Failure.** Ask `FAIL please`. The new card has a button `Retry` and no answer.
- **From the canvas.** Run `u click X Y 2` on an empty place, `u shot field.png`, `u type Third`, `u press Ask` and `u wait "“Third”"`. A card `Stand-in answer` is at that place.

## Gotchas

- `Ask or note about this document` is there once for each card. Take the number of the card in `u tree` for the second argument of `press`.
- New cards can be outside the window. `u key cmd-k`, `u type "Zoom to fit"` and `u key enter` show all of them.
- Enter alone saves a note instead of asking.
- Not driven yet: a question with a pasted picture, and `Ask text-only`.
