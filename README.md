<img src="AppIcon.svg" width="128" alt="MindMap app icon">

# MindMap

MindMap is a Mac app for exploring a topic with AI on a canvas instead of in a
chat. Select any passage in an answer and ask about it. The new answer opens in
its own card, linked to that passage, so you can follow a side question without
losing your place.

- **Bring your own AI.** Use your Claude Code or Codex sign-in without an API key, or choose any OpenRouter model with your own key.
- **Keep your files.** MindMap saves canvases on your Mac as `.canvas` files in the open [JSON Canvas](https://jsoncanvas.org) format.
- **Start from a source.** Import a PDF, a Markdown file, a webpage or the clipboard, then ask about it.
- **Read without clutter.** Reading mode shows one card at a time, with the path that led to it and the branches that follow.
- **Take it with you.** Copy a card or its whole trail as Markdown, or save the canvas as one HTML page.

You can also ask from the terminal. MindMap prints the answer and adds it to the
canvas as a card:

```sh
./mindmap ask notes.canvas "What is a mind map? Answer in five words." claude
# Visual diagram branching connected ideas.
```

---

## Get started

You need an Apple silicon Mac with macOS 15 or later.

1. Install the Xcode Command Line Tools with Swift 6 or later, if you don't have them. Wait for the installer to finish.

   ```sh
   xcode-select --install
   ```

2. Download the code.

   ```sh
   git clone https://github.com/stepankuzmin/MindMap.app.git MindMap
   cd MindMap
   ```

3. Build and open the app.

   ```sh
   make
   open build/MindMap.app
   ```

4. Press **Command+,** and choose a provider under **Model**:
   - **Claude Code** or **Codex** uses the command-line tool on your Mac. Install it and sign in first.
   - **OpenRouter** needs an [API key](https://openrouter.ai/keys). MindMap can keep it in your Keychain.

5. Close Settings, type a question and press **Return**.

## Explore an answer

1. Select a passage in the answer. The question box opens.
2. Press **1** to explain it, **2** for a simpler version or **3** to go deeper. To ask something else, type your question and press **Return**.
3. Read the answer in the new card. Press **Command+[** to go back to the card you came from.

To scroll a long card, click it first. Scrolling anywhere else moves the canvas.

You can change the three quick questions in Settings. To add your own thoughts,
type them in the question box and click **Note**.

## Shortcuts

| Action | Keys |
| --- | --- |
| Ask about the selected card, or stop the answer | Command+Return |
| Try again after an answer fails or stops | Command+R |
| New card | Command+N |
| New canvas | Shift+Command+N |
| Edit the selected card | Return |
| Delete the selected card, or a link you clicked | Delete |
| Undo or redo any change to the canvas, even after reopening it | Command+Z or Shift+Command+Z |
| Move between cards | Arrow keys or Tab |
| Go to the parent or first child card | Command+[ or Command+] |
| Reading mode | Control+Command+R |
| Document sidebar | Control+Command+S |
| Fit the canvas in the window | Command+1 |

## What leaves your Mac

> When you ask a question, MindMap sends it to the provider you chose, together with the card’s full text and the selected passage.

Webpage import downloads the page straight from its site. Canvases stay on your
Mac, and MindMap saves changes as you work. It keeps the undo history of each
canvas, including text you deleted, in
`~/Library/Application Support/MindMap/History`.

## Ask from the terminal

Run the command from the project folder after `make`:

```sh
./mindmap ask FILE.canvas "Question" [claude|codex|openrouter]
```

MindMap creates the file if it doesn’t exist. If you leave out the provider, it
uses the one from Settings.

## Measure speed

`make bench` launches MindMap, sends it real scrolls, drags and keys, and records
when the display shows the result. Run it before and after a change, on the same
Mac and display, and compare the tables.

```sh
make bench                      # every test, about 7 minutes
make bench TESTS="pan type"     # only these tests
```

| Test | What it does | What it measures | Target |
| --- | --- | --- | --- |
| `launch` | Opens the app with a small canvas | Seconds until the canvas is on screen and the app can react | 0.25 |
| `open` | Opens a large canvas in the running app | Same | 0.32 |
| `pan`, `zoom`, `drag` | Moves the canvas or a card for about a second | Dropped frames | 0 |
| | | Late time per second of movement, in ms | 5 |
| `scroll`, `tab`, `type` | Scrolls once, goes to the next card, types a letter in a card | Milliseconds from the input to the new picture | 33 |
| `stream` | Asks a question and gets a long answer from a local test server | Longest time the app could not react, in ms | 16.7 |

- Each test runs 5 times. The small canvas has 9 cards, the large one 525, with about 2.4 KB of text each.
- A target applies to the median. For `scroll`, `tab` and `type` it applies to the slowest 1% of inputs, in the P99 column.
- The last column is the longest time the main thread could not react during the test, including the autosave. If it is long, look for slow code in MindMap. If it is short but frames still drop, look at what macOS has to draw, such as shadows and large layers.
- The benchmark takes over the pointer and the keyboard focus, so leave the Mac alone while it runs. It stops with an error if MindMap loses focus.
- Your terminal app needs permission for Screen & System Audio Recording and for Accessibility, in System Settings > Privacy & Security.
- The benchmark build has its own settings and test files. It never opens your canvases or contacts an AI provider.
