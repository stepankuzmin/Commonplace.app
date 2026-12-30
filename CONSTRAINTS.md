# Constraints

Never lower a threshold or weaken a check to make a change pass. Only a person approves an exception or a looser limit.

The checks compare the work with `origin/main`. `scripts/check.mjs` runs them and reads the limits, the module links and the exceptions from this file.

| When | Command | What runs |
| --- | --- | --- |
| After an agent edits a file or runs a shell command | `make check-edit` | Basics, module links, secrets |
| Before an agent hands work back, within 90 seconds | `make check` | Also Clippy, all tests and coverage, and packages when `Cargo.lock` changed |
| Before each push | `make check-push` | The same as `make check`, plus secrets in the commits to push and approvals |
| On GitHub, after each push | `make check-ci` | Also packages, always |
| On GitHub, every night | `make check-strength` | Test strength of what changed on `main` since the last night that passed |

These rules are the same for every coding agent. Hooks start the first two commands: `.codex/hooks.json` for Codex and `.claude/settings.json` for Claude Code. They check the folder the agent works in, so in a worktree they never check the main folder. An agent without hooks runs them itself. Run `make hooks` once in a new clone to start the third before each push. GitHub does not block a merge, so look at its result before you merge. The tools come from Homebrew: `brew install gitleaks osv-scanner cargo-llvm-cov cargo-mutants`.

## Basics

- Never lose what a person has written. It is still there after they quit, close the window or open another book, and after a failure or a damaged file. Only the person throws it away, for example with Escape or Delete.
- All tests pass.
- No new lint suppressions, such as `#[allow(...)]`, and no new marks that hide code from a check.
- No stubs, such as `todo!()`, and no `TODO` or `FIXME` in the code.
- No newly ignored tests, and no file ends up with fewer tests or assertions.
- No secrets in the source or in the commits to push.
- No package with a known vulnerability of high or critical severity. A vulnerability without a score counts too. A notice that a package is unmaintained does not.

## Limits

| Measurement | Limit | Tool | Reason |
| --- | --- | --- | --- |
| Clippy warnings | at most 23 | `cargo clippy` | The number on 2026-12-28. |
| Coverage of the app | at least 82.0% | `cargo llvm-cov` | 82.5% on 2026-12-28, less half a point, because the result moves a little between runs. Test code does not count. |
| Coverage of changed lines | at least 80% | `cargo llvm-cov` | Forces a test, and leaves room for a line that is hard to test. |
| Test strength | at least 49% | `cargo mutants` | On 2026-12-28 the tests noticed 29 of 59 deliberate breaks spread over the whole app. Only changed lines are tried. |
| Breaks tried each night | at least 20 | `cargo mutants` | Each takes about 15 seconds. A change with fewer possible breaks tries them all. |

When a measurement improves, tighten its limit.

## Module links

What each module in `src` may use. Test code may use anything.

| Module | May use |
| --- | --- |
| ai | book |
| bench | canvas |
| book | nothing |
| canvas | ai, bench, book, composer, controls, drawing, ingest, mcp, menu_bar, motion, pdf, pictures, search, settings, settings_sheet, sideways, store, text, theme, trail, window |
| composer | book, controls, pictures, settings, text, theme |
| controls | motion, theme |
| drawing | text |
| icons | nothing |
| ingest | ai, book, pdf, store |
| mcp | ai, book, canvas, pdf, settings, store |
| menu_bar | canvas, window |
| motion | nothing |
| pdf | ai, book, settings, store |
| pictures | ai, book, pdf, store |
| search | book |
| settings | ai, book, store |
| settings_sheet | ai, book, canvas, controls, settings, store, theme |
| sideways | nothing |
| store | book |
| text | book |
| theme | text |
| trail | nothing |
| window | bench, book, canvas, ingest, settings, store, text, theme |

## Exceptions

A person approves each exception. It names one rule, one file, an owner and an end date at most 90 days away. Rules: `suppression`, `stub`, `skipped-test`, `removed-test`, `removed-assertion`, `module-link`, `package`. To push an approved exception or a looser limit, a person runs `CONSTRAINTS_APPROVED=1 git push`.

| ID | Rule | File | Reason | Owner | Ends |
| --- | --- | --- | --- | --- | --- |
| W1 | removed-test | src/hole/anchor.rs | Moved to src/book/anchor.rs | Stepan Kuzmin | 2027-01-31 |
| W2 | removed-test | src/hole/blocks.rs | Moved to src/book/blocks.rs | Stepan Kuzmin | 2027-01-31 |
| W3 | removed-test | src/hole/loads.rs | Moved to src/book/loads.rs | Stepan Kuzmin | 2027-01-31 |
| W4 | removed-test | src/hole/tests.rs | Moved to src/book/tests.rs, without the test for removed API key code | Stepan Kuzmin | 2027-01-31 |
| W5 | removed-test | src/canvas/library/rail.rs | Moved to src/canvas/library/recent.rs with the code it tests, because the list of books is gone | Stepan Kuzmin | 2027-01-31 |

## Performance

`make bench` measures these. No hook runs it, because it takes over the pointer and the keyboard focus.

- Zero dropped frames at 60 Hz during continuous pan, zoom, card drag and card scrolling. The budget is 16.67 ms per refresh.
- Zero dropped frames at 120 Hz is the optimization goal. The budget is 8.33 ms per refresh.
- Every input is visible within two refreshes.

Run each test five times on two books, 9 cards and 525 cards, with about 2.4 KB of Markdown per card. Use a release build.

| Measurement | Limit |
| --- | --- |
| Launch with the small book until it is visible and responds, median | 260 ms |
| Open the large book in the running app, median | 200 ms |
| Missed refreshes in each pan, zoom, drag and card-scroll run | 0 |
| Late time across all movement runs, worst | 0.1 ms per second of movement |
| Worst gap between visible motion updates | 1.1 refresh intervals |
| Input to visible result, worst across all movement runs | 2 refreshes, and 33 ms at 60 Hz |
| Longest main-thread block while an answer streams, median | 10 ms |
| Longest main-thread block during any other movement, median | 14 ms |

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
