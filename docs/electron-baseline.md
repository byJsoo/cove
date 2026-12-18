# Upstream Electron baseline

**Status date:** 2026-12-18<br>
**Evidence scope:** Linux x64 instabox, Pond 2.11.0, Electron 44.4.0, synthetic image benchmark Libraries at 100 and 5,000 Saves.<br>
**Verdict scope:** production Electron baseline evidence only. This is not full-app parity evidence and not a macOS/Windows measurement.

This file separates three measurements:

1. the historical sustained high-velocity stress baseline, retained for scale/memory context but no longer valid as clean CPU evidence;
2. the corrected 2026-12-18 realistic warm-grid browsing baseline, which is the baseline production renderer optimization should improve; and
3. the first renderer optimization result against that corrected baseline.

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

The realistic baseline uses the 5,000-Save synthetic image corpus and replaces the sustained stress input with burst skimming: one 120-pixel wheel step about every 32 ms during 1.2-second bursts, followed by 0.9-second rendering pauses. The 15-second pattern reverses upward every third burst. Before the browsing measurement, the harness warms pagination until all 5,000 Saves are already loaded, so browsing is controlled warm-grid behavior rather than cold first-use scrolling. First-card and window-open measurements happen before that browsing warm-up.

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

Benchmark window size is 1440×1000. Sustained stress browsing sends one 120-pixel mouse-wheel step about every 16 ms for 15 seconds, reversing direction every 200 steps. Realistic browsing sends one 120-pixel step about every 32 ms during 1.2-second bursts separated by 0.9-second pauses, reversing upward every third burst. Previews are opened one after another and held for 800 ms after the details pane appears.

Host environment:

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

The default input mode remains the legacy trusted-input baseline. For an input-controlled comparison, run the same command with `--input=untrusted`. Both modes execute the shared `apps/desktop/scripts/bench-input.js` implementation. Electron result JSON records the input implementation, first-card observation, input dose/trust split, scroll geometry/movement, frame-interval statistics, thumbnail completeness, previews, and input-validity warnings. In realistic mode, untrusted input also reports active-burst frame timing.

## Required next baseline work

Before production renderer optimization can be called evidence-backed, this baseline still needs:

- deeper function-level renderer CPU attribution after the deferred-grid optimization, especially React commit, style/layout, paint, image decoding, ResizeObserver, and compositing costs;
- query/filter/search latency at the required sizes;
- cold and warm start to first usable card, including cold pagination/hydration rather than only the pre-warmed browsing grid;
- thumbnail cache cold/warm behavior;
- installer/update artifact measurements;
- a 50,000-Save run on a machine with enough memory;
- macOS and Windows baselines before any cross-platform performance claim.
