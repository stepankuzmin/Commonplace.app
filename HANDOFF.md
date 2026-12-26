# MindMap performance handoff

Updated 26 December 2026. Project folder is `~/Developer/16.31`. The app is native Swift and AppKit.

## Goal and acceptance criteria

**Zero dropped frames during continuous motion, even on a real 120 Hz display.** The app must respond immediately to user actions. Prioritize how quickly the user sees the result of a scroll, pinch, drag, click or keystroke. Keep the native Mac interaction quality of Things and iA Writer. Stay with native macOS frameworks. The owner ruled out writing a custom Metal renderer.

**The goal is still open.** The last unlocked tests ran at 60 Hz. A 120 Hz input generator or an offscreen loop cannot prove 120 Hz presentation.

- At 120 Hz a refresh takes 8.33 ms. At 60 Hz it takes 16.67 ms. The app gets only part of that interval when input arrives late. Leave time for Core Animation and the compositor.
- Require zero missed refreshes in **every** measured run with continuous, visibly changing input. Report the worst run as well as the median. A median of zero can hide stutters. Verify the display really ran at the requested rate and independently confirm presentation before claiming success.
- Keep the two-refresh input-to-visible-response target. That is about 16.7 ms at 120 Hz and 33.3 ms at 60 Hz. The existing runner uses a fixed 33 ms p99 threshold. Report the actual distribution, including the worst input. Never trade responsiveness for smoothness by sleeping, buffering input, dropping deltas or reducing the refresh rate.
- Test both 9 and 525 cards, including continuous panning, direction reversals, Cmd-scroll zoom, pinch, dragging after hover, vertical card scrolling, Tab, typing and interaction during streaming and saving. Preserve sharp Markdown, native text selection and editing, keyboard focus, connector positions and file integrity. No blank cards or delayed first response.
- Vertical scrolling over a card body scrolls its contents. Any horizontal component, including diagonal motion, pans the canvas. Cmd-scroll zooms around the pointer.

## Start here

The strongest new lead is a reproducible **nine-card pan stall about 0.75 seconds into the one-second circle**. Investigate it separately from the many shorter gaps. The cause of either is unconfirmed.

1. Reproduce the small pan with an unlocked screen. Record the input send time, AppKit receipt, event deltas, movement, hover changes, card activation, layer commit and displayed image on a shared monotonic clock. Keep instrumentation light and buffer the trace in memory.
2. Vary the starting angle by a quarter turn, reverse the circle, then vary duration while keeping the path fixed. Repeat with the pointer over empty space and over a card. If the stall follows elapsed time, inspect timers and delayed work. If it follows position or direction, inspect hit testing, controls, card visibility and the synthetic scroll path. Compare a cold first pan with consecutive pans in the same process.
3. Independently trace shorter gaps. Determine whether two inputs were delivered together, the app missed the commit deadline, the compositor repeated an image, or capture missed a change. Check actual presentation timing alongside the recording. Compare the same gestures with capture disabled using an independent trace. Do not claim a scheduling cause from the capture alone.
4. Isolate one cause per experiment. Alternate baseline and candidate on the same display. Check first response, p99, worst gap, missed refreshes, final position and preview coverage. Keep changes only if the visible result improves. Finish with the full suite, real trackpad momentum and a physical 120 Hz run.

## Checkout and build

The three local commits on main at handoff are listed oldest first. Nothing was pushed in this optimization pass.

| Commit | What changed |
| --- | --- |
| `bb8da21` | Native background card previews, nearby views, pan buffer, sidebar and editing improvements |
| `fc1db75` | Update affected connector visibility without repositioning the background on every card update |
| `27b75b3` | Background autosave for existing files, preserving edits made during a write |

The working tree also contains an **uncommitted** change in `bench/run/Tests.swift`. The last benchmark used a 1.0 s zoom instead of 1.1 s to avoid counting time spent against the 25% minimum. Reproduce that duration when comparing runs. The handoff, skill directories and skills lock file were untracked. Preserve unrelated work. Check status and history before editing.

```sh
cd ~/Developer/16.31
git status --short
git log -4 --oneline
```

Build and verify the optimized app without changing file associations. Use the bundle in build, since another bundle exists at the project root.

```sh
CI=1 make
codesign --verify --strict build/MindMap.app
```

## Latest unlocked results

Mac mini M4, model Mac16,10, macOS 27.4 build 26D5036l. One 60 Hz display. Five runs of the full suite at the revision and working-tree settings above. Motion figures are the runner's estimates from changed images. Each cell gives the median and worst run.

| Motion | 9 cards, drops | 525 cards, drops | 9 cards, late ms/s | 525 cards, late ms/s |
| --- | --- | --- | --- | --- |
| Pan, 1 s | 9 / 13 | 2 / 3 | 136.2 / 180.4 | 32.7 / 50.7 |
| Zoom, 1 s | 6 / 11 | 4 / 7 | 103.8 / 181.8 | 66.5 / 114.9 |
| Drag, 0.8 s | 5 / 8 | 0 / 1 | 106.5 / 159.3 | 0 / 11.0 |

Input delay in milliseconds, measured to the first changed capture. Each cell gives median / p99 / worst across 100 inputs.

| Action | 9 cards | 525 cards |
| --- | --- | --- |
| Horizontal scroll | 16.7 / 29.9 / 30.5 | 19.1 / 35.0 / 37.8 |
| Tab | 16.9 / 30.1 / 30.6 | 17.9 / 31.8 / 33.3 |
| Typing | 21.8 / 35.9 / 38.4 | 22.7 / 35.5 / 39.7 |

Launch took 0.27 s against 0.25 s. Opening 525 cards took 0.13 s against 0.32 s. The median longest main-thread step during streaming was 1.1 ms on small and 8.3 ms on large, with worst runs of 1.3 and 8.9 ms. The old streaming threshold is 16.7 ms. The large result leaves little room at 120 Hz. The longest main-thread steps around Tab reached 45.9 and 31.4 ms. This metric includes settling after input.

## What the separate timing trace actually showed

A second five-run series recorded pan, zoom and drag in that order. Each run used both canvas sizes. This was a temporary instrumented runner. Its median estimated drops were 7 / 3 for pan, 6 / 4 for zoom and 8 / 0 for drag, small / large. Keep these separate from the full suite.

| Test | Gaps | Complete capture inside gap | Nearby step over 8.33 ms | Nearby step over 16.67 ms | Worst step during motion, ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| Small pan | 43 | 42 | 6 | 5 | 20.24 |
| Small zoom | 31 | 31 | 0 | 0 | 6.11 |
| Small drag | 28 | 28 | 0 | 0 | 7.18 |
| Large pan | 18 | 17 | 5 | 0 | 13.72 |
| Large zoom | 14 | 14 | 0 | 0 | 6.16 |
| Large drag | 1 | 0 | 0 | 0 | 7.20 |
| Total | 135 | 132 | 11 | 5 | |

In all 135 gaps the runner had attempted at least two inputs in the preceding time window. In 132 gaps ScreenCaptureKit supplied a complete sample without a retained new image. Three gaps had no intermediate sample. Only five gaps overlapped a busy interval with a step longer than one 60 Hz refresh. **These are gap counts.** A single long step can overlap two gaps and a gap can span multiple refreshes. The data cannot establish how many frames the physical display missed.

The small pan was especially consistent. The first step over 8.33 ms began at the following offsets from gesture start.

| Run | Start, ms | Step, ms | Nearby changed-image gaps, ms from start |
| --- | ---: | ---: | --- |
| 1 | 759.2 | 20.24 | 736–766 and 766–802 |
| 2 | 759.4 | 15.48 | 731–765 |
| 3 | 753.1 | 18.54 | 742–796 |
| 4 | 758.8 | 19.87 | 750–805 |
| 5 | 752.6 | 18.73 | 742–773 |

Four distinct steps exceeded 16.67 ms. The first overlapped two gaps. At 0.75 s the synthetic circle is also near a horizontal direction reversal. The runner replaces a rounded zero horizontal delta with 1 to keep the gesture on the canvas. Test that boundary explicitly. Most other gaps remain unexplained.

## Reproduce the measurements

Warn the owner before running on-screen tests. They move the pointer and take keyboard focus. The terminal needs Accessibility and Screen Recording access. Use an unlocked Mac, keep other windows off the test area and avoid concurrent workloads. The benchmark uses its own bundle identifier, temporary canvases and a local mock server. It takes about five minutes. Earlier system alerts about a deleted small.canvas covered the pointer. Those were dismissed. Check again if clicks fail. A run that loses focus to loginwindow is invalid.

Run the motion subset first.

```sh
make bench TESTS="pan zoom drag"
```

Finish with all tests. Tests in each launch share state. A previous bug only appeared when zoom preceded drag.

```sh
make bench
```

Check the displays. The maximum rate is only a capability. Record the actual refresh intervals during the run, especially on variable-refresh displays.

```sh
swift -e 'import AppKit; print(NSScreen.screens.map { $0.maximumFramesPerSecond })'
```

### How to recreate the diagnostic trace

The extra logging and offscreen experiments ran in temporary copies. They are absent from the repository. The following recipe gives the parameters needed to reproduce them without those files.

1. Copy the Swift files from `bench/run` into a temporary directory. In `Tests.smoothness`, record the monotonic start, each timestamp immediately before calling the input closure, the end, and the changed-frame timestamps. The input timestamps represent attempted sends. Instrument app receipt separately. Subtract the same start time everywhere.
2. In `Screen.stream`, log display time and status under the existing lock before filtering status and duplicate pixels. Convert display time with the same host clock conversion the runner uses. Read a locked copy. Record reasons for discarded samples, especially missing buffers and identical pixels.
3. Include the busy intervals reported by `App.busy()` whose start falls during motion. Each row from `bench/Hooks.swift` contains wake time, end time and longest step. Preserve raw series per run, size and gesture. Keep the original scorer unchanged for comparison.
4. For the historical 60 Hz diagnostic, take consecutive changed times a and b more than 25 ms apart, with b no later than the final attempted input. Count sends strictly between a minus 17 ms and b minus 17 ms. Look for raw samples strictly between a plus 3 ms and b minus 3 ms. Count a gap once per threshold if a busy interval overlaps the period from a minus 17 ms to b and its longest step exceeds that threshold. This is a correlation window, not precise attribution. Use measured periods for new 120 Hz analysis.
5. Compile the temporary runner from its directory. Build the benchmark bundle first using the project Makefile. Run the temporary executable against that bundle.

```sh
swiftc -swift-version 6 -target arm64-apple-macos15.0 -O *.swift -o run
```

```sh
./run ~/Developer/16.31/build/bench/MindMap.app pan zoom drag
```

### Measurement limits to fix

- `bench/run/Tests.swift` schedules 120 synthetic inputs per second. It computes expected intervals from the main screen's maximum refresh rate. At 60 Hz, two input attempts per refresh are normal. Actual receipt, coalescing, gesture phases and momentum are unknown. At 120 Hz, sender jitter alone can leave a refresh without any input. Log it.
- `Screen.swift` captures the window at 1024 by 732, ignores the cursor, skips incomplete samples and removes identical pixel buffers. A changed image could be a caret, hover effect or scrollbar. Measure motion in a stable region and track distance as well as time. Check for catch-up jumps after a repeated image.
- The scorer counts a gap above 1.5 expected intervals, rounding excess time into estimated lost frames. It can miss initial and trailing stalls when at least one change occurs during motion. A single change 900 ms into a one-second movement can score zero if there is no other sample. Record first response, last input to final position, and interruptions throughout. Separate a stopped gesture from a missed update.
- The long-step summary can include settling and autosave. The diagnostic table instead uses busy intervals beginning during motion. Neither identifies a render-server deadline. Do not equate time spent inside a handler or returning from a commit with time presented.
- The last environment had Command Line Tools only. Xcode Instruments and xctrace were unavailable. Recheck before profiling. If available, use Time Profiler and animation hitch traces with signposts for event receipt, view changes and transaction commits. Correlate with independent display timing. Otherwise use sample, vmmap, run-loop observers and monotonic phase timestamps. Sampling itself slowed these runs. Collect clean timing separately.

```sh
xcrun xctrace list templates
```

For a separate diagnostic run, substitute the benchmark app's PID.

```sh
sample <pid> 20 1 -file /tmp/mindmap-stacks.txt
```

```sh
vmmap -summary <pid>
```

## Where the app spends time

- `main.swift` owns Board, pan, zoom, focus, visibility, navigation, file handling and the 400 ms autosave delay. Board.moved snaps to backing pixels, drops unused hover controls unless a mouse button is down, follows the backdrop and updates nearby cards. During pan it preloads a quarter viewport beyond the visible area and keeps attached cards out to three quarters. At rest both margins return to half a viewport. After 100 ms of inactivity it sharpens pictures and dots and checks hover.
- `Card.swift` keeps a layer-backed view per nearby card. Card.use creates AppKit text and buttons after 40 ms of pointer rest or on direct interaction. Preserve the pressed view through a drag. A previous version discarded it and lost the drag. Reader prevents unwanted read-only scrolling to the insertion point. Editing skips a hidden preview and redundant layout. Text changes and dragging still schedule saves.
- `Picture.swift` shares CardLayout between previews and live controls. CardDrawing draws into IOSurface in the background. `Markdown.swift` formats the content. Verify stale results cannot overwrite current text during fast edits, zoom and streaming. Take care with attributed text and mutable table attributes if considering reuse across threads.
- `Backdrop.swift` moves the dot grid and connector layers. A changed card reshapes its connected edges and updates their visibility. It still scans the link list to locate them. Full movement checks the viewport against all curves. `Library.swift` uses NSTableView, updates the edited sidebar title in place and reuses formatted content in reading mode.
- Existing-file autosave takes a copy-on-write JSON snapshot, encodes it, checks the original on disk and writes atomically on a background queue. Explicit saves, opening another file and closing can wait for an in-flight write. First draft creation still uses synchronous saving. Preserve edits made during saves and the external-change check. The snapshot assumes JSON values remain immutable or are replaced. Revisit that assumption before adding mutable references.

## What worked and what failed

The following are controlled experiments or earlier observations, not promises of visible speed on different hardware.

| Experiment | Observation and decision |
| --- | --- |
| Early rendering redesign | Earlier measurements on 525 cards reported open time falling from 2.93 to 0.13 s, pan drops from 51 to 3, zoom from 42 to 0 and drag from 29 to 0. Those zeros did not consistently repeat. Keep the AppKit architecture. |
| Background previews and dots | Earlier profiling attributed 36% of zoom work to copying CGImage previews, about 15 ms to grid redraws and 60% of a zoom commit to one hovered card's icons in separate tests. IOSurface, background dots and removing idle controls addressed those costs. |
| Sidebar | With 525 cards, a synthetic title-change and layout test fell from 10.55 to 0.20 ms. With 9 cards it fell from 5.33 to 0.13 ms. This isolates sidebar work. Typing latency remains higher. |
| Link refresh | On 504 links, updating nearby passage connectors fell from 3.52 to 1.06 ms median. Single linked-card movement fell from 0.031 to 0.016 ms. Geometry checks covered movement, connecting, fitting and panning. |
| Autosave | Moving encoding alone left disk work on the main thread. In ten synthetic saves of 525 cards, the longest directly timed main-thread callback fell from 18.33 to 1.10 ms with background writes. Run-loop intervals were noisier. Total file write latency was not measured by that figure. |
| Fixed view membership | With 525 cards, freezing the attached set reduced pan p99 from 4.09 to 1.07 ms. Zoom fell from 4.85 to 4.48 ms while its median rose. This diagnostic can omit newly visible cards. Never ship it. |
| Smaller preload area | Memory snapshots fell from 120.2 to 93.5 MB. Motion did not improve consistently. Rejected. |
| Three offscreen changes per event | Helped some pan times but left 30 blank preview observations in 13,694 visible checks during diagonal travel. Rejected. |
| Separate preload and retention margins | Kept. In two comparisons, circular pan p99 fell from 4.38 and 4.03 to 3.14 and 3.02 ms. Median rose from about 0.24 to 0.53–0.58 ms. Diagonal p99 fell from 4.27 and 4.55 to 3.40 and 3.57 ms. No blanks in 44,190 card checks. These are offscreen observations, not distinct displayed frames. |
| Skipping scans | One early version cut tiny pan calculations from 0.122 to 0.028 ms but the visible benchmark worsened. Reverting did not fully restore prior results. A later cache increased the worst diagonal step to 7.16 ms. Rejected. |
| Deliberate sleeps and display-link scheduling | Earlier tests found sleeps changed drop counts in both directions. Applying motion immediately in a display-link callback added about 13 ms of latency without eliminating drops. Applying it 30% into the frame raised latency from 21 to 47 ms. Do not repeat unchanged or add sleeps to win a benchmark. |
| Layer experiments | A single transaction and individually removing links, shadows, borders or pictures did not isolate the remaining drops. Keep shadow paths off translucent groups. |

## Continuing while locked

Build optimized copies outside the checkout. Use the existing synthetic Canvas generator and isolated settings, never the owner's open file. Replace the temporary copy's startup from mapWindow.center() onward with a test loop. Use a fresh temporary working directory for fixtures. Allow initial background drawing to settle.

- Run five 120-step repetitions per gesture. Use the circle and zoom formulas in Tests.swift. For diagonal travel use 26 horizontal and minus 17 vertical per step for 60 steps and reverse both for 60. Allow the run loop to service background completions between steps. Compare baseline and candidate in alternating order. Time movement, layout/display and explicit transaction flush separately. Keep forced flushes out of production.
- In the initial offscreen trial, 3,599 of 3,600 measured updates fit 8.33 ms. One simulated drag took 11.68 ms. It moved the card and updated links directly. This omits real input delivery and physical display. In one 525-card run, the slowest twelve zoom steps averaged 2.04 ms in movement, 0.45 ms in layout/display and 3.04 ms in commit.
- Count every intersecting nonhidden card and require its view to be attached and preview present when controls are absent. Repeat with reversals, different zoom levels and resize. Check final card positions, selection, text offsets, Markdown and connector endpoints.
- For save races inject a delay only into a temporary writer. Wait for save state instead of relying on fixed sleeps. Edit during the write, explicitly save, open a second file, change the file externally, and recover to a separate file. Verify actual JSON contents. All five scenarios passed three optimized runs and a Thread Sanitizer run. Temporary tests are not part of make bench.

## Remaining behavior checks

Earlier simulated tests covered selection, editing, undo, notes, linking, dragging, expanding, scrolling and streaming. Real trackpad gestures, VoiceOver, automatic tidying, resizing, very long documents, sustained memory pressure, and clicking Stop during streaming still need dedicated validation. Earlier preview comparisons found one-pixel shifts around 97% zoom. Undo history belongs to live controls and can disappear when they are removed. A streaming preview cannot be selected until the answer finishes.

Report the hardware and observed refresh rate, revision and any working-tree differences, raw per-run counts, latency distribution, failures and remaining uncertainties. A successful build, a faster offscreen loop and a median of zero are each insufficient to close the 120 Hz goal.
