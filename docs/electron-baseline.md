# Upstream Electron baseline

**Status date:** 2026-12-19<br>
**Evidence scope:** Linux x64 instabox measurements plus a macOS arm64 warm-grid browsing measurement on a MacBook Air M2, using Pond 2.11.0, Electron 44.4.0, and synthetic image benchmark Libraries at 100 and 5,000 Saves.<br>
**Verdict scope:** production Electron baseline evidence only. This is not full-app parity evidence, not a Windows measurement, and not yet a full macOS scenario suite.

This file separates four measurements:

1. the historical sustained high-velocity stress baseline, retained for scale/memory context but no longer valid as clean CPU evidence;
2. the corrected 2026-12-18 realistic warm-grid browsing baseline, which is the baseline production renderer optimization should improve;
3. the first renderer optimization results against that corrected baseline; and
4. the 2026-12-19 macOS warm-grid browsing measurement of the optimized implementation.

The shell-replacement comparison is closed; these numbers now exist to measure and improve the upstream Electron product path.

## Benchmark-harness correction, 2026-12-18

Renderer profiling exposed a benchmark-harness artifact in [`apps/desktop/scripts/harness/driver.cjs`](../apps/desktop/scripts/harness/driver.cjs): `keepOffscreen` reacted to every window `move` event and could repeatedly call `setPosition` when the window manager or Chromium did not settle at the requested offscreen position. In a 15-second browse profile, that harness work spent about 2.1 seconds in the Electron main process, including 1.4 seconds in native `setPosition`. Bounding parking to four attempts dropped browser-process CPU during browsing from roughly 49% of one core to about 5% in the sampling window.

Consequences:

- **Pre-correction CPU figures are harness-inflated.** Do not use the 2026-12-15 sustained-stress CPU table or the first 2026-12-18 realistic-baseline CPU table as product CPU measurements.
- Pre-correction frame timings were measured under that extra main-process contention. Treat them as historical context, not as the current baseline.
- Memory, input dose, and scroll-geometry measurements are less directly affected, but still interpret pre-correction runs cautiously because the whole process tree was more contended.
- The harness correction does not change product code and must not be interpreted as a user-facing performance improvement.

## Historical sustained stress baseline, 2026-12-15

### Pre-correction median results

Three independent prepare-and-measure runs were executed for each Library size before the parking correction. The table is preserved for memory scale and historical comparison only; its CPU values are not valid clean product evidence.

Memory is the summed Electron process-tree **working set** on Linux. CPU is process-tree CPU time divided by elapsed wall time and expressed as a share of one core; **100% means one fully occupied core**, and values above 100% mean more than one core worth of CPU time.

| Scenario | 100 Saves | 5,000 Saves |
| --- | ---: | ---: |
| Idle, window open | 833.6 MB · 56.7% CPU | 905.5 MB · 97.7% CPU |
| Browsing | 951.5 MB · 81.0% CPU | 1,643.7 MB · 218.9% CPU |
| Media previews | 1,058.2 MB · 124.2% CPU | 1,647.7 MB · 128.3% CPU |
| Idle, window closed | 469.3 MB · 0.4% CPU | 490.5 MB · 0.5% CPU |

Useful conclusions, limited to this environment and workload:

- A closed-window Electron Pond process tree still measured about **0.47–0.49 GB** before quitting.
- The open-window 5,000-Save baseline measured about **0.91 GB** after the harness's 20-second settle period.
- Synthetic browsing of the 5,000-Save grid peaked at a median **1.64 GB** process-tree working set.

Do **not** overread them:

- The CPU values include the offscreen-parking artifact described above. The older open-window CPU values also predate the later explicit pagination warm-up and are not directly comparable with the realistic warm-grid baseline.
- The preview scenario runs after browsing in the same process, so its media and renderer caches are already warm. It is not an isolated preview-memory measurement.
- The original 2026-12-15 stress runs did not measure dropped frames, input latency, cold start to first card, query latency, thumbnail cold/warm cache behavior, installer size, or update size.
- The corpus is a narrow image-grid stress fixture: 24 deterministic synthetic image templates copied into many Save folders as hard links. It has no real-world mix of folders, tags, notes, documents, videos, archives, missing thumbnails, or varied source media.
- Hard-linked duplicate file bytes are deliberate so large Libraries fit on the benchmark machine. That is useful for grid scale, but it can distort filesystem, page-cache, decoder-cache, and duplicate-media behavior.
- Windows are real headed Chromium windows parked offscreen with painting/timers forced on. They are suitable for memory/CPU comparison, not direct perceived-performance or human smoothness claims.
- Linux working set is not macOS physical footprint and must not be compared numerically across platforms as if the units match.
- The 50,000-Save tier has not been run on this 4 vCPU/8 GiB instabox. Treat that as missing evidence, not as a passed or failed result.
- The measured upstream build contains Cove's `window.pond` inventory instrumentation in its inert default mode; `POND_WINDOW_INVENTORY` was not set. The measurement hook returns the original API object unchanged when disabled.

Historical raw artifacts:

- [Run 1 raw output](baselines/electron-linux-x64-2026-12-15-run1.json)
- [Run 2 raw output](baselines/electron-linux-x64-2026-12-15-run2.json)
- [Run 3 raw output](baselines/electron-linux-x64-2026-12-15-run3.json)
- [Median aggregate with per-run readings and environment metadata](baselines/electron-linux-x64-2026-12-15-median.json)

## Corrected realistic warm-grid baseline, 2026-12-18

The realistic baseline uses the 5,000-Save synthetic image corpus and replaces the sustained stress input with burst skimming: one 120-pixel wheel step about every 32 ms during 1.2-second bursts, followed by 0.9-second rendering pauses. The 15-second pattern reverses upward every third burst. Before the browsing measurement, the harness warms pagination by jumping through the lazy result pages until the scroll extent is stable, so successful runs approximate controlled warm-grid behavior rather than cold first-use scrolling. At the time, stable extent did not yet prove the loaded-result count; the current harness adds final contiguous result-position proof. First-card and window-open measurements happen before that browsing warm-up.

Three trusted-input runs measured the dose-controlled median after the parking correction. One untrusted-input diagnostic run additionally exposed which frames occurred inside input bursts. The untrusted run delivered only 262 of its 276 commanded steps because renderer-side input generation is coupled to main-thread availability, so use it for active-frame diagnosis rather than as a dose-exact median.

### Trusted-input median, 5,000 Saves

| Scenario | Memory | CPU |
| --- | ---: | ---: |
| Idle, window open | 802.1 MB | 3.6% |
| Realistic browsing | 1,580.5 MB | 96.3% |
| Media previews | 1,516.2 MB | 91.0% |
| Idle, window closed | 481.1 MB | 0.5% |

The trusted runs delivered the controlled 276-step median dose exactly, with a median 32,871 px of scroll movement. Median fresh-window first-card time was 551.5 ms before the settle and warm-up phases.

### Frame timing during realistic browsing

| Measurement | Mean | p50 | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| Trusted median, all frames | 22.0 ms | 16.7 ms | 50.0 ms | 50.1 ms | 66.8 ms |
| Untrusted diagnostic, active bursts only | 42.2 ms | 33.4 ms | 83.4 ms | 150.2 ms | 283.7 ms |

Interpretation:

- Even after removing the harness artifact, realistic trusted browsing is not smooth: the median run still had 171 frame intervals over 32 ms and 23 over 50 ms in the 15-second browsing window.
- The untrusted diagnostic is a main-thread-contention stress signal, not a dose-valid baseline: it missed 14 input steps and had much worse active-burst frame timing. Its result still shows that renderer main-thread availability is fragile during input generation.
- Memory pressure remains the largest resource concern: realistic browsing peaks around **1.58 GB** even though browsing CPU is now about one core rather than the originally reported 1.32 cores.
- The first optimization target should therefore be per-frame renderer work during card mount/scrolling, not the Electron main process or an assumed catastrophic input stall.

Corrected realistic-baseline artifacts:

- [Trusted run 1 raw output](baselines/electron-linux-x64-2026-12-18-realistic-parkfix-trusted-run1.json)
- [Trusted run 2 raw output](baselines/electron-linux-x64-2026-12-18-realistic-parkfix-trusted-run2.json)
- [Trusted run 3 raw output](baselines/electron-linux-x64-2026-12-18-realistic-parkfix-trusted-run3.json)
- [Untrusted diagnostic raw output](baselines/electron-linux-x64-2026-12-18-realistic-parkfix-untrusted-run1.json)
- [Corrected realistic baseline aggregate](baselines/electron-linux-x64-2026-12-18-realistic-parkfix-5000-aggregate.json)

Superseded pre-correction realistic artifacts remain in the repository as `electron-linux-x64-2026-12-18-realistic-*.json` for audit history. Do not use them as the current CPU baseline.

## Renderer attribution and first optimization, 2026-12-18

After the parking correction, process/thread sampling during realistic browsing put most remaining work in the renderer rather than the Electron browser main process. A post-correction Chromium trace of the same realistic browse window showed 44 scheduler callbacks totaling 1,180.6 ms, plus substantial layerization, style/layout-tree, paint, and input-handling work. Production CPU profiles could not cleanly separate TanStack Virtual range calculation from downstream notification and rendering: minification/inlining attributed much of the scroll path to virtual-core scroll-listener frames. The conservative conclusion was that per-scroll virtual-band updates were repeatedly driving renderer work, so the first experiment should reduce or coalesce those updates rather than tune virtualizer math in isolation.

The first optimization defers packed-grid virtual-band rendering with React `useDeferredValue`, letting React interrupt urgent rendering and coalesce intermediate band updates during fast scrolls. End-of-list pagination continues to use the live virtual range so deferred rendering does not delay loading more Saves. It landed in `e24b5bfb` (`Defer grid virtualization rendering (#11)`); the measured pre-squash candidate commit was `1cf8086a`.

### Corrected baseline vs deferred-grid candidate

Before/after values are medians of three trusted-input runs in the same realistic warm-grid benchmark. Active-burst rows are the single untrusted-input diagnostic runs and are not dose-exact medians.

| Measurement | Corrected baseline | Deferred-grid candidate |
| --- | ---: | ---: |
| Browsing memory | 1,580.5 MB | 1,542.2 MB |
| Browsing CPU | 96.3% | 85.1% |
| All-frame mean | 22.0 ms | 19.5 ms |
| All-frame p95 | 50.0 ms | 33.4 ms |
| All-frame p99 | 50.1 ms | 50.0 ms |
| All-frame maximum | 66.8 ms | 50.1 ms |
| Frames over 32 ms | 171 | 119 |
| Frames over 50 ms | 23 | 4 |
| Active-burst mean | 42.2 ms | 24.0 ms |
| Active-burst p50 | 33.4 ms | 16.7 ms |
| Active-burst p95 | 83.4 ms | 50.0 ms |
| Active-burst maximum | 283.7 ms | 66.8 ms |

A separate final-build trusted run sampled visible cards through CDP 130 times during active browsing. Visible-card count never fell below 25 (median 33), and every sample had zero incomplete or zero-width visible images. Final thumbnail reports also had zero cards without images, zero incomplete images, and zero zero-width images.

This is a meaningful tail-latency improvement, not a complete solution: the median candidate run still had 119 frame intervals over 32 ms, and browsing memory remained about **1.54 GB**. The next optimization target should come from deeper renderer CPU attribution rather than further guessing.

Deferred-grid artifacts:

- [Trusted run 1 raw output](baselines/electron-linux-x64-2026-12-18-deferred-grid-trusted-run1.json)
- [Trusted run 2 raw output](baselines/electron-linux-x64-2026-12-18-deferred-grid-trusted-run2.json)
- [Trusted run 3 raw output](baselines/electron-linux-x64-2026-12-18-deferred-grid-trusted-run3.json)
- [Untrusted diagnostic raw output](baselines/electron-linux-x64-2026-12-18-deferred-grid-untrusted-run1.json)
- [Deferred-grid aggregate](baselines/electron-linux-x64-2026-12-18-deferred-grid-5000-aggregate.json)

## Paint-windowed card rendering, 2026-12-18

A Chromium trace of the deferred-grid renderer showed that compositing layer construction was the largest remaining browse cost: `Layerize` consumed 3,238.8 ms in the traced window, with large events averaging 14.0 ms, while `UpdateLayoutTree` consumed another 1,232.8 ms. Hiding card subtrees as a diagnostic collapsed the layerization cost, showing that the cost came from the mounted overscan card runway rather than the scroller itself.

The second optimization keeps the outer virtual overscan mounted as a preloaded DOM cache but paints only the visible bands plus one surrounding band. Cards in the outer runway carry `data-paint-hidden`, which applies `content-visibility: hidden`; their explicit packed-grid dimensions still size the card root, while Chromium skips layout, painting, and hit-testing of the card contents until they approach the viewport. In a matching trace, `Layerize` fell to 1,029.1 ms and `UpdateLayoutTree` to 841.8 ms, with large-event averages of 7.6 ms and 8.7 ms respectively. Because skipped descendants cannot scroll themselves into view, the click harness now scrolls the containing card root before hit-testing a card child.

### Deferred-grid baseline vs paint-window candidate

Before/after values are medians of three trusted-input runs in the same realistic warm-grid benchmark. Active-burst rows are the single untrusted-input diagnostic runs and are not dose-exact medians.

| Measurement | Deferred-grid baseline | Paint-window candidate |
| --- | ---: | ---: |
| Browsing memory | 1,542.2 MB | 1,519.8 MB |
| Browsing CPU | 85.1% | 75.6% |
| All-frame mean | 19.5 ms | 17.2 ms |
| All-frame p95 | 33.4 ms | 16.8 ms |
| All-frame p99 | 50.0 ms | 33.4 ms |
| All-frame maximum | 50.1 ms | 33.5 ms |
| Frames over 32 ms | 119 | 25 |
| Frames over 50 ms | 4 | 0 |
| Active-burst mean | 24.0 ms | 17.8 ms |
| Active-burst p95 | 50.0 ms | 33.3 ms |
| Active-burst maximum | 66.8 ms | 50.1 ms |
| Active-burst frames over 50 ms | 14 | 1 |

The trusted runs delivered the controlled 276/276 wheel-step dose with no validity warnings. A separate final-build trusted run sampled visible cards through CDP 132 times during active browsing. Visible-card count never fell below 25 (median 32), no geometrically visible card carried `data-paint-hidden`, and every sample had zero incomplete or zero-width visible images. The same run completed all twelve trusted preview interactions.

This is close to frame-paced browsing on the 60 Hz harness: the trusted p95 is one frame interval and the maximum is two. It is still not a complete resource reduction: browsing uses about **1.52 GB** and **75.6%** of one core, and renderer scripting, card mounting, GC, and remaining layout work are now the costs to attribute before another optimization.

Paint-window artifacts:

- [Trusted run 1 raw output](baselines/electron-linux-x64-2026-12-18-paint-window-trusted-run1.json)
- [Trusted run 2 raw output](baselines/electron-linux-x64-2026-12-18-paint-window-trusted-run2.json)
- [Trusted run 3 raw output](baselines/electron-linux-x64-2026-12-18-paint-window-trusted-run3.json)
- [Untrusted diagnostic raw output](baselines/electron-linux-x64-2026-12-18-paint-window-untrusted-run1.json)
- [Paint-window aggregate](baselines/electron-linux-x64-2026-12-18-paint-window-5000-aggregate.json)

## macOS GPU warm-grid browsing, 2026-12-19

The optimized paint-window implementation was also measured on a MacBook Air `Mac14,2`: Apple M2 with 4 performance and 4 efficiency CPU cores, 16 GB RAM, and the integrated 8-core M2 GPU. The benchmark used Pond 2.11.0 / Electron 44.4.0 at `906514d10a228e7b60073170b5e885ff8961367c`, a 5,000-Save synthetic image Library, and a 1200×850 content window. Build-environment caveat: the Mac build used Node v26.15.0 even though the repository requested Node 24.x; the measured runtime was still Electron 44.4.0. This window was chosen for the matched native-grid comparison and produces a 519×753 grid client, so these numbers must not be compared row-for-row with the 1440×1000 Linux baseline.

macOS memory below is the peak sampled during the browsing scenario and is the sum of per-process physical footprints across the Electron process tree; shared-page attribution can complicate exact process-tree addition, so treat absolute values as workload measurements rather than exact system-memory accounting.

The browser window ran on an isolated Agent Screen virtual display at scale factor 1, so the measurement does not cover Retina/high-DPI rendering cost. Input was externally posted as trusted process/window-targeted SkyLight wheel events rather than renderer-synthesized DOM events. All three measure runs delivered 276/276 direct posts with zero posting errors, zero untrusted renderer wheel events, exact net 14,880 px and absolute 33,120 px `deltaY`, stable scroll geometry, and correct post-cutoff settling to 14,880 px. One run coalesced the OS posts into 271 renderer wheel events while preserving exact total `deltaY`; this is valid engine-level coalescing for externally driven input. There were no validity warnings. The dose reaches only about 4.6% of the 322,123 px full scroll extent, so this is realistic near-top browsing rather than a full-library traversal.

| Measurement | Run 1 | Run 2 | Run 3 | Median |
| --- | ---: | ---: | ---: | ---: |
| Browsing memory | 1,172.4 MB | 1,485.9 MB | 1,483.2 MB | 1,483.2 MB |
| Browsing CPU | 263.0% | 31.9% | 96.1% | 96.1% |
| First card | 528.9 ms | 497.2 ms | 433.2 ms | 497.2 ms |
| Active-frame mean | 16.7 ms | 16.7 ms | 16.9 ms | 16.7 ms |
| Active-frame p95 | 17.7 ms | 17.7 ms | 17.7 ms | 17.7 ms |
| Active-frame p99 | 17.7 ms | 17.7 ms | 32.3 ms | 17.7 ms |
| Active-frame maximum | 17.8 ms | 33.3 ms | 34.4 ms | 33.3 ms |
| Active frames over 32 / 50 ms | 0 / 0 | 1 / 0 | 7 / 0 | 1 / 0 |

The initial macOS frame results are usually frame-paced, but not uniformly so: two runs had isolated just-over-two-frame gaps while the first had none. Memory was consistently above 1 GB in the initial series, but Linux working set and macOS physical footprint are not numerically interchangeable; more importantly, the initial three-run series does not separate cold start from steady-state behavior.

A five-run repeat probe clarified that behavior. It used the same commit, corpus shape, window size, direct-input backend, and exact input dose. “Cold” means the first measure in a fresh application sandbox/profile; “warm” means later measures reusing the prepared Library/profile state. One repeat run observed a single trusted `keyup` unrelated to the wheel dose; it did not affect scrolling, but it exposed the contamination gap now closed by exact keyboard-sequence, trust, focus-surface, and unexpected-input validation. Before the probe the machine was already in ordinary use: load average 4.55/5.43/9.39, 72.5% CPU idle, and only about 1.47 GB memory unused.

| Repeat measure | Memory | CPU | First card | Scroll extent | Active-frame maximum / gaps over 32 ms | Incomplete images at cutoff |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1, cold | 1,071.2 MB | 167.1% | 414.5 ms | 322,123 px | 17.7 ms / 0 | 7 |
| 2, reduced extent | 1,268.6 MB | 62.8% | 325.9 ms | 98,383 px | 17.8 ms / 0 | 0 |
| 3, warm full extent | 1,628.2 MB | 42.8% | 423.4 ms | 322,123 px | 17.7 ms / 0 | 0 |
| 4, warm full extent | 1,580.6 MB | 42.8% | 404.7 ms | 322,123 px | 17.7 ms / 0 | 0 |
| 5, warm full extent | 1,588.7 MB | 36.9% | 307.0 ms | 322,123 px | 17.7 ms / 0 | 0 |

Run 2 passed the harness validity checks but warmed and retained only a 98,383 px scroll maximum rather than the full 322,123 px extent, so its CPU and memory are not workload-comparable. That pass exposed a harness gap: stable geometry alone did not prove that pagination materialized all 5,000 results. The current harness closes that gap by requiring contiguous loaded-result position proof before browsing, but this historical run remains non-comparable. Excluding that anomaly, the repeat shows a substantial cold first-measure CPU cost (**167.1%** in the probe and **263.0%** in the initial series), followed by comparatively stable warm full-extent CPU of **36.9–42.8%** (mean **40.8%**) in runs 3–5. The initial series still demonstrates that warm measurements can spike higher in ordinary-use conditions—run 3 there was 96.1%—so exact CPU remains environment-sensitive. Memory grows across the repeated measures and then plateaus around **1.58–1.63 GB** in the warm full-extent repeat runs, consistent with cache/decoded-image state accumulating.

Frame behavior in the repeat was strong: every active-input run stayed at or below 17.8 ms with zero gaps over 32 ms. A few post-input overall intervals reached about 33 ms; they are outside the active scrolling measurement but still show that isolated two-frame gaps can occur. Together with the initial series, the evidence is that the optimized Electron grid is usually frame-paced in this workload but can produce isolated over-two-frame gaps in ordinary-use conditions.

The immediate hard-cutoff image report had seven incomplete or zero-natural-width images in the cold repeat run and in initial runs 1 and 3, but zero in the warm full-extent repeat runs. That report is captured before an explicit image-decode settle, so it indicates intermittent decode lag at the cutoff rather than proving a persistent visible-thumbnail defect.

macOS artifacts. The JSON was transferred from the Mac and formatting-normalized before archiving; the aggregate files are curated evidence metadata rather than byte-for-byte harness output:

- Initial series: [run 1](baselines/electron-mac-arm64-2026-12-19-agentscreen-run1.json), [run 2](baselines/electron-mac-arm64-2026-12-19-agentscreen-run2.json), [run 3](baselines/electron-mac-arm64-2026-12-19-agentscreen-run3.json), [aggregate](baselines/electron-mac-arm64-2026-12-19-agentscreen-5000-aggregate.json), and [console output](baselines/electron-mac-arm64-2026-12-19-agentscreen-console.txt)
- Repeatability probe: [run 1](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-run1.json), [run 2](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-run2.json), [run 3](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-run3.json), [run 4](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-run4.json), [run 5](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-run5.json), [aggregate](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-5000-aggregate.json), and [console output](baselines/electron-mac-arm64-2026-12-19-agentscreen-repeat-console.txt)

## Corpus and method

The harness is upstream [`apps/desktop/scripts/benchmark-libraries.mjs`](../apps/desktop/scripts/benchmark-libraries.mjs), which delegates each size to [`apps/desktop/scripts/benchmark-library.cjs`](../apps/desktop/scripts/benchmark-library.cjs).

For every full prepare-and-measure run and every size, the harness:

1. creates a fresh throwaway application sandbox;
2. imports 24 deterministic synthetic PNG image Saves and waits for upstream processing to complete;
3. copies those Save folders until the target size, hard-linking non-JSON payload files and rewriting JSON IDs;
4. runs upstream `library.rescan` until `saves.queryCount` reaches the target;
5. exits, then opens the prepared Library in a fresh Electron process;
6. measures window-open idle, synthetic wheel browsing, twelve image previews, and window-closed idle in that fixed order.

The corrected realistic measurements reused a prepared 5,000-Save corpus and ran the measure phase directly. The benchmark scripts are loaded at runtime from the measured checkout, while the application production build is built separately before benchmarking.

The Linux benchmark window size is 1440×1000; the matched macOS comparison uses 1200×850. Sustained stress browsing sends one 120-pixel mouse-wheel step about every 16 ms for 15 seconds, reversing direction every 200 steps. Realistic browsing sends one 120-pixel step about every 32 ms during 1.2-second bursts separated by 0.9-second pauses, reversing upward every third burst. Previews are opened one after another and held for 800 ms after the details pane appears.

Linux host environment:

- machine: `instabox-cove`;
- OS: Debian GNU/Linux 13 (trixie);
- kernel: Linux 6.18.60-instabox, x86_64;
- CPU: 4 vCPU AMD EPYC, one thread per core;
- memory: 7.8 GiB;
- display: Xvnc `:1`, with benchmark windows parked offscreen using bounded repositioning.

## Reproduction

Build the upstream Electron reference first, then run the benchmark three times and preserve each output separately:

```bash
pnpm --filter @pond/desktop build
pnpm --filter @pond/desktop bench:libraries -- \
  --sizes=100,5000 \
  --json="$PWD/docs/baselines/electron-linux-x64-2026-12-15-run1.json"
```

Repeat the benchmark command with `run2` and `run3` output names. Do not point the benchmark at a personal Library; the harness creates and deletes its own sandboxed Libraries.

For the realistic warm-grid baseline, add `--browse-pattern=realistic` and use the 5,000-Save size:

```bash
pnpm --filter @pond/desktop bench:libraries -- \
  --sizes=5000 \
  --browse-pattern=realistic \
  --json="$PWD/docs/baselines/electron-linux-x64-2026-12-18-realistic-parkfix-trusted-run1.json"
```

The default input mode remains the legacy trusted-input baseline. For an input-controlled comparison, run the same command with `--input=untrusted`. Both modes execute the shared `apps/desktop/scripts/bench-input.js` implementation. Electron result JSON records the input implementation, first-card observation, input dose/trust split, scroll geometry/movement, frame-interval statistics, hard-cutoff thumbnail completeness, post-input decode-settled visible primary-media quality, previews, and input-validity warnings. In realistic mode, untrusted input also reports active-burst frame timing.

For the interactive slice, add `--interactive` to a trusted realistic browsing run:

```bash
pnpm --filter @pond/desktop bench:libraries -- \
  --sizes=5000 \
  --input=trusted \
  --browse-pattern=realistic \
  --interactive \
  --json="$PWD/docs/baselines/electron-linux-x64-interactive.json"
```

The interactive slice matches the native spike's workload: two selection clicks, one pre-measurement details open/close cycle with two keyboard-navigation inputs, then a measured realistic-scroll window containing Enter, two keyboard-navigation inputs, Escape, and four viewport resize/restore steps. The measured key and resize offsets use the native schedule; the pre-measurement prelude is effect-oriented rather than a timing oracle because Electron viewer focus and data preparation differ. XTest uses a longer fixed pause after the opening double-click so a large Electron viewer can take keyboard focus before the navigation inputs. It records click selection, cursor or details-target movement, details open/close state, keyboard input delivery, input drain where applicable, scroll geometry, frame timing, thumbnail state, and resize settlement. Exact final-scroll-position validation is intentionally disabled in this mode because Pond's full Save viewer covers the grid while open; interactive validation is effect-based instead. The two navigation inputs are `ArrowRight` rather than the native spike's spatial Right/Down pair because plain ArrowDown is not Save-viewer navigation in the Electron product. The result JSON discloses that product adaptation.

For externally driven Linux input, replace `--input=trusted` with `--input=xtest`:

```bash
pnpm --filter @pond/desktop bench:libraries -- \
  --sizes=5000 \
  --input=xtest \
  --browse-pattern=realistic \
  --interactive \
  --json="$PWD/docs/baselines/electron-linux-x64-interactive-xtest.json"
```

XTest mode shows and activates the benchmark window, injects `ctypes` XTest motion/button/key input at `POND_BENCH_XTEST_INPUT_X` and `POND_BENCH_XTEST_INPUT_Y` (screen coordinates, both defaulting to 500), and performs resize steps through `xdotool windowsize`. The result JSON records posted-input timing, key scheduling, resize settlement, and the signed wheel dose. Renderer wheel-event coalescing is permitted only when the signed dose is preserved.

Before browsing, pagination warm-up must prove the loaded-result count rather than merely a stable scroll extent. The harness reads the contiguous `aria-posinset`/`aria-setsize` positions already exposed by grid cards, continues until the highest loaded position reaches the expected Save count and the scroll extent is stable, and moves several viewports away before returning to the bottom so the near-end pagination trigger is re-armed. The upward jump is deliberately far enough to leave the virtualizer's mounted preload runway; a smaller hop can remain near the end and leave the trigger latched. Validity fails when that position telemetry is absent or below the expected count.

Externally driven browsing also uses an explicit renderer-start barrier before posting OS input. Electron `executeJavaScript` awaits a promise completion value, so launching the asynchronous measurement directly did not prove that its input probe existed before the Python/XTest process started. One 5,000-Save failure started the probe 15.8 ms after the first posted click and missed exactly that one 120 px dose; the harness now stores the browsing promise, returns only after the probe is installed, and then starts external input.

Interactive latency telemetry records the injection epoch before each click/key/resize is posted, the renderer's input-receipt time, mutation/scroll/resize observations, and nested requestAnimationFrame callback times. The `interactionLatency` report matches those events and groups input→renderer, input→visual-state-mutation, and input→following-frame-callback latency by effect. The following callback is a conservative rendered-frame proxy: it is not compositor/display-verified input-to-photon latency. Interactive validity now requires every discrete input, renderer receipt, visual effect, frame callback, and first-scroll latency sample to match.

Interactive contamination validation records every keydown/keyup with its key, trusted state, event target, active element, details-open state, and product keyboard surface. Validity requires the exact ordered keydown/keyup sequence for the prelude and measured keys, trusted keyboard input, and keydown delivery to a surface that can own the key under Pond's keyboard-owner rules: the collection while details are closed, or the details/collection/body fallback surface while details are open. Missing keys therefore invalidate wrong-window delivery, extra keys expose unrelated input, and editable/overlay/foreign focus invalidates wrong-focus delivery. The measured browsing probe also rejects unexpected keyboard input in noninteractive runs and unexpected mouse button/click input in every run; deliberate pointer motion and wheel input are not treated as contamination.

A warning-free 100-Save Linux XTest validation matched all 13 discrete inputs. Mean input→renderer latency was 9.93 ms, mean input→visual-state mutation was 27.54 ms, and mean input→following-frame callback was 55.59 ms (p95/maximum 108.53 ms). First wheel input→scroll-event latency was 32.01 ms and input→following-scroll-frame latency was 45.71 ms. These are instrumentation-validation numbers on a small corpus, not a large-corpus performance baseline. [Raw validation output](baselines/electron-linux-x64-2026-12-19-interactive-latency-xtest-100.json)

After the warm-up and input-start hardening, a warning-free 5,000-Save Linux XTest validation materialized 5,000/5,000 results before browsing, preserved the exact signed dose while Chromium coalesced 276 posts into 235 renderer wheel events, and matched all 13 discrete inputs. Mean input→renderer latency was 44.04 ms, mean input→visual-state mutation was 109.47 ms, and mean input→following-frame callback was 207.48 ms (p95/maximum 595.97 ms). First wheel input→scroll-event latency was 268.69 ms and input→following-scroll-frame latency was 349.59 ms. These large-corpus interactive numbers include cold viewer/media and resize work and are still pre-present renderer proxies, so they validate harness coverage and expose latency risk rather than establishing a display-verified performance baseline. [Raw validation output](baselines/electron-linux-x64-2026-12-19-interactive-latency-xtest-5000.json)

A separate 5,000-Save XTest run with contamination validation was also warning-free. It materialized 5,000/5,000 results, preserved the exact signed wheel dose while Chromium coalesced 276 posts into 267 renderer wheel events, matched all 13 latency inputs, observed exactly seven trusted keydown/keyup pairs in the expected order, and observed no unexpected mouse button input. Enter reached the grid collection while details were closed; navigation and Escape keydowns reached the details surface while open; focus returned to the collection by each closing keyup. [Raw validation output](baselines/electron-linux-x64-2026-12-19-input-focus-xtest-5000.json)

Thumbnail quality telemetry has two time bounds. `thumbnails` is the immediate hard-cutoff report. `thumbnailDecodeSettle` starts after scrolling settles, waits for geometrically visible primary card media to stop changing with no decode-pending images, and then explicitly verifies `HTMLImageElement.decode()` for those images. It reports visible missing-media, incomplete, zero-natural-width, decode-pending, paint-hidden, and undersampled counts. Its `displayScale` is rendered device pixels per source image pixel, so values over 1.02 count as undersampled; lower values indicate source-pixel headroom. Missing settle telemetry or zero geometrically visible-card coverage invalidates the run; nonzero decode-pending or undersampled counts remain measured quality outcomes rather than automatic harness-validity failures. This is decode-readiness and resolution/undersampling telemetry for geometrically visible primary card media under the benchmark's default balanced thumbnail-quality preference, not perceptual image-content comparison or compositor-verified visibility. The probe intentionally runs after the timed browsing window, so settle verification does not inflate browsing CPU or memory.

A 5,000-Save XTest interactive run with decode-settled thumbnail measurement was warning-free. It materialized 5,000/5,000 results, preserved the exact signed wheel dose, and matched all 13 latency inputs. Visible primary card media reached passive stability in 543.4 ms, including the intentional 500 ms no-change window, and explicit decode verification covered 40/40 visible images in 3.8 ms. The final geometrically visible set contained 40 cards/images with zero missing media, incomplete or zero-natural-width images, decode-pending images, visible paint-hidden cards, or undersampled images. Display scale was 0.511 minimum/mean/maximum at devicePixelRatio 1, or roughly 2× source-pixel headroom. [Raw validation output](baselines/electron-linux-x64-2026-12-19-thumbnail-settle-xtest-5000.json)

For the macOS isolated-display measurement, run from `apps/desktop` after building and use the direct Agent Screen backend:

```bash
POND_BENCH_WINDOW_WIDTH=1200 \
POND_BENCH_WINDOW_HEIGHT=850 \
POND_BENCH_BROWSING_ONLY=1 \
POND_BENCH_AGENT_INPUT_BACKEND=direct \
node scripts/benchmark-libraries.mjs \
  --sizes=5000 \
  --measure-runs=3 \
  --input=agent-screen \
  --browse-pattern=realistic \
  --json="/tmp/electron-mac-agentscreen-result.json"
```

## Required next baseline work

Before production renderer optimization can be called evidence-backed, this baseline still needs:

- deeper function-level renderer CPU attribution after the paint-window optimization, especially React commit, style/layout, paint, image decoding, ResizeObserver, and compositing costs;
- controlled macOS CPU/power attribution under defined system load, building on the cold/warm repeatability probe;
- externally driven OS-level interactive input for the macOS Agent Screen comparison; the interactive slice is currently validated with trusted Electron `webContents.sendInputEvent` input and Linux XTest input, but not with macOS Agent Screen keyboard/mouse input;
- display-verified present/input-to-photon latency; the current Linux latency report is a renderer mutation plus nested-rAF proxy, not hardware present timing;
- query/filter/search latency at the required sizes;
- cold and warm start to first usable card, including cold pagination/hydration rather than only the pre-warmed browsing grid;
- thumbnail cache cold/warm behavior;
- installer/update artifact measurements;
- a 50,000-Save run on a machine with enough memory;
- a full macOS scenario suite and Windows baselines before any cross-platform performance claim.
