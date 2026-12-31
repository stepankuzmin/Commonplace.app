# Start a canvas

Start a canvas with a question, a file, pasted text or a link. The app edits an existing canvas file in place. Otherwise it opens a new canvas without a canvas file.

## Sub-features

- `start-ask` opens the answer to a question as a starting document.
- `start-paste` opens pasted text or Markdown.
- `start-link` opens an article, paper or web page.
- `start-file` opens Markdown, a PDF, a `.canvas` file or a Commonplace HTML snapshot.
- `start-recent` offers the files that were opened last, on a canvas without a document and in `Open Recent`.
- `start-refuse` says why something cannot be opened.

## How to get to it (user POV)

- Choose `New Canvas · ⌘N` at the top left, or `New Canvas` on the empty canvas.
- Press Command-N anywhere.
- Choose `New Canvas…` or `Open…` in the `File` menu, or press Command-O.
- Drop a file on the window, or open one from Finder.

## Driving it with verify

Preconditions:

- The baseline launch.

- **Dialog.** Run `u press "New Canvas · ⌘N"`. A window `Start a canvas` offers `Ask a question`, `Open a PDF or Markdown file`, `Paste text or Markdown` and `Open a link`.
- **Keyboard.** Close it with `u key escape` and run `u key cmd-n`. The same dialog appears.
- **Click beside.** Run `u click 60 400`. The dialog is gone. Open it again with `u key cmd-n`.
- **Ask.** Run `u press "Ask a question"`, `u type "What is a fjord?"` and `u key enter`. Then `u wait "stand-in answered"`. The only card is `What is a fjord?`.
- **Paste.** Run `u key cmd-n`, `u press "Paste text or Markdown"`, `u type "# Pasted title"` and `u key cmd-enter`. The only card is `Pasted title`.
- **Refused link.** Run `u key cmd-n`, `u press "Open a link"`, `u type "http://192.168.0.1/x"` and `u key enter`. `u read` shows `Addresses in the local network cannot be opened.`
- **File.** Run `$V stop NAME` and launch with the file. For Markdown, the filename without its extension becomes the title. For JSON Canvas, run `$V launch NAME "$PWD/tests/fixtures/corpus/05-deep-lineage.canvas"`. Run `u wait "Depth 0"`.
- **Recent.** Run `u key cmd-shift-p`, `u type "lineage"` and `u wait "Open 05-deep-lineage.canvas"`. Press Escape, run `u key cmd-shift-n` and look at a picture of the new window. It has `05-deep-lineage` below its buttons.
- **Saved.** Check `build/verify/NAME/files/05-deep-lineage.canvas`. The deep lineage fixture has seven nodes and six edges.
- **Changed file.** Launch with a `.canvas` file, change its text in `build/verify/NAME/files` with another program, and open it again with `u key cmd-shift-p`, its name and `u key enter`. `u tree` has `Do you want to show the new version?`. `u press "Show New Version"` shows the new text.

## Gotchas

- Pasted text needs Command-Enter. In the other two fields Enter is enough.
- Launching with a file reads it as Finder and `Open…` do, but does not prove the panel or the drop.
- A link that works needs the internet. Use a public page and say which one.
- Not driven yet: the open panel, dropping a file, opening from Finder into a running app, and a link that works.
