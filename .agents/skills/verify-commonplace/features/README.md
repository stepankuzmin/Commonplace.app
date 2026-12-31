# Commonplace verification map

This folder is the maintained source for verifying what a person can do in Commonplace. Read this file before driving the app, then use the file of the feature as the recipe.

## Baseline preconditions

- Work in the root of the repository and define two names:

  ```sh
  V=.agents/skills/verify-commonplace/scripts/verify
  u() { $V ui NAME "$@"; }
  ```

- Launch with the tour document, unless the file of the feature says otherwise:

  ```sh
  $V launch NAME .agents/skills/verify-commonplace/seed/tour.md
  ```

- `$V doctor NAME` says that the copy is ready.
- Never drive an app that this run did not start.

## Driving conventions

- Start every recipe from a fresh launch unless its preconditions say otherwise.
- Treat labels as literal. They contain characters such as `·`, `…` and `↗`.
- `X Y` stands for a place that `u tree` or `u read` has just printed.
- Undo a change or stop the copy before the next recipe.
- The baseline launch creates a canvas without a canvas file. Opening another one, or closing the window, asks `Do you want to keep “tour”?`. Run `u press Delete`, `u press Cancel` or `u press "Save…"`. `quit` does not answer. It ends the app, and the canvas is there at the next launch.

## Proof and skip reporting

- Keep the output of `u tree` and a picture from before and after the action.
- For a change that is saved, also show it in `build/verify/NAME/data` or after `quit` and `launch`.
- Write down the ID of the sub-feature and the entry point with each piece of evidence.
- Report an entry point that cannot be reached with the command that was tried and what was missing.
- Do not report an entry point as verified because another one worked.

## Feature entry contract

Each file starts with a title and one paragraph about what the person sees. Then it has exactly four sections in this order:

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every entry point.
3. `Driving it with verify` starts with `Preconditions:` and pairs each action with its command and what can be seen afterwards.
4. `Gotchas` lists bugs that are not fixed, each starting with `Bug:`, then traps, and the entry points that nobody has driven yet.

Keep how the code works out of the map.

## Features

- [Set up who answers](./model-setup.md): the first start, the five providers, keys and models.
- [Start a canvas](./start-canvas.md): a question, a file, pasted text or a link.
- [Ask](./ask.md): about a passage or a document, quick questions, stopping and retrying.
- [Notes and reactions](./notes.md): notes on a passage and in the canvas view, thumbs, and turning a note into a question.
- [Cards](./cards.md): moving, resizing, renaming, collapsing, pinning and deleting.
- [Move around the canvas view](./canvas.md): panning, zooming, tidying and the keyboard.
- [Reader](./reader.md): the trail of documents beside each other.
- [Search](./search.md): documents with Command-F and commands with Shift-Command-P.
- [What documents show](./document-content.md): formulas, code, diagrams, visuals, quizzes and pictures.
- [PDFs](./pdf.md): pages, selections, areas and transcription.
- [Save and share](./save-share.md): saving, JSON Canvas files, snapshots and copying Markdown.
- [Settings](./settings.md): theme, reading size, auto-collapse, quick questions, drawing with Codex and MCP servers.
- [Agents](./agents.md): Claude Code and Codex through the MCP server, and the command line.
- [The model works on the canvas](./model-tools.md): what it adds, what waits for the person, findings, other canvases and the web.
- [Window and menu bar](./window-menu.md): the menus, the project menu, and what comes back after a restart.
