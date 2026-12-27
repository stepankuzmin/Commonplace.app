# Performance constraints

Never lower a threshold or weaken a check to make a change pass.

- Zero dropped frames at 60 Hz during continuous pan, zoom, card drag and card scrolling. The budget is 16.67 ms per refresh.
- Zero dropped frames at 120 Hz is the optimization goal. The budget is 8.33 ms per refresh.
- Every input is visible within two refreshes.

Run each test five times on two canvases, 9 cards and 525 cards, with about 2.4 KB of Markdown per card. Use a release build.

| Measurement | Limit |
| --- | --- |
| Launch with the small canvas until it is visible and responds, median | 250 ms |
| Open the large canvas in the running app, median | 320 ms |
| Missed refreshes in each pan, zoom, drag and card-scroll run | 0 |
| Late time during pan, zoom and drag, median | 5 ms per second of movement |
| Worst gap between visible motion updates | 1.5 refresh intervals |
| Input to visible result, 99th percentile | 2 refreshes, and 33 ms at 60 Hz |
| Longest main-thread block while an answer streams, median | 16.7 ms |

Also pan while an answer streams and while an autosave runs. Both must miss zero refreshes.

How to measure:

- Send real scroll, drag, pinch and key events to the running app, and record when the display showed the result.
- GPUI frame callbacks, a changed model position or a fast offscreen loop do not prove that a frame reached the screen. ScreenCaptureKit timestamps are not reliable for this either: on this Mac they showed false gaps for a trivial one-layer app.
- Metal's `addPresentedHandler` on the drawable reports the real presentation time. Check whether GPUI exposes it. If not, find the smallest way to reach it, and measure what the probe itself costs.
- On this Mac, two refreshes from input to display is the floor even for that one-layer app.
- Separate "no input was due" from "a refresh was missed".
- Record the display rate, the workload, the worst gaps and the input delay. This Mac has one 60 Hz display, so report 120 Hz as unverified.
- Profile before you optimize. Keep only changes with a repeatable gain.
- Do not claim it is faster than the original until you compare both on this Mac with the same workload, with the original running in Electron.
