# Start a canvas

Start a canvas with a question, a file, pasted text or a link. Commonplace saves a copy in the library. A JSON Canvas file can already contain several cards.

## Sub-features

- `start-ask` turns a question into the first document.
- `start-paste` opens pasted text or Markdown.
- `start-link` opens an article, paper or web page.
- `start-file` opens Markdown, a PDF, a `.canvas` file or a Commonplace HTML snapshot.
- `start-refuse` says why something cannot be opened.

## How to get to it (user POV)

- Choose `New Canvas · N` at the top left, or `New Canvas` on the empty canvas.
- Press `n` on the canvas, in the reader or in the list, or Command-N anywhere.
- Choose `New Canvas…` or `Open…` in the `File` menu, or press Command-O.
- Drop a file on the window, or open one from Finder.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Dialog.** Run `u press "New Canvas · N"`. A window `Enter a canvas` offers `Ask a question`, `Open a document`, `Paste text or Markdown` and `Open a link`.
- **Keyboard.** Close it with `u key escape` and run `u key n`. The same dialog appears.
- **Ask.** Run `u press "Ask a question"`, `u type "What is a fjord?"` and `u key enter`. Then `u wait "stand-in answered"`. The only card is `What is a fjord?`.
- **Paste.** Run `u key n`, `u press "Paste text or Markdown"`, `u type "# Pasted title"` and `u key cmd-enter`. The only card is `Pasted title`.
- **Refused link.** Run `u key n`, `u press "Open a link"`, `u type "http://192.168.0.1/x"` and `u key enter`. `u read` shows `Addresses in the local network cannot be opened.`
- **File.** Run `$V stop NAME` and launch with the file. For Markdown, the filename without its extension becomes the title. For JSON Canvas, run `$V launch NAME "$PWD/tests/fixtures/corpus/05-deep-lineage.canvas"`. Run `u wait "Depth 0"`, then `u press "Canvases · S"` and `u wait "Deep lineage"`.
- **Saved.** Check `build/verify/NAME/data/*.canvas`. The deep lineage fixture has seven nodes and six edges.
- **Old files.** Launch with a `.rabbithole` file. Run `u read` and check for `Choose a Markdown, PDF, .canvas, or snapshot HTML file.` The library gains no canvas.

## Gotchas

- Pasted text needs Command-Enter. In the other two fields Enter is enough.
- Launching with a file reads it as Finder and `Open…` do, but does not prove the panel or the drop.
- A link that works needs the internet. Use a public page and say which one.
- Not driven yet: the open panel, dropping a file, opening from Finder into a running app, and a link that works.
