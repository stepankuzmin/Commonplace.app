# What documents show

Besides text, documents show formulas, colored code, tables, diagrams, visuals, quizzes and pictures. Some of these can be opened large, copied or answered.

## Sub-features

- `content-render` draws formulas, code, tables, diagrams and visuals.
- `content-wide` scrolls wide code, tables and formulas sideways.
- `content-large` opens a diagram, a visual or a picture over the whole window, and zooms it there.
- `content-code` copies a block of code.
- `content-quiz` checks an answer and starts again.
- `content-web-images` waits for permission before it loads pictures from the web.
- `content-ask-visual` asks about words selected in a diagram or a visual.
- `content-link` opens a link in the browser.

## How to get to it (user POV)

- Open a document that has these blocks. An answer can have them too.
- Choose a diagram, a visual or a picture to see it large. Scroll there to zoom, and drag to move a picture that is zoomed.
- Scroll sideways with two fingers over wide code on a selected card.
- Choose `Copy code` on a block of code, an option of a quiz, or `Allow` above a document with web images.

## Driving it with verify

Preconditions:

- The baseline launch. The tour has all of these except a picture.

- **Draw.** Run `u shot content.png`. The picture shows the formula, the colored code, the boxes `Spring`, `River` and `Sea`, and the boxes `Upstream` and `Downstream`.
- **Large.** Run `u press "Open diagram fullscreen"` and `u shot large.png`. The diagram fills the window. Run `u scroll 640 400 0 100` and `u shot zoomed.png`. The diagram is larger. `u key escape` closes it.
- **Wide code.** Run `u click-words "River tour"`, take the place of `Copy code` from `u tree` and run `u scroll X Y -9000 0`. `u read` shows `up to the banks`. `u scroll X Y 9000 0` takes it back.
- **Code.** Run `u copied press "Copy code"`. It prints the line that starts with `fn flow`.
- **Quiz.** Run `u click-words "River tour"`, `u press "At its spring"`, `u scroll 640 600 0 -400` and `u read`. It shows `The land is flat there.` Run `u press "Try again"`. The explanation is gone.
- **Web images.** Click the text of the card, run `u key tab` and ask `PICTURE`. The answer has the buttons `Allow: Web images from example.com` and `Allow until I quit: Web images from example.com`. Press the first one. Both are gone. After `quit` and `launch NAME` they are back.

## Gotchas

- While a diagram is large, `u tree` still lists the canvas view behind it and not the button `Close`. Close it with Escape before anything else.
- After one answer the other options of a quiz cannot be pressed until `Try again`.
- `Allow` asks `example.com` for a picture that does not exist. It proves the permission, not the drawing. Launch with `tests/fixtures/corpus/20-multi-assets.canvas` to check attachment import. Its three files in `build/verify/NAME/data/assets/corpus-multi-assets` contain incomplete image data.
- `the example page` opens the person's browser. Do not click it without permission.
- Not driven yet: scrolling a wide table or formula, links, asking about a visual, resizing a picture, and dragging a zoomed diagram.
