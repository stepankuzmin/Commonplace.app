---
name: verify-commonplace
description: Drives the real Commonplace macOS app (GPUI canvas, reader, PDFs, settings, MCP server) in an isolated copy and captures proof. Use to verify a change in behavior, reproduce a bug, or take a screenshot of the running app.
---

# Verify Commonplace

Commonplace is a native macOS app. This skill starts a copy with its own data, a stand-in AI provider and stand-ins for Claude Code and Codex, and drives it through macOS accessibility and events sent to its process. The pointer does not move, the copy stays behind other windows, and the person can keep working.

All commands run from the root of the repository:

```sh
V=.agents/skills/verify-commonplace/scripts/verify
```

`NAME` below is any name in small letters, digits and hyphens, such as `ask-fix`. Copies with different names run side by side.

## Launch

```sh
$V launch NAME .agents/skills/verify-commonplace/seed/tour.md
```

It builds the app with `make bench-app` (about 90 seconds the first time, seconds after that), starts it and returns when the window can be driven. The last line is `NAME is ready: process …`. Any other ending is a failure with its reason.

- The file is optional. It can be Markdown, a PDF, a JSON Canvas file (`.canvas`) or a Commonplace HTML snapshot. Without it, the last canvas of that copy opens. The app changes a `.canvas` file in its place, so `launch` gives it a copy in `build/verify/NAME/files`.
- `launch NAME --new` starts without a provider, as at the first start.
- `quit NAME` ends the app with Command-Q and keeps its data. The next `launch NAME` shows what was saved.

The build has the `bench` feature, which adds measuring and lets a covered window draw. It has its own bundle identifier.

## Doctor

```sh
$V doctor NAME
```

It changes nothing. It checks that the process is the one this skill started, that the build is not older than the source, that the process uses its own data folder, that the stand-in provider answers and that the window has buttons. Run it first when anything looks wrong.

## Drive

```sh
$V ui NAME COMMAND [ARGUMENT...]
```

| Command | What it does |
| --- | --- |
| `tree` | Lists everything with a label or a value, and its middle as `at X Y` |
| `press LABEL [N]` | Presses the button, link, tab or menu item with exactly this label, or the Nth of them |
| `wait TEXT [SECONDS]` | Waits until a label or a value contains the text, 10 seconds if not given |
| `fill LABEL TEXT` | Sets a field, such as `Save As:` in a panel of macOS |
| `read` | Reads the words in the window from a picture, with their middles |
| `click-words WORDS [COUNT]` | Clicks the first place that shows the words. A count of 2 selects a word |
| `select WORDS WORDS` | Drags from the first words to the second. Select the card first. Otherwise the drag moves the canvas view |
| `click X Y [COUNT]` | Clicks a place. `shift` instead of the count holds Shift |
| `right-click X Y` | Clicks a place with the right button |
| `drag X Y X Y [shift]` | Drags |
| `scroll X Y DX DY` | Scrolls with two fingers that touch the trackpad, move and leave it. A negative DY shows what is further down. `ctrl` at the end holds Control |
| `wheel X Y LINES` | Turns the wheel of a mouse at a place. A negative number shows what is further down, or zooms out. `ctrl` at the end holds Control |
| `key KEYS` | Presses a key, such as `cmd-enter`, `shift-/` or `escape` |
| `type TEXT` | Types into what has the keyboard |
| `menu MENU ITEM` | Chooses an item of the menu bar |
| `copied COMMAND...` | Runs another command, prints what it copied and puts the person's clipboard back |
| `shot FILE` | Waits until the window has not changed for half a second, then saves a picture of it in the evidence folder. `now` at the end takes it at once, for a window that keeps moving |

Places are points from the top left corner of the content, below the title bar. Take them from `tree` or `read`, never from a pixel of a picture, which has twice as many.

Rules that every recipe follows:

- Prefer `press` and `key`. Use `click-words` for words in a document. Use places only for dragging and scrolling.
- After an action, `wait` for the text it leads to. Animations take up to a second.
- `press` clicks the middle of the element. Scroll an element into view first. A press on one that is scrolled out hits what is in front of it, and in a dialog that closes the dialog.
- Letters open the search while no field has the keyboard. Check `tree` for the field before `type`. A field in the canvas view needs a moment to open.

What the stand-in provider does depends on the question: `SLOW` writes for a minute, `FAIL` is refused with HTTP 500, `PICTURE` answers with a picture from the web, `ADD` puts a card and a connection on the canvas with a tool, `WEB` wants to read `example.com`, `COMPACT` suggests to bring the branch back into the card above it, `SERVER` uses the last tool of the MCP servers with arguments for DeepWiki, and everything else gets the title `Stand-in answer` at once.

`$V agent NAME` acts as an agent: it opens a document in the copy, answers each question on it and ends with the session.

Read [features/README.md](features/README.md) next. It has a file with recipes for each feature.

## Evidence

Everything goes to `build/verify/NAME/evidence`, which git ignores: pictures from `shot`, each request to the provider in `provider.jsonl`, and the agent's messages in `agent.jsonl`. Redirect the output of `tree` there too:

```sh
$V ui NAME tree > build/verify/NAME/evidence/after.txt
```

- Use the path of a person: buttons, keys and the menu bar. Do not write into the data folder to reach a state.
- Capture the action and the state before and after it, not only the last screen.
- Check the side effect too: the working copy in `build/verify/NAME/data/books/*.canvas`, the canvas file in `build/verify/NAME/files`, about a second after a change, the request in `provider.jsonl`, or the file from `Save As…`.
- For anything that is saved, run `quit`, then `launch NAME`, and look again.
- The provider and the agents are stand-ins. A pass says nothing about a real provider.

## Bugs

A bug is anything the app does that a person would not expect, also when it has nothing to do with the task.

1. Do the same steps again in a fresh copy. If the bug does not come back, report it as seen once.
2. Report every bug in the final answer, and in the text of the pull request if there is one. Say what the person does, what happens, what should happen, which file in the evidence folder shows it, and whether it is fixed. Name the cause only if the source shows it. If there are no bugs, say so.
3. If the bug is not fixed, add a line that starts with `Bug:` to `Gotchas` in the file of the feature. The change that fixes the bug removes the line.

Never describe a bug in the map as the right behavior, and never work around it without reporting it.

## Cleanup

```sh
$V stop NAME
```

It ends the processes that `launch` started, by their process ids, deletes the data and the keys this copy put in the Keychain, and keeps the evidence. Run it after a failed attempt too.

## Limits

- The terminal app needs Accessibility and Screen Recording in System Settings > Privacy & Security. The error says which one is missing.
- Never start `build/CommonplaceBench.app` directly or with `open`. Without the environment that `launch` sets, it uses the person's real documents.
- The window is never the active one. What happens when a field loses the keyboard does not happen, so finish with Enter. Items of the menu bar that act on the canvas view do nothing. Report both as not verified, and test the same action through its button or key.
- macOS does not pass a pinch or a moving pointer to a window in the background. Pinching, and what appears or changes under the pointer, cannot be driven. Report both as not verified.
- Links and `Get a key ↗` open the person's browser. Do not press them without permission.
- Speed is not measured here. That is `make bench`.
