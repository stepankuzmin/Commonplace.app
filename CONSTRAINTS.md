# MindMap constraints

Recorded 2026-12-27. These requirements govern future changes. A benchmark result describes one run and cannot relax a requirement.

## Native Mac experience

- Build the infinite canvas as a native Swift macOS app with AppKit and SwiftUI. No Electron wrapper or custom Metal renderer. A timing marker in a benchmark may use Metal.
- Follow Apple’s Human Interface Guidelines. Aim for the responsiveness and polish of Things and iA Writer, with Rabbithole as the reference for exploring connected answers. Keep ordinary actions inline or in nonmodal controls.
- Preserve native text selection, editing, undo, keyboard navigation and shortcuts. Support creating, connecting, moving and editing cards, navigating branches, reading and fitting the canvas from the keyboard where supported.
- Render Markdown in reading mode. Keep headings, lists, emphasis, links, code and tables readable. Preserve the editable source.
- Hovering or pressing a card button must leave icon geometry and text size, position and wrapping unchanged. Show press feedback without moving nearby content. Keep controls usable at fractional zoom.
- Minus collapses a card to its header. Plus restores its original dimensions. Right-click either to toggle the branch. Preserve collapse across save and reopen. Expand opens a document with follow-up questions and a Branches sidebar. Returning restores the canvas viewport. Neither action changes stored card dimensions.

## Gestures

- A gesture that starts over the text of the selected card scrolls that card, whatever its direction. Every other gesture pans the canvas, including one over a card that is not selected or whose text fits. The start of the gesture decides, and the choice holds through the gesture and its momentum.
- Command-scroll and pinch zoom around the pointer. Keep mouse dragging available for panning.
- Persist Trackpad pan speed in Settings under Canvas. Support 50% to 300% in 10% steps, with 100% as the original speed. Apply it to two-finger panning and momentum only. Leave card scrolling, wheel speed, dragging and zoom unchanged.

## Documents and providers

- Open, edit and save Obsidian-compatible JSON Canvas files locally. Autosave, reopen the last canvas, preserve unrelated fields and avoid overwriting conflicting external changes.
- Keep a small command-line interface for asking questions and appending answers to a canvas. Exclude .rabbithole export.
- Support asking about a card or a selected passage, configurable quick questions, linked follow-up cards, cancellation and navigation back to the source. Keep the canvas interactive while answers arrive.
- Support Claude Code and Codex through the user’s local subscription sign-ins. Configure OpenRouter in native Settings with deepseek/deepseek-v4-flash as the default model. Accept the key there and use Keychain for remembered credentials. Never embed credentials in source, fixtures, logs or documentation.

## Responsiveness

Require zero dropped frames at 60 Hz. Keep zero dropped frames at 120 Hz as the optimization goal. During continuous pan, zoom, drag and card scrolling, budget 16.67 ms per refresh at 60 Hz and 8.33 ms at 120 Hz. Aim for visible input response within two refreshes. Compare against an Electron implementation on identical hardware and workloads before claiming an advantage.

Verify actual moving content on a physical display running at the claimed rate. Record the display rate, workload, worst gaps and input latency. A smooth timing marker, a changed model position or a fast simulated update alone cannot establish that the screen showed each frame. Distinguish zero net input from a missed update. Report unverified rates explicitly.

## Checks

Run from the repository root on macOS. The visual tests and benchmarks need a graphical session. The benchmark moves the pointer and takes focus.

| Check | When | Required evidence |
| --- | --- | --- |
| `CI=1 make` | After code changes | Swift 6 release build succeeds. |
| `make test` | Before handing back interaction changes | All card checks pass. Exercise collapse, reopen, branch toggling, reader navigation, unchanged legacy dimensions, hover and press at 82%, 83.6% and 100% zoom. |
| `make bench` | Before and after performance changes | Compare five runs on 9 and 525 cards. Inspect every MISS even when the command exits successfully. |

The benchmark reports the following diagnostic thresholds. They do not prove the display goal or automatically block a release.

| Measurement | Threshold |
| --- | --- |
| Median launch / open | 250 ms / 320 ms |
| Worst gap between observed motion updates | 1.5 refresh intervals |
| Marker misses in each run | 0 |
| 99th percentile marker delay | 2 refreshes |
| 99th percentile input delay | 33 ms |
| Median longest main-thread block during streaming | 16.7 ms |

## Protect the checks

- Reproduce a reported bug with a real interaction. Run the same regression check before and after the fix. Show the failure and the passing result.
- Profile before optimizing. Keep changes with repeatable benefits and verify interaction, visual fidelity and persistence. Remove unsuccessful experiments.
- Prefer existing mechanisms and the smallest complete fix. No new suppressions, unfinished stubs, silent failures or weakened assertions. Explain any skipped or removed test in the commit message.
- Never lower a threshold or weaken this contract to make a change pass. Report remaining failures and what prevented verification.
