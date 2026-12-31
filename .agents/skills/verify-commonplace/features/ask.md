# Ask

A person selects a passage or presses Tab on a card, and the answer becomes a new card while it arrives. The passage stays highlighted and leads to the answer.

## Sub-features

- `ask-passage` asks about selected words.
- `ask-document` asks a follow-up about a whole document.
- `ask-quick` asks a quick question with one key.
- `ask-stop` ends an answer that is arriving.
- `ask-retry` offers to try again after a failure.
- `ask-canvas` asks from a new note in the canvas view.
- `ask-edit-question` changes a question where it stands and asks it again.
- `ask-edit-answer` changes an answer by hand and saves it as a new version.
- `ask-rewrite` asks one question, its branch, its siblings or the whole tree again.
- `ask-versions` shows the old versions behind a card and brings one back with the cards that stood below it.
- `ask-select-again` lets a person select a passage again that is gone from a new answer, or in it more than once.

## How to get to it (user POV)

- Select words on a card or in the reader. Dragging over words selects them only on a selected card. In the starting document, a double-click selects a word and a triple-click a paragraph. A field appears at the selection.
- Press Tab on a selected card, or use the field at the end of a document in the reader.
- Double-click empty space in the canvas view, write, and choose `Ask`.
- Double-click a question, on its card or at the top of its document in the reader, or choose `Edit question` in the card menu. Command-Enter or `Rewrite` asks again. Escape changes nothing.
- Double-click an answer, or a document that an agent added. The caret is where the click was. Enter or `Save` keeps the change. Escape changes nothing. Command-Shift-E also opens the starting document.
- Choose `Rewrite`, `Rewrite branch`, `Rewrite siblings` or `Rewrite tree` in the card menu.
- Click the edges above a card, or choose `Versions` in its menu, or the button `2 versions` at the top of a document in the reader.
- Choose `Select again` below a question that has lost its passage, and select words in the document above it.

In a field, Command-Enter or `Ask` asks. The keys 1, 2 and 3 ask a quick question while the field is empty. A field in empty space in the canvas view has no quick questions, because there is no document they could be about.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Select.** Run `u click-words delta 2` and `u wait "Thumbs up"`. A field `Ask or note` has `Explain`, `ELI5`, `Go deeper`, `Thumbs up` and `Thumbs down` below it.
- **Ask.** Run `u type "Why there?"` and `u key cmd-enter`, then `u wait "stand-in answered"`. A card `Stand-in answer` shows `“Why there?”`, and `tour` has a link `Answer: Stand-in answer`. The last line of `provider.jsonl` contains `delta` and `Why there?`.
- **Drag.** Run `u click-words "River tour"` and `u select carries land`. The same field appears. Run `u key escape` twice.
- **Quick question.** Run `u click-words land 2`, `u wait "Thumbs up"` and `u key 1`. Another answer card appears.
- **Follow-up.** Press Escape until no card has a blue edge. Click the text of `tour`, run `u key tab`, `u type "And then?"` and `u key cmd-enter`. A card that branches from `tour` appears.
- **Stop.** Ask `SLOW please` in the same way and run `u wait Stop`. Run `u press Stop`. The button becomes `Retry`, and the text that had arrived stays.
- **Failure.** Ask `FAIL please`. The new card has a button `Retry` and no answer.
- **From the canvas view.** Run `u click X Y 2` on an empty place, `u shot field.png`, `u type Third`, `u press Ask` and `u wait "“Third”"`. A card `Stand-in answer` is at that place.

The next steps start from a canvas that begins with a question. Run `u key cmd-n`, `u press "Ask a question"`, `u type "What is a fjord?"` and `u key enter`. Ask `Why there?` about `harbour` in its answer, and `And then?` about the card with `u key tab`.

- **Rewrite a branch.** Run `u press "Card menu" 1` and `u shot menu.png`, then `u press "Rewrite branch"`. `provider.jsonl` gets the first question again, and the other two after it. Each card has a button `2 versions`.
- **Change an answer.** Click a word of the first answer with a count of 2, run `u type " Edited."` and `u key enter`. The card has `3 versions`, and the cards below it stay.
- **Change a question.** Choose `Edit question` in the first card menu, run `u type " PICTURE"` and `u key cmd-enter`. Only the first card is left. Run `$V quit NAME` and `$V launch NAME`, then `u press "4 versions"` and `u press "Version 3"`. The other cards are back.
- **Lose a passage.** Choose `Edit question`, run `u type " PICTURE"` and `u key cmd-s`, then choose `Rewrite branch`. `Why there?` keeps its answer and has a button `Select again`, and `provider.jsonl` has no new question about `harbour`. `And then?` has a new answer. Press `Select again` and drag over a word of the first answer. `Why there?` goes out with that word.
- **Without the pointer.** Press Escape until no card has a blue edge, then run `u key right`, which selects a card, and go to an answer with the arrows. `u key cmd-e` opens its question and `u key escape` closes it. `u key cmd-shift-e` opens the answer. `u key cmd-r` and `u key cmd-shift-r` do the same as `Rewrite` and `Rewrite branch`. Run `u key cmd-shift-p`, `u type versions` and `u key enter`. The list of versions opens, and the arrows move in it.
- **Fail and stop.** Go back to a version without `PICTURE`. Double-click `Why there?`, run `u type " FAIL"` and `u key cmd-enter`. The old answer stays, with `Retry` below it. Do the same with `SLOW`, and run `u press Stop` while the answer arrives. The old answer is back.

## Gotchas

- New cards can be outside the window. `u key cmd-f`, `u type "Zoom to fit"` and `u key enter` show all of them.
- Enter alone saves a note instead of asking.
- `Rewrite` takes the cards below away with the old version. They come back with it. `Rewrite branch` and a change by hand leave them there.
- A first try that is stopped keeps the text that had arrived. Later tries that are stopped show the answer from before.
- After `press "Card menu"`, take a picture before the next `press`. `tree` can still show the window without the menu, and a second press closes it.
- The stand-in answers `PICTURE` before it looks for `SLOW`, and the title of the canvas is part of every question.
- Not driven yet: a question with a pasted picture, `Ask without images`, `Rewrite siblings` and `Rewrite tree`.
