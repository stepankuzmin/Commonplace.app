# Commonplace for macOS

A native macOS app that opens a document on a canvas. Select a passage and ask about it. The answer becomes a new card beside it, and you can ask about that one too.

It is a rebuild of [Rabbithole](https://github.com/shlokkhemani/rabbithole) in Rust with [GPUI](https://www.gpui.rs). It saves and exports [JSON Canvas](https://jsoncanvas.org/spec/1.0/) files (`.canvas`). Opening a canvas adds a copy to the library. Questions, reading positions and embedded attachments use the `commonplace` field. Older Rabbithole documents and snapshots cannot be opened.

## Build and start

You need macOS 15 or later, the Xcode command-line tools and [rustup](https://rustup.rs), which installs the right Rust version by itself.

```sh
make app
open build/Commonplace.app
```

To keep it, move `build/Commonplace.app` to `/Applications`. `make test` runs the tests.

At the first start, choose who answers: OpenRouter with your key, Claude Code or Codex with the plan you already have, Ollama on this Mac, or any server that speaks the language of OpenAI.

## Where things are

| What | Where |
| --- | --- |
| Rabbitholes, their pictures and your settings | `~/Library/Application Support/Commonplace` |
| API keys | the macOS Keychain, under the name `Commonplace` |

Nothing leaves your Mac except what you ask: the question and the documents above it go to the provider you chose, and pages you open come straight from their site. Web images in answers load only after you click Load above the answer, because an image address can carry words of your conversation to a stranger. A build you make yourself has no developer signature, so macOS may ask once after each build whether the app may read its key again. To be asked only once, create a self-signed code signing certificate named `Commonplace Local Signing` in Keychain Access.

## Let an agent use it

Claude Code and Codex can open canvases in the app and answer the questions you ask there.

```sh
claude mcp add rabbithole -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
codex mcp add rabbithole -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
```

Then ask the agent to open something in Rabbithole. Its call stays open while it waits for your questions, so if your agent ends long calls, raise its tool timeout. Questions are saved, and the agent answers them when it opens the Rabbithole again.

## License

MIT. The colors, texts, and icons come from the original, whose license is in `LICENSE-ORIGINAL`. `THIRD-PARTY-NOTICES.md` lists the other software in the app.
