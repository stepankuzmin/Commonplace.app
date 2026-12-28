# MindMap GPUI

A trial of the MindMap Mac app written in Rust with [GPUI](https://gpui.rs), to
compare how it feels with the Swift app. It opens the same `.canvas` files. It
keeps its own settings, undo history and OpenRouter key, and it does not become
the default app for `.canvas` files.

## Build and run

You need an Apple silicon Mac, the Xcode Command Line Tools and
[rustup](https://rustup.rs). The first build downloads Rust 1.101 for this
folder only.

```sh
make
open -a "$PWD/build/MindMapGPUI.app" sample.canvas
```

The app saves changes as you work, so open a copy of any canvas you care about.

Press **Command+,** to choose OpenRouter, Claude Code or Codex. Claude Code and
Codex use the sign-in of their command-line tools.

## Ask from the terminal

```sh
./mindmap ask notes.canvas "What is a mind map? Answer in five words." claude
```

## Test

```sh
make test
```

The tests cover the file format, undo history, Markdown, providers and the
window itself, with a pretend screen, clipboard and file dialogs.
`scripts/drive.sh` sends scripted clicks, keys and scrolls to the real app and
can save pictures of its window. It uses a separate home folder.

## Where things are

| File | What it does |
| --- | --- |
| `src/mindmap.rs` | The canvas and everything people do with it |
| `src/board.rs` | Paints the canvas and handles the mouse and trackpad |
| `src/card.rs` | One card |
| `src/text.rs` | Lays out text once and paints it at any zoom |
| `src/editor.rs` | Text fields |
| `src/panels.rs` | Tools, question box, sidebar and reading mode |
| `src/files.rs`, `src/document.rs`, `src/history.rs` | Saving, the file format and undo |
| `src/provider.rs`, `src/cli.rs`, `src/transfer.rs` | Asking, the terminal command, import and export |

## Limits

- GPUI's file dialogs cannot filter by type, so the Open dialog lists every file.
- Text fields have no spell check, dictation controls or Look Up.
- Text does not bounce at the end of a scroll.
- Right-to-left text is shown, but the caret and selection in it are not accurate.
