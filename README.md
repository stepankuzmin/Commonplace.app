# Commonplace

A Mac app for reading something hard with an AI beside you. Open a document, select the part you don't understand, and ask. The answer opens as a new card next to the text, and you can ask about that card too. In a chat, side questions pile up in one long thread. Here each one gets its own branch, and the document stays in view.

- **Your choice of AI.** Use the Claude Code or Codex plan you already have, OpenRouter with your key, Ollama on your Mac, or any server with an OpenAI-compatible API.
- **PDFs, Markdown, and web pages.** In a PDF, you can also draw a box around a figure or a formula and ask about it.
- **More than text.** Answers can have formulas, highlighted code, tables, diagrams, and quizzes.
- **Files you own.** A canvas is saved as a `.canvas` file in the open [JSON Canvas](https://jsoncanvas.org/spec/1.0/) format. You can also save it as a web page that opens in any browser.
- **Private.** No account and no telemetry. A question goes only to the AI you chose.
- **Native.** Written in Rust with [GPUI](https://www.gpui.rs). The app is 46 MB.

![A document about river deltas on the canvas, with two answers beside the passages they explain and a follow-up below one of them](.github/screenshots/canvas.png)

Commonplace is inspired by [Rabbithole](https://github.com/shlokkhemani/rabbithole), which runs in the browser.

## Install

There is no download yet, so you build the app yourself. You need macOS 15 or later, the Xcode command-line tools (`xcode-select --install`), and [Rust](https://rustup.rs).

```sh
git clone https://github.com/stepankuzmin/Commonplace.app commonplace
cd commonplace
make install
open /Applications/Commonplace.app
```

## Connect Claude Code or Codex

A coding agent can open documents in Commonplace and answer the questions you ask there.

```sh
claude mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
codex mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
```

## Development

`make test` runs the tests. Read [CONSTRAINTS.md](CONSTRAINTS.md) before you change the code.

## License

[MIT](LICENSE). [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists the other software in the app.
