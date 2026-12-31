# Commonplace

A Mac app for reading something hard with an AI beside you. Open a document, select the part you don't understand, and ask. The answer opens as a new card next to the text, and you can ask about that card too. In a chat, side questions pile up in one long thread. Here each one gets its own branch, and the document stays in view.

- **Your choice of AI.** Use the Claude Code or Codex plan you already have, OpenRouter with your key, Ollama on your Mac, or any server with an OpenAI-compatible API.
- **PDFs, Markdown, and web pages.** In a PDF, you can also draw a box around a figure or a formula and ask about it.
- **More than text.** Answers can have formulas, highlighted code, tables, diagrams, and quizzes.
- **Files you own.** A canvas is saved as a `.canvas` file in the open [JSON Canvas](https://jsoncanvas.org/spec/1.0/) format. You can also save an HTML snapshot that opens in any browser and loads nothing from the internet.
- **Private.** No account and no telemetry. You choose the AI provider, and it can use only the canvas you ask in. Commonplace asks before the model uses the web and before a document loads web images. MCP servers that you add get queries from the model.
- **Native.** Written in Rust with [GPUI](https://www.gpui.rs). The app is 52 MB.

![A document about river deltas in the canvas view, with two answers beside the passages they explain and a follow-up below one of them](.github/screenshots/canvas.png)

Commonplace is inspired by [Rabbithole](https://github.com/shlokkhemani/rabbithole), which runs in the browser.

## Install

There is no download yet, so you build the app yourself. You need macOS 15 or later, the Xcode command-line tools (`xcode-select --install`), and [Rust](https://rustup.rs).

```sh
git clone https://github.com/stepankuzmin/Commonplace.app commonplace
cd commonplace
make install
open /Applications/Commonplace.app
```

At the first start, choose who answers: OpenRouter with your key, Claude Code or Codex with the plan you already have, Ollama on this Mac, or any server that speaks the language of OpenAI. The model must be able to use tools, so the settings list only those that can.

## Work on a canvas together with the model

While it answers, the model can read and search the open canvas, add documents, connect and arrange their cards, and rewrite what it wrote itself. You see what it did, with Undo. Changes to your words, removals and new sources wait until you choose `Apply`.

Ask it to bring a branch back into the card above, and it suggests a finding: a note on that document that names the documents it was made from. When one of them changes, the note says that it is outdated.

The model can use only the canvas you ask in.

## Allow the web

Two things can reach the internet from a canvas: the model, when it searches or reads a web page, and images in a document. Both wait until you allow them in the bar above the text:

- **Allow** is for this answer, or for the images in this document.
- **Allow until I quit** is for every answer, or for every image.

To change this for the whole app, open **Settings** and choose **Privacy**, or search for "web" in the command palette (⇧⌘P). When you quit, Commonplace forgets what you allowed.

An HTML snapshot has the web images that you allowed. In place of the others, it shows their descriptions.

## Give the model an MCP server

The model can use tools from other services through MCP servers. For example, to search research papers with [Consensus](https://docs.consensus.app/consensus-mcp):

1. Open **Settings** and choose **MCP servers**.
2. Enter `https://mcp.consensus.app/mcp` and press Return.
3. Approve Commonplace in your browser.

The model does not ask before it uses a tool, including tools that change or delete things in your account. The sign-in is stored in your Keychain. **Remove** deletes it.

Commonplace supports MCP servers over Streamable HTTP, with browser sign-in or without an account. It does not support API keys.

## Connect Claude Code or Codex

A coding agent can open documents in Commonplace and answer the questions you ask there.

```sh
claude mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
codex mcp add commonplace -- /Applications/Commonplace.app/Contents/MacOS/Commonplace mcp
```

Then ask the agent to open something in Commonplace. It waits for your questions with `next_question`. Questions are saved, and the agent answers them when it opens the canvas again.

The agent can read, search and change only the canvases that it opened in this way. Changes to what you wrote wait for you in the window, as they do for the model in the app. It sees only the titles of your other canvases.

Scripts use the same tools on one named canvas:

```sh
/Applications/Commonplace.app/Contents/MacOS/Commonplace tool read --canvas plan.canvas '{"view": "map"}'
```

## Development

`make test` runs the tests. Read [CONSTRAINTS.md](CONSTRAINTS.md) before you change the code. Use the [glossary](GLOSSARY.md) for Commonplace terms.

## License

[MIT](LICENSE). [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md) lists the other software in the app.
