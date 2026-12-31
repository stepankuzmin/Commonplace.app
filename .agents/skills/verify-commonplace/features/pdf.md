# PDFs

A PDF opens as a card with its real pages. A person can select its text or draw an area and ask about it, zoom the pages, or let a model transcribe it.

## Sub-features

- `pdf-pages` shows and scrolls the pages.
- `pdf-text` asks about selected text.
- `pdf-area` asks about an area, with its picture.
- `pdf-zoom` zooms only the pages.
- `pdf-transcribe` replaces the pages with a transcription.

## How to get to it (user POV)

- Open a PDF as in [start-canvas.md](./start-canvas.md).
- Use the bar at the top of the card or, in the reader, at the top of the window.

## Driving it with verify

Preconditions:

- `$V launch NAME "$PWD/tests/fixtures/pdfs/links.pdf"`

- **Pages.** `u read` shows `An address`, `The next page`, `Ask about an area`, `100%` and `Create transcription`.
- **Text.** Run `u click-words Here 2` and `u wait "Thumbs up"`. The field `Ask or note` appears.
- **Area.** Press Escape, run `u click-words "Ask about an area"` and `u drag 430 230 700 420`. The same field appears. Run `u type "Area?"` and `u key cmd-enter`. The last question in `provider.jsonl` starts with `Selected area image: attached (page 1)` and ends with `[picture]`.
- **Scroll.** Run `u key escape` until the card has no blue edge. `u scroll 640 450 0 -60` moves the whole card, and `u scroll 640 450 0 60` takes it back. Run `u click 640 450` and `u scroll 640 450 0 -300`. The pages move and the heading does not.
- **Page link.** Run `u click-words "The next page"`. The pages move to the second one.
- **Zoom.** Run `u key enter`, `u wait "Zoom PDF in"` and `u press "Zoom PDF in"`. `u read` shows `125%`. `u press "Reset PDF zoom"` shows `100%`. `u scroll 640 400 0 40 ctrl` shows `149%`.
- **Transcription.** In a new launch, run `u click-words "Create transcription"` and `u wait "stand-in answered"`. The card shows text and no pages.

## Gotchas

- `An address` is a link that opens the person's browser. Do not click it.
- The bar on a card is not in `u tree`. Use `click-words` there, or `press` in the reader.
- `Create transcription` is only offered while no answer hangs on the PDF.
- A transcription of a short PDF is done in seconds. `tests/fixtures/pdfs/my_long-list.pdf` leaves more time for `Cancel`.
- Not driven yet: `Cancel`, pinching, links to web pages, copying its text, and a PDF without text.
