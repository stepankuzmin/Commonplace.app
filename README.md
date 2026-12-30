<img src="assets/icon.svg" alt="Commonplace app icon" width="128">

# Commonplace for macOS

A native macOS app that opens a document on a canvas. Select a passage and ask about it. The answer becomes a new card beside it, and you can ask about that one too. All cards that grow from one document are a book.

It is a rebuild of [Rabbithole](https://github.com/shlokkhemani/rabbithole) in Rust with [GPUI](https://www.gpui.rs). It saves books as [JSON Canvas](https://jsoncanvas.org/spec/1.0/) files (`.canvas`). A `.canvas` file is opened in its place, and changes are saved to it by themselves. A book follows its file when you move or rename it in Finder. If another app has changed the file, Commonplace leaves it alone and says so. Open the file again to see the new version. Any other file opens as a new book and is never changed. Command-S saves at once, and asks where to put a new book. Closing or quitting asks about a book that has no file. After a crash it is there again. `Save As…` moves the book to another `.canvas` file, or writes a copy as a web page. Questions, reading positions and embedded attachments use the `commonplace` field.

## Build and start

You need macOS 15 or later, the Xcode command-line tools and [rustup](https://rustup.rs), which installs the right Rust version by itself.

```sh
make app
open build/Commonplace.app
```

To keep it, move `build/Commonplace.app` to `/Applications`. `make test` runs the tests.

In a new git worktree, run `make warm` once before the first build. It clones the compiled files of the main checkout, so the first build is shorter and the clones take almost no disk space.

At the first start, choose who answers: OpenRouter with your key, Claude Code or Codex with the plan you already have, Ollama on this Mac, or any server that speaks the language of OpenAI.

## Where things are

| What | Where |
| --- | --- |
| Books and their pictures | In the `.canvas` files where you put them |
| Your settings, books without a file, and what is open now | `~/Library/Application Support/Commonplace` |
| API keys | the macOS Keychain, under the name `Commonplace` |

Nothing leaves your Mac except what you ask: the question and the documents above it go to the provider you chose, and pages you open come straight from their site. Web images in answers load only after you click Load above the answer, because an image address can carry words of your conversation to a stranger. macOS asks after each build whether the app may read its key again, unless the build is signed with a certificate from Apple. To be asked only once, add your Apple account in the settings of Xcode and create an `Apple Development` certificate there. The build finds it by itself.

## Let an agent use it

Claude Code and Codex can open books in the app and answer the questions you ask there.

```sh
claude mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
codex mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
```

Then ask the agent to open something in Commonplace. Its call stays open while it waits for your questions, so if your agent ends long calls, raise its tool timeout. Questions are saved, and the agent answers them when it opens the book again.

## License

MIT. The colors, texts, and icons come from the original, whose license is in `LICENSE-ORIGINAL`. `THIRD-PARTY-NOTICES.md` lists the other software in the app.
