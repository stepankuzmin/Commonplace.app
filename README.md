<img src="assets/icon.svg" alt="Commonplace app icon" width="128">

# Commonplace for macOS

A native macOS app that opens a document on a canvas. Select a passage and ask about it. The answer is a new document, shown as a card beside it, and you can ask about that one too. A canvas is the set of documents that you open, save and share as one thing. Commands and tools call it a `book`.

It is inspired by [Rabbithole](https://github.com/shlokkhemani/rabbithole) and written in Rust with [GPUI](https://www.gpui.rs). It saves canvases as [JSON Canvas](https://jsoncanvas.org/spec/1.0/) files (`.canvas`). A `.canvas` file is opened in its place, and changes are saved to it by themselves. A canvas follows its file when you move or rename it in Finder. If another app has changed the file, Commonplace leaves it alone and says so. Open the file again to see the new version. Any other file opens as a new canvas and is never changed. Command-S saves at once, and asks where to put a new canvas. Closing or quitting asks about a canvas that has no file. After a crash it is there again. `Save As…` moves the canvas to another `.canvas` file, or writes a snapshot of it as one HTML file. Questions, reading positions and embedded attachments use the `commonplace` field.

## Build and start

You need macOS 15 or later, the Xcode command-line tools and [rustup](https://rustup.rs), which installs the right Rust version by itself.

```sh
make app
open build/Commonplace.app
```

To keep it, move `build/Commonplace.app` to `/Applications`. `make test` runs the tests.

In a new git worktree, run `make warm` once before the first build. It clones the compiled files of the main checkout, so the first build is shorter and the clones take almost no disk space.

At the first start, choose who answers: OpenRouter with your key, Claude Code or Codex with the plan you already have, Ollama on this Mac, or any server that speaks the language of OpenAI. The model must be able to use tools, so the settings list only those that can.

## Work on a canvas together with the model

While it answers, the model can read and search the open canvas, add documents, connect and arrange their cards, and rewrite what it wrote itself. You see what it did, with Undo. Changes to your words, removals and new sources wait until you choose `Apply`.

Ask it to bring a branch back into the card above, and it suggests a finding: a note on that document that names the documents it was made from. When one of them changes, the note says that it is outdated.

The model reaches only the open canvas. The link button at the top right gives it other canvases and files, and lets it use the web until you quit.

## Where things are

| What | Where |
| --- | --- |
| Canvases and their pictures | In the `.canvas` files where you put them |
| Your settings, canvases without a file, and what is open now | `~/Library/Application Support/Commonplace` |
| API keys | the macOS Keychain, under the name `Commonplace` |

Nothing leaves your Mac except what you ask: the question, the documents above it and what the model reads in the canvases you gave it go to the provider you chose, and pages you open come straight from their site. While the web is on, words from those canvases can also reach other sites. Web images in answers load only after you click Load above the answer, because an image address can carry words of your conversation to a stranger. macOS asks after each build whether the app may read its key again, unless the build is signed with a certificate from Apple. To be asked only once, add your Apple account in the settings of Xcode and create an `Apple Development` certificate there. The build finds it by itself.

## Let an agent use it

Claude Code and Codex can open canvases in the app and answer the questions you ask there.

```sh
claude mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
codex mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
```

Then ask the agent to open something in Commonplace. It waits for your questions with `next_question`. Questions are saved, and the agent answers them when it opens the canvas again.

The agent can also read, search and change every canvas that the app remembers, with the same rules as the model in the app: what is yours waits for you in the window.

Scripts use the same tools on one named canvas:

```sh
/Applications/Commonplace.app/Contents/MacOS/Commonplace tool read --book plan.canvas '{"view": "map"}'
```

## License

MIT. `THIRD-PARTY-NOTICES.md` lists the other software in the app.
