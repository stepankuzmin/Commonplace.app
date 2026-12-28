# MindMap performance handoff

Updated 27 December 2026. Project folder is `~/Developer/16.61/MindMap.app`. The app is native Swift and AppKit.

## Goal and status

The original goal was **zero dropped frames during continuous motion, even on a real 120 Hz display**, with every input visible within two refreshes. The app must stay on native macOS frameworks. The owner ruled out a custom Metal renderer. Keep the native Mac interaction quality of Things and iA Writer.

The owner then narrowed the goal: **zero dropped frames at 60 Hz. Some dropped frames at 120 Hz are acceptable.**

- **60 Hz: met.** In the last full suite every pan, zoom, drag and card-scroll run missed zero refreshes, on 9 and 525 cards. Every scroll, Tab and keystroke appeared exactly two refreshes after the app received it.
- **120 Hz: not reached and not verifiable on this Mac.** The section "Why the 120 Hz goal cannot be reached" explains both parts.

All changes from this pass are **uncommitted** on top of `c1d920f`. The section "Changes in the working tree" lists them.

## Why the 120 Hz goal cannot be reached

There are two separate reasons. The first stops anyone from proving 120 Hz on this Mac. The second predicts that some 120 Hz refreshes will be missed even on a real 120 Hz display, as long as the native-only rule holds.

### 1. This Mac cannot show or measure 120 Hz

- The only physical display is a 60 Hz Studio Display. `NSScreen.maximumFramesPerSecond` reports 60.
- A virtual display made with CoreGraphics' private `CGVirtualDisplay` class accepts a 120 Hz mode and reports 120 Hz. A display link on it still fired every 16.67 ms, which is 60 Hz. Input reached the app every 16.6 ms. Every Metal present on it reported a presentation time of 0. It cannot stand in for a real panel. The virtual display was removed.
- An offscreen loop or a 120 Hz input generator measures handler time, not presentation. It cannot prove that the display showed a new image every 8.33 ms.

Proof needs a real 120 Hz panel, such as a MacBook Pro ProMotion display or an external 120 Hz monitor, and a full `make bench` run on it.

### 2. Some AppKit work takes longer than one 120 Hz refresh

At 120 Hz one refresh is 8.33 ms. macOS shows a response two refreshes after the app receives an input, so the app gets less than one refresh to handle the event and commit. Core Animation and the window server need part of that time too.

The steady part of each motion fits. These moments do not:

| Moment | Measured main-thread cost | Why it stays on the main thread |
| --- | ---: | --- |
| A card's live text and buttons appear (`Card.use()` creates `CardControls`: an NSScrollView with a TextKit 1 NSTextView) | 12.2–12.5 ms median, offscreen loop that creates and commits controls | AppKit views must be created, laid out and drawn on the main thread |
| Leaving edit mode | 13.3 ms | Same: NSTextView teardown and the preview swap |
| Entering edit mode | about 20 ms, measured before the last fixes and not remeasured | Same |
| Streaming an answer on the 525-card canvas | longest block 7.8 ms median, 8.3 ms worst | Leaves no room inside 8.33 ms for the commit |

When does that hit continuous motion? `Card.scrollWheel` in `Card.swift` calls `use()` inside the scroll event when the pointer starts a vertical scroll over a card's text before the 40 ms rest timer in `main.swift` has created its controls. On a 120 Hz display that first scroll event costs at least 12 ms, so it misses at least one refresh. Clicks into a card and Tab navigation have the same cost, but they are single inputs, not continuous motion.

Already tried and rejected, so the cost stays:

- Drawing the controls asynchronously made creation slower: 20.5 ms median against 15.7 ms.
- Reusing a pool of controls left `use()` at about 9 ms, still over 8.33 ms.
- TextKit 2 made no difference to card scrolling.
- Lazy non-contiguous layout, `prepareContent`, an opaque scroll view, a dedicated or 8-bit editor layer and responsive-scrolling compatibility gave no gain.
- Replacing the four NSButtons in the header with drawn views cut creation from 14.5–14.9 to 12.2–12.5 ms. That change is kept. NSButton's SF Symbol rasterization was most of the drawing cost.

The one remaining way around it breaks a constraint. The card would scroll its background-drawn picture and create the NSTextView later, when the pointer rests. That loses AppKit's scroll bar, rubber-band bounce and live text selection during that scroll. The owner required native interaction quality, so this was not built.

### What probably fits 120 Hz, unverified

These are measured at 60 Hz or offscreen. They are not proof of 120 Hz presentation.

- A pan step takes 0.43 ms with 9 cards and 0.88 ms with 525 cards offscreen. On screen without the probe, motion steps run about 0.7–2 ms.
- Card text scrolling uses 3.8 ms of main-thread CPU per refresh, measured with `CLOCK_THREAD_CPUTIME_ID`.
- After this pass a keystroke's commit takes about 2.1 ms. The first keystroke's handling takes 3.3–4.0 ms.

### The benchmark needs changes before a 120 Hz run means anything

- The probe in `bench/Presented.swift` adds about 2.3 ms per main-thread step. That is 28% of a 120 Hz refresh, so a 120 Hz run with it is pessimistic. Its synchronous Metal commit occasionally waits up to 19 ms.
- `Tests.smoothness` in `bench/run/Tests.swift` always sends 120 inputs per second. On a 120 Hz display that is one per refresh, and sender jitter leaves some refreshes without input. The scorer counts only refreshes that had input due, so those refreshes go untested. Send at twice the refresh rate.
- The "input delay, ms" rows still come from ScreenCaptureKit and still show MISS at times. The section "How presentation is measured" explains why those numbers are unreliable.

## Changes in the working tree

All uncommitted.

### App changes, as the user sees them

1. **A pan no longer stalls when it passes over a card.** A trackpad or wheel pan that reversed horizontally produced one merged event with no horizontal movement. The app routed that event to the card's text scrolling, created the card's controls for 10–27 ms and stopped the pan. The board now latches a pan gesture. Every event of the same gesture keeps panning. For trackpads that means until the next began phase. For a mouse wheel it means until 0.1 s without input (`Board.stillAfter`). Code: `Board.continuesPan` and `panGesture` in `main.swift`, routing in `Card.scrollWheel` and `CardScroll.scrollWheel`.
2. **Typing is lighter.** The card title is now a drawn `TitleLabel` view, not an NSTextField. It no longer re-lays out the header on each keystroke. Commit per key fell from 2.96 to 2.12 ms.
3. **The first keystroke after launch is faster.** The app creates `NSSpellChecker.shared` one second after launch. First-key handling fell from 12–16 ms to 3.3–4.0 ms.
4. **The window's edited mark appears one run-loop turn after the first edit.** `Files.changed()` sets `isDocumentEdited` from a zero-delay timer, so the keystroke's own commit goes first. The first keystroke's commit fell from about 6 ms to 3.1–4.7 ms.
5. **Leaving edit mode is faster.** While editing, the card formats its Markdown preview in the background (`formatDraft`). Leaving edit mode reuses it when the text and size still match. Leaving fell from 18.9 to 13.3 ms.
6. **Card header buttons are drawn views.** Port, edit, ask and expand are now `CardButton`, drawn with the same code as the card picture (`CardDrawing.drawSymbol` in `Picture.swift`). Controls appear in 12.2–12.5 ms instead of 14.5–14.9 ms. A pressed or disabled button now shows its icon at 40% opacity instead of AppKit's highlight. Click, tooltip and accessibility press were checked in an offscreen harness. Real VoiceOver was not tested.

### Benchmark changes

- `bench/Presented.swift` (new, benchmark build only) adds the real-presentation probe. `bench/Hooks.swift` installs it. The `Makefile` compiles `bench/*.swift` into the benchmark build.
- `bench/run/App.swift` reads the probe log.
- `bench/run/Tests.swift` adds the scorer and a new test called "read". It warps the pointer 150 pt below the canvas centre, waits 300 ms, then scrolls a card's text for 0.5 s each way.
- `bench/run/main.swift` drops the "dropped frames" and "late frames" rows. It adds "missed refreshes", target 0, judged on the worst run. It adds "shown after, refreshes", target 2, judged at p99.

## Latest full suite

Mac mini M4 (Mac16,10), macOS 27.4 build 26D5036l, one 60 Hz Studio Display. Five runs per test. The last column is the longest main-thread step the busy log saw in any run. That figure includes settling after input and overstates real work. See "How presentation is measured".

| Test | Canvas | Measure | Median | Worst | Target | Longest step, ms |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| launch | small | ready, s | 0.25 | 0.26 | 0.25 | 36.8 |
| open | large | ready, s | 0.13 | 0.13 | 0.32 | 39.8 |
| pan | small / large | missed refreshes | 0 / 0 | 0 / 0 | 0 | 11.8 / 10.3 |
| zoom | small / large | missed refreshes | 0 / 0 | 0 / 0 | 0 | 11.1 / 13.9 |
| drag | small / large | missed refreshes | 0 / 0 | 0 / 0 | 0 | 21.4 / 17.4 |
| read | small / large | missed refreshes | 0 / 0 | 0 / 0 | 0 | 15.7 / 17.3 |
| pan, scroll, zoom, drag, read, tab, type | both | shown after, refreshes | 2 | 2 | 2 | |
| stream | small / large | longest block, ms | 3.1 / 7.8 | 5.4 / 8.3 | 16.7 | |

Other checks that passed:

- Panning while an answer streams in, 10 runs, and panning while an autosave runs, 10 runs, missed zero refreshes. These used a temporary runner that is not in the repository.
- About 80 extra pan, zoom and drag runs in suite order missed zero refreshes.
- `CI=1 make` built the app, and `codesign --verify --strict build/MindMap.app` passed.

Not tested: any 120 Hz display, real trackpad momentum, real pinch, a first scroll over a card without the 40 ms rest, and real VoiceOver.

## How presentation is measured

### ScreenCaptureKit is not a frame clock

The older runner counted gaps between changed ScreenCaptureKit (SCK) frames. A trivial control app that moves one layer per event showed the same false gaps. SCK display times ran about 26 ms ahead of real presentation and were 11–22 ms apart at 60 Hz. Gaps in a recording do not mean the display missed a refresh. The earlier SCK-based tables and gap counts are no longer evidence.

### The probe

`bench/Presented.swift` puts a 1×1 `CAMetalLayer` with `presentsWithTransaction = true` in the window. For every scroll, mouse-down, drag, magnify and key event it presents a drawable inside that event's Core Animation transaction. The drawable's presented handler reports when the transaction reached the display. The log lines are:

- `event ID RECEIVED SENT TYPE`
- `shown ID TIME`, where TIME is 0 if a later present replaced this one

Known quirks:

- After a pause, the first one to three presents report 0 or impossibly early times. The scorer drops leading events whose delay is below the median minus half a refresh.
- The probe costs about 2.3 ms per main-thread step and sometimes waits up to 19 ms.

### The scorer

The median delay from receipt to presentation sets the on-time delay. Each received event makes the refresh at receipt plus that delay due. A missed refresh is a due refresh with no presentation. "Shown after, refreshes" is each event's delay divided by the refresh interval, rounded.

### What macOS itself does

Synthetic scroll events reach the app coalesced to one per refresh, at a fixed phase. Receipt to display is exactly two refreshes (32.7 ms at 60 Hz), even for the trivial control app. Two refreshes is therefore the floor, not a slack target.

### The busy log overstates

The run-loop busy log in `bench/Hooks.swift` reported 8.45–8.6 ms steps during card scrolling. The main thread used only 3.8 ms of CPU per refresh. Use thread CPU time or a profile before you blame a long step on app code.

## Checkout and build

```sh
cd ~/Developer/16.61/MindMap.app
git status --short
git log -3 --oneline
```

Build and verify without changing file associations. Use the bundle in `build`, since another bundle exists at the project root.

```sh
CI=1 make
codesign --verify --strict build/MindMap.app
```

## Reproduce the measurements

Warn the owner first. The tests move the pointer and take keyboard focus for about 6 minutes. The terminal needs Accessibility and Screen Recording access. Use an unlocked Mac and keep other windows off the test area. The benchmark uses its own bundle identifier, temporary canvases and a local mock server.

```sh
make bench TESTS="pan zoom drag read"
```

```sh
make bench
```

On a 120 Hz display, first make the two benchmark changes from "The benchmark needs changes before a 120 Hz run means anything". Then confirm the rate the panel actually runs at. The maximum rate is only a capability.

```sh
swift -e 'import AppKit; print(NSScreen.screens.map { $0.maximumFramesPerSecond })'
```

## Where the app spends time

- `main.swift` owns Board, pan, zoom, focus, visibility, navigation, file handling and the 400 ms autosave delay. `Board.moved` snaps to backing pixels, drops unused hover controls unless a mouse button is down, moves the backdrop and updates nearby cards. During a pan it preloads a quarter viewport beyond the visible area and keeps attached cards out to three quarters. At rest both margins return to half a viewport. After `Board.stillAfter` (0.1 s) without input it sharpens pictures and dots and checks hover. After 40 ms of pointer rest over a card it creates that card's controls.
- `Card.swift` keeps a layer-backed view per nearby card, showing an IOSurface picture drawn in the background. `Card.use()` creates the live AppKit text and buttons. Keep the pressed view through a drag. An earlier version discarded it and lost the drag. `Reader` prevents unwanted read-only scrolling to the insertion point.
- `Picture.swift` shares CardLayout between previews and live controls. CardDrawing draws into IOSurface in the background and now also draws the title and header buttons of live controls. `Markdown.swift` formats the content.
- `Backdrop.swift` moves the dot grid and connector layers. `Library.swift` is the sidebar.
- Autosave of an existing file takes a copy-on-write JSON snapshot, encodes it and writes atomically on a background queue. Explicit saves, opening another file and closing wait for a write in flight.

## Earlier experiments

These came before this pass and are kept for context. They are offscreen or SCK-based observations, not presentation measurements.

| Experiment | Observation and decision |
| --- | --- |
| Early rendering redesign | Opening 525 cards fell from 2.93 to 0.13 s. Keep the AppKit architecture. |
| Background previews and dots | IOSurface previews, background dots and removing idle controls addressed copying CGImage previews and grid redraws. Kept. |
| Sidebar | A title-change and layout test fell from 10.55 to 0.20 ms on 525 cards. Kept. |
| Link refresh | Updating nearby connectors on 504 links fell from 3.52 to 1.06 ms median. Kept. |
| Autosave | The longest main-thread callback in ten saves of 525 cards fell from 18.33 to 1.10 ms with background writes. Kept. |
| Fixed view membership | Can omit newly visible cards. Never ship it. |
| Smaller preload area, three offscreen changes per event, skipping scans | No consistent gain, or blank previews. Rejected. |
| Sleeps and display-link scheduling | Applying motion in a display-link callback added about 13 ms of latency without removing drops. Do not add sleeps to win a benchmark. |

## Remaining behavior checks

Real trackpad gestures with momentum and pinch, VoiceOver on the new drawn buttons and title, automatic tidying, resizing, very long documents, memory pressure and clicking Stop during streaming still need manual validation. Undo history belongs to live controls and can disappear when they are removed. A streaming preview cannot be selected until the answer finishes.
