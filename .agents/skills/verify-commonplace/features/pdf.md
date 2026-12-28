# PDFs

A PDF opens as a card with its real pages. A person can select its text or draw an area and ask about it, zoom the pages, or let a model write a text version.

## Sub-features

- `pdf-pages` shows and scrolls the pages.
- `pdf-text` asks about selected text.
- `pdf-area` asks about an area, with its picture.
- `pdf-zoom` zooms only the pages.
- `pdf-convert` replaces the pages with a text version.

## How to get to it (user POV)

- Open a PDF as in [start-rabbithole.md](./start-rabbithole.md).
- Use the bar at the top of the card or, in the reader, at the top of the window.

## Driving it with verify

Preconditions:

- `$V launch NAME "$PWD/tests/fixtures/pdfs/links.pdf"`

- **Pages.** `u read` shows `An address`, `The next page`, `Ask about an area`, `100%` and `Create text version`.
- **Text.** Run `u click-words page 2` and `u wait "Thumbs up"`. The field `Ask or note` appears.
- **Area.** Press Escape, run `u click-words "Ask about an area"` and `u drag 430 230 700 420`. The same field appears. Run `u type "Region?"` and `u key cmd-enter`. The last question in `provider.jsonl` starts with `Selection region image: attached (page 1)` and ends with `[picture]`.
- **Zoom.** Run `u key space`, `u wait "Zoom PDF in"` and `u press "Zoom PDF in"`. `u read` shows `125%`. `u press "Reset PDF zoom"` shows `100%`.
- **Text version.** In a new launch, run `u click-words "Create text"` and `u wait "stand-in answered"`. The card shows text and no pages.

## Gotchas

- The bar on a card is not in `u tree`. Use `click-words` there, or `press` in the reader.
- `Create text version` is only offered while no answer hangs on the PDF.
- A text version of a short PDF is done in seconds. `tests/fixtures/pdfs/my_long-list.pdf` leaves more time for `Cancel`.
- Not driven yet: `Cancel`, links inside a PDF, copying its text, and a PDF without text.
