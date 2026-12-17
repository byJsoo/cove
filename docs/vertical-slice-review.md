# Cove vertical-slice evidence review

**Status date:** 2026-12-17  
**Review decision:** **adapt**  
**Evidence platform:** Linux x64, WebKitGTK 2.54.3, Tauri 2.13.0, Pond/Electron 44.4.0 reference, synthetic Libraries only

This is the end-of-cycle review for the Cove Tauri/Rust data-plane evaluation. It consolidates the oracle, renderer, benchmark, and query-latency evidence collected by the control-plane branch. It is not a product-parity claim.

## Decision

**Adapt, do not unconditionally continue the current port shape.**

The direction is technically credible: the unchanged upstream renderer can run in a Tauri shell, and the implemented Rust read/query plane can match Electron's renderer-boundary responses on the captured matrices. That removes the simplest “Rust cannot represent the data plane” objection.

The performance case is negative for the Linux WebKitGTK shell. The complete Tauri/WebKit process tree is smaller at idle and often smaller while rendering the same upstream UI, but controlled large-library browsing has similar or higher total CPU and much worse frame pacing. Warm query latency is only in the same order of magnitude as Electron. Because the shell reuses the same large renderer, the webview process dominates memory; replacing Electron's main process with Rust is not by itself a product-memory solution.

The right next move is therefore scoped adaptation rather than either of the extremes:

- do **not** start a product migration, shell replacement, or write-capable port on the strength of this evidence;
- do **not** discard the Rust data-plane work, because the oracle result is real and useful;
- adapt the evaluation toward measurement fidelity, renderer/webview cost isolation, and a possible hybrid architecture before more product surface is ported.

## Evidence summary

| Area | Result | Interpretation |
| --- | --- | --- |
| Upstream renderer boot | Passed for the measured Linux x64 image grid/details path | The unchanged upstream UI can run in the shell; this is not replacement UI evidence. |
| Base oracle matrix | 73/73 normalized matches, 0 normalized differences | Scoped renderer-boundary response parity on the six-Save fixture. |
| Rich oracle matrix | 92/92 normalized matches, 0 normalized differences | Scoped parity across structured filters, nonempty queue/tag/folder/view data, notes, split-post fixture rows, settings/recent-Library/file-path reads, errors, and non-null raw payload preservation. |
| Structured filters | Implemented for all 40 upstream field IDs and their comparator sets | Correctness coverage is much stronger; the rich oracle exercises a representative structured-filter matrix, not every field/comparator combination. Keyword/FTS, manual/random ordering, pins, extension keyword scope, and non-`savedAt` sorts remain absent. |
| Idle process tree | Lower memory and much lower CPU than Electron | Promising, but the shell omits background/product subsystems, so this cannot be treated as equivalent-product savings. |
| Browsing process tree | Modestly lower memory, similar/higher CPU, much worse frame pacing | Not a performance win; corrected input and Linux XTest controls substantially weaken the earlier input-method caveat. |
| Media previews | Mixed memory/CPU | No decisive win. |
| Warm query latency | Same order of magnitude as Electron | No evidence of a meaningful user-visible Rust query-plane speedup at 100/5,000 Saves. |
| Window-closed idle | Unsupported | The shell exits on last-window close and has no tray/resident mode. |
| Tri-platform behavior | Unknown | All runtime evidence here is Linux x64 WebKitGTK. |

## Oracle correctness evidence

The oracle harness and matrices are documented in [`oracle-response-diff.md`](oracle-response-diff.md). Captures run through the real `window.pond.query` renderer boundary on both sides; Cove's non-renderer Rust-only capture is diagnostic, not the primary evidence.

### Base six-Save matrix

- 73 scenarios;
- 55 exact matches and 18 exact differences;
- **73/73 normalized matches and 0 normalized differences**;
- every exact-only difference is the declared volatile `output.revision` field.

### Rich frozen-fixture matrix

- 92 scenarios;
- 60 exact matches and 32 exact differences;
- **92/92 normalized matches and 0 normalized differences**;
- every exact-only difference is the declared volatile `output.revision` field;
- upstream recorded 87 successful scenarios and 5 intentional error scenarios, with no dynamic-reference resolution errors; Cove matched those outcomes after normalization.

`revision` is SQLite `total_changes()` on each process's own connection. Electron can write during maintenance; Cove opens the index read-only and normally reports `0`. The field is therefore explicitly volatile. This is strong semantic evidence for the captured surface, but it is not a claim that two separate database connections literally observe the same mutation counter.

### Rich fixture and freeze disclosure

The rich input fixture is synthetic and copied, not personal data. It contains 19 Saves, 6 folders, 14 folder memberships, 5 registry tags, 1 tag group, 4 saved views, 47 pipeline tasks, 3 queue generations, and 3 post relations. It covers nested folders, trashed rows, ingesting/failed/skipped rows, note-shaped rows, a blank-document-shaped row, a three-Save split-post group, nonempty tag registry data, saved views, nonempty queue-summary buckets, and nine rows with non-null raw payloads.

The compared rich input was a frozen copy, not the live fixture directly. The freeze moved 13 pending/deferred/blocked task `next_run_at` values to 2100-01-01 so upstream Electron would not execute synthetic pipeline work while a read-only matrix was captured. Task statuses and queue-summary buckets were preserved. Both implementations were compared against the same frozen working copy, so the comparison is fair, but the transformation is material and must remain attached to the result.

### Renderer-boundary correctness findings

The renderer-boundary oracle exposed differences that a Rust-only unit test did not:

1. Electron structured-clone IPC revives `Date` objects automatically. Cove must revive date-shaped wire values at the adapter boundary for folder/tag/view rows.
2. Upstream task-shaped wire objects own an `interactive` key even when the value is `undefined`. Tauri JSON cannot transport `undefined`, so the key was absent until the adapter restored it recursively on task-shaped objects. The oracle's typed encoding intentionally treats present-undefined and absent keys as different.
3. Tauri string rejections must be converted into renderer `Error` objects with Electron-shaped `Error invoking remote method 'pond:query': ...` messages.

These issues are fixed for the captured matrices, but they are evidence that wire compatibility is subtle. Expanding the surface without renderer-boundary oracle coverage would be unsafe.

## Process-tree benchmark evidence

The upstream Electron baseline and methodology are in [`electron-baseline.md`](electron-baseline.md). Cove's runner is [`apps/desktop/scripts/benchmark-shell.mjs`](../apps/desktop/scripts/benchmark-shell.mjs).

The first scrolling matrix was methodologically invalid: the packed masonry grid lazily loaded result pages while measurement was in progress, so scroll extent grew during the pass; CSS/browser smooth scrolling made commanded motion engine-dependent; synthetic wheel events could also trigger native scrolling; and the final wall-clock input turn could be omitted. The corrected harness warms pagination and image geometry before measurement, disables smooth scrolling in the controlled pass, prevents double input, clamps/reports commanded geometry, records input-probe trust counts and frame intervals, and can drive visible windows through Linux XTest input.

### Corrected controlled-input medians

Controlled renderer input, warm Cove WebKit profile, three repetitions unless noted. Memory is process-tree working set. CPU is a share of one core; values above 100% use more than one core worth of CPU time.

| Size | Shell/input | Open MB | Open CPU | Browse MB | Browse CPU | Frame p95 | Frames | First card |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 100 | Electron untrusted | 789.6 | 58.1% | 905.1 | 77.2% | 16.8 ms | 867 | 482.9 ms |
| 100 | Cove untrusted | 766.0 | 8.9% | 896.7 | 71.0% | 31.0 ms | 761 | 849.0 ms |
| 5,000 | Electron untrusted | 905.2 | 58.9% | 1765.9 | 201.9% | 83.4 ms | 277 | 518.0 ms |
| 5,000 | Cove untrusted | 793.3 | 9.3% | 1706.6 | 206.9% | 482.0 ms | 53 | 971.0 ms |
| 5,000 | Electron trusted control, one run | 881.4 | 53.4% | 1785.0 | 197.3% | 116.7 ms | 219 | 501.6 ms |

Input validity in the corrected 5,000-Save untrusted runs was strong: the scroll maximum remained 176,538 px before and after browsing, blank thumbnail count was zero, and commanded end position matched actual end position in valid repetitions. One Cove repetition delivered 934 rather than 938 controlled steps because of renderer stalls; that is a performance symptom rather than evidence of a different intended dose.

### Linux XTest visible-window spot check

This check used real X11/XTest wheel input in visible 1440×1000 windows, 5,000 Saves, and a 15-second browsing window. The dose is the same at the OS layer. Renderer wheel-event counts differ because Chromium coalesces wheel input; the resulting scroll response is intentionally part of the product measurement. These are single-run spot checks, not three-run medians.

| Shell | Open MB / CPU | Browse MB / CPU | Frame count | Frame mean | Frame p50 | Frame p95 | Scroll movement | First card |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Electron | 978.9 MB / 41.9% | 1766.3 MB / 177.2% | 288 | 52.7 ms | 50.0 ms | 83.4 ms | 108,932 px | 516.7 ms |
| Cove/WebKitGTK | 805.8 MB / 16.4% | 1574.7 MB / 209.6% | 64 | 237.3 ms | 258.0 ms | 516.0 ms | 72,804 px | 1,024 ms |

The shorter five-second XTest spot checks pointed the same way: Cove used about 239% CPU versus Electron's 159%, with frame p95 about 382 ms versus 67 ms, while moving less scroll distance. `WEBKIT_FORCE_COMPOSITING_MODE=1` did not improve Cove, consistent with accelerated compositing already being the modern WebKitGTK default.

### Benchmark caveats

These caveats are not optional fine print:

- The X11 host is software-rendered and does not represent a hardware-accelerated consumer GPU desktop. Both shells shared that environment, but absolute numbers may differ on user hardware.
- The workload is an image-grid stress corpus with hard-linked duplicate bytes, not a representative real-world media mix.
- In XTest mode both shells receive the same OS dose, but their scroll responses differ. That response difference is intentional product evidence; it also means browsing memory peaks are not a same-visual-distance comparison. Use the controlled-input rows for same-work memory/CPU and the XTest rows for user-visible responsiveness.
- Cove's lower idle/open memory and CPU may partly reflect omitted sync, ingest execution, inference, capture, updater, agent, and background/product subsystems rather than efficiency.
- The shell has no tray/resident mode, so the Electron closed-window measurement has no comparable Cove measurement.
- RSS/working-set summing can count shared pages in more than one process. It is still the same measurement shape used for the Electron control, but it is not unique physical memory.
- Linux WebKitGTK evidence does not transfer automatically to macOS WKWebView or Windows WebView2.

### Process-composition finding

At peak in representative runs, the WebKit renderer process accounted for about 1,484 MB of the 1,707 MB total at 5,000 Saves and about 949 MB of the 1,169 MB total at 100 Saves. The shell process was about 165–167 MB and the network process about 55 MB in those samples. These are working-set samples with the shared-page caveat above, not unique-memory attribution, but the architectural conclusion is still important: **when the unchanged upstream renderer is reused, webview memory dominates the process tree.** A small Rust executable does not remove that cost.

## Warm query-latency probe

A timing-probe matrix invoked each operation 20 times per block inside the renderer and repeated that for five blocks. The table reports the median and p90 of the five per-invocation block averages. This measures warm repeated queries through the renderer boundary; it does not measure cold start, first paint, cache cold behavior, or frame timing. The latency artifacts also compared cleanly as responses: 27/27 normalized matches at both 100 and 5,000 Saves after the same declared `revision` and machine-local Library-path normalizations.

| Operation | 100 Cove median/p90 ms | 100 Electron median/p90 ms | 5,000 Cove median/p90 ms | 5,000 Electron median/p90 ms |
| --- | ---: | ---: | ---: | ---: |
| `saves.queryPage`, first 100 descending | 0.65 / 0.65 | 0.43 / 0.51 | 0.80 / 0.85 | 0.54 / 0.64 |
| `saves.queryIds`, all IDs descending | 0.60 / 0.60 | 0.31 / 0.36 | 2.35 / 2.45 | 2.48 / 2.56 |
| `saves.queryCount`, unfiltered | 0.05 / 0.10 | 0.19 / 0.41 | 0.25 / 0.30 | 0.29 / 0.32 |
| `saves.queryPage`, title contains `Benchmark` | 0.60 / 0.65 | 0.48 / 0.66 | 3.25 / 3.30 | 2.56 / 2.61 |
| `saves.queryPage`, format includes PNG | 0.85 / 0.85 | 0.85 / 1.19 | 7.25 / 7.25 | 7.45 / 7.53 |

Interpretation: query latency is the same order of magnitude. Cove is slightly faster for some large/filtered reads and slower for several small page/id reads, usually by fractions of a millisecond. This does not show a meaningful user-visible Rust query-plane speedup at these sizes. It also does not isolate whether the differences come from SQLite execution, wire serialization, or Tauri's renderer IPC path.

## Renderer and platform findings

- The unchanged upstream renderer supplies the product UI; Cove did not invent a replacement interface for the measured slice.
- The adapter trace is consistent with the upstream renderer CSP rejecting Tauri's initial `ipc:` fetch, after which Tauri falls back to another IPC transport, apparently `postMessage`. The exact postMessage path could not be wrapped at adapter initialization, so transport cost remains unmeasured.
- `requestIdleCallback` was absent in WebKitGTK and is polyfilled with a small `setTimeout` shim.
- WebKitGTK does not provide the trusted-input path used by the Electron benchmark harness.
- Present-`undefined` object keys cannot cross Tauri JSON IPC and must be reconstructed deliberately when upstream semantics require them.
- Electron `Date` revival and error-string shapes must be emulated explicitly.
- None of this Linux x64 WebKitGTK evidence transfers automatically to macOS WKWebView or Windows WebView2.

## Visual evidence

The 100-Save synthetic image grid renders through the unchanged upstream renderer in Cove Shell:

![100-Save upstream renderer grid in Cove Shell](boot-evidence/upstream-renderer-linux-x64-grid-100.png)

The earlier clean six-Save details capture remains useful evidence for the details surface:

![Upstream renderer details in Cove Shell](boot-evidence/upstream-renderer-linux-x64-details.png)

The raw scale-smoke artifacts are under `/data/cove-shared/bench-artifacts/renderer-smoke-final/` on the measurement machine. One scale details screenshot has an unrelated browser window overlapping the left edge; it should not be overread as a clean visual artifact. The committed six-Save details image above is the clean details evidence.

## What remains unproven

Correctness/product gaps:

- keyword/FTS search and ranking;
- manual ordering, random ordering, pinned Saves, extension keyword scope, and non-`savedAt` query sorts;
- writes, migrations, transaction recovery, undo, ingest execution, sync, capture, inference, archive replay, agent behavior, and shutdown behavior;
- generalized split-post product behavior beyond the read-only fixture scenarios;
- broader specialized product queries and mailbox/event replay semantics;
- real video/audio/PDF/EPUB/canvas runtime behavior through the renderer;
- thumbnail generation and cache-write behavior;
- keyboard/focus/screen-reader parity beyond using the unchanged renderer.

Measurement/platform gaps:

- true cold start versus warm profile startup to first usable card;
- direct input latency as distinct from frame pacing;
- unique/PSS memory rather than only summed working set;
- thumbnail cache cold/warm behavior beyond the warm-profile comparison already performed;
- artifact/installer/update sizes;
- 50,000-Save scale;
- macOS WKWebView and Windows/WebView2 runtime evidence;
- shipping integration: signing, updater, native messaging, keychain, tray, shortcuts, multiwindow, clipboard, and file-drop behavior.

## Raw evidence index

Machine-local raw artifacts on `instabox-cove`:

### Oracle

- Base upstream capture: `/data/cove-shared/bench-artifacts/oracle-lane-l1l2/upstream-oracle-proof.json`
- Base Cove renderer capture: `/data/cove-shared/bench-artifacts/oracle-integrated/cove-oracle-renderer-final-6860dc84.json`
- Base diff: `/data/cove-shared/bench-artifacts/oracle-integrated/oracle-diff-renderer-final-6860dc84.json`
- Rich upstream capture: `/data/cove-shared/bench-artifacts/oracle-rich-run/upstream-oracle-rich.json`
- Rich Cove renderer capture: `/data/cove-shared/bench-artifacts/oracle-rich-run/cove-oracle-rich-renderer-final.json`
- Rich diff: `/data/cove-shared/bench-artifacts/oracle-rich-run/oracle-rich-diff-final.json`
- Rich fixture builder and manifest: `/data/cove-shared/oracle-rich-fixture/build_fixture.py` and `/data/cove-shared/oracle-rich-fixture/manifest.json`
- Rich freeze manifest: `/data/cove-shared/oracle-rich-frozen/freeze-manifest.json`

### Process-tree benchmarks

- Corrected controlled-input matrix and aggregate: `/data/cove-shared/bench-artifacts/measure-corrected-v2-20261217/`
- XTest spot checks: `/data/cove-shared/bench-artifacts/measure-xtest-smoke/`
- Measurement decision summary: `/data/cove-shared/bench-artifacts/measurement-decision-20261217.md`
- Superseded pre-correction matrix: `/data/cove-shared/bench-artifacts/measure-corrected-20261217/`
- Prepared 100-Save corpus and same-corpus Electron control: `/data/cove-shared/bench-artifacts/corpus-100/`
- Prepared 5,000-Save corpus and same-corpus Electron control: `/data/cove-shared/bench-artifacts/corpus-5000/`

### Query latency

- Matrix: `/data/cove-shared/bench-artifacts/query-latency-matrix.json`
- Cove 100 Saves: `/data/cove-shared/bench-artifacts/query-latency/cove-latency-100-repeat.json`
- Electron 100 Saves: `/data/cove-shared/bench-artifacts/query-latency/upstream-latency-100-repeat.json`
- Cove 5,000 Saves: `/data/cove-shared/bench-artifacts/query-latency/cove-latency-5000-repeat.json`
- Electron 5,000 Saves: `/data/cove-shared/bench-artifacts/query-latency/upstream-latency-5000-repeat.json`
- Response diffs: `/data/cove-shared/bench-artifacts/query-latency/latency-diff-100.json` and `/data/cove-shared/bench-artifacts/query-latency/latency-diff-5000.json`

### Renderer smoke

- Scale smoke artifacts: `/data/cove-shared/bench-artifacts/renderer-smoke-final/`
- Scale boot report: `/data/cove-shared/bench-artifacts/renderer-smoke-final/boot-report-visible.json`

## Verification state

The final integrated-tree verification passed:

- `cargo fmt --check`;
- `cargo test --workspace` — 4/4 root workspace tests;
- `cargo clippy --workspace --all-targets -- -D warnings`;
- `cargo test --manifest-path crates/cove-shell/Cargo.toml --locked` — 60/60 shell tests;
- `cargo clippy --manifest-path crates/cove-shell/Cargo.toml --locked --all-targets -- -D warnings`;
- `node --test apps/desktop/scripts/oracle/format.test.cjs apps/desktop/scripts/oracle/compare.test.cjs` — 15/15;
- `node --test apps/desktop/scripts/benchmark-shell.test.cjs` — 5/5;
- `pnpm check` — 30/30 Turbo tasks successful, including `@pond/desktop` with 1,124 test files passed and 8 skipped, and 8,702 tests passed and 76 skipped.

The final `pnpm check` followed targeted fixes for three Linux browser-test harness races: horizontal-scrollbar dependence in the folder-tree harness, an immediate asynchronous duplicate-review assertion, and fixed-margin/unsettled hover input in the hover-video tests. These are test-only changes; the measured upstream renderer runtime remains unchanged.

## Recommended next cycle

The requested measurement/architecture cycle has now been performed for Linux input, warm profiles, frame pacing, and first-card timing. The next production cycle should not be “port more shell surface.” It should be:

1. Keep the Electron shell as the production baseline and optimize large-library renderer performance: hydration/page fetching, virtualization churn, image decode lifetime/cache behavior, and main-thread work during scrolling.
2. Preserve the corrected controlled-input and XTest harnesses as regression evidence for that optimization work.
3. Treat the Rust read/query plane as oracle-validated experimental infrastructure or a possible future hybrid service, not as a proven user-visible performance improvement.
4. If a Tauri shell is reconsidered later, measure a visible macOS WKWebView window before making any cross-platform commitment; Linux WebKitGTK is currently a platform-specific blocker, not evidence of a Mac win.
5. Expand write-capable or specialized product reads only after the production architecture decision is separated from the invalidated performance hypothesis.

## Bottom line

Cove now has real evidence, not just a boot demo. The Rust read/query plane is semantically promising and the oracle result is strong for the captured slice. The corrected performance evidence does **not** justify a Tauri shell migration: idle/open resource use is lower, but large-library frame pacing is dramatically worse in Linux WebKitGTK, active CPU is not lower, and the dominant memory cost remains the webview/renderer shared with the upstream UI. The correct decision is **adapt toward Electron-product optimization and possible hybrid use of the Rust data plane, not shell replacement**.
