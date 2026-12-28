# Reader

The reader shows a document in the full height of the window, and beside it the documents that lead to it.

## Sub-features

- `reader-open` opens a document.
- `reader-ask` has a field at the end of the current document.
- `reader-trail` puts an answer beside its source.
- `reader-alone` shows one document and folds the others into tabs.
- `reader-marks` walks through the passages with an answer.
- `reader-text-size` changes the size of the text.
- `reader-close` goes back to the canvas.

## How to get to it (user POV)

- Choose `Expand document` on a card, double-click the top of a card, or press Space on the canvas.
- Choose a marked passage or a dot in the reader to open its answer beside it.
- Choose `Back to canvas · Esc` or press Escape.

## Driving it with verify

Preconditions:

- The baseline launch, and the answer to `Why there?` from [ask.md](./ask.md).

- **Open.** Run `u key space` and `u wait "Back to canvas"`. `u tree` has the paragraphs of the current document as separate items.
- **Trail.** Go back with `u key escape`, run `u press "Expand document" 1` and `u press "Answer: Why there?"`. There are two documents, and the second has `See this in its original context` and `Close Stand-in answer`.
- **Alone.** Run `u key f`. `tour` is a tab named `Show tour`, and a button `Show the whole trail` appears. `u key f` brings both back.
- **Marks.** Run `u key left`, `u key j` and `u shot mark.png`. The passage `delta` is highlighted.
- **Text size.** Run `u press "Increase text size"`. The words in `u shot` are larger.
- **Close.** Run `u key escape`. The answer closes first. The next `u key escape` shows the group `Cards` again.

## Gotchas

- Space opens the card that was used last, which is not always the first one.
- The keys are `j`, `k`, Enter, Left, Right, `f`, Backspace, the arrows, Page Up, Page Down, Home and End.
- Paragraphs below the window are in `u tree` too, with places greater than 800.
- Not driven yet: `More` and `Less` on a long question, Backspace to the source, and double-clicking a card.
