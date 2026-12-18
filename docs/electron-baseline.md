# Upstream Electron baseline

**Status date:** 2026-12-18<br>
**Evidence scope:** Linux x64 instabox, Pond 2.11.0, Electron 44.4.0, synthetic image benchmark Libraries at 100 and 5,000 Saves.<br>
**Verdict scope:** production Electron baseline evidence only. This is not full-app parity evidence and not a macOS/Windows measurement.

This file now separates two Electron measurements:

1. the original sustained high-velocity stress baseline, which remains useful as a worst-case grid stress control; and
2. the 2026-12-18 realistic warm-grid browsing baseline, which is the baseline production renderer optimization should improve.

The shell-replacement comparison is closed; these numbers now exist to measure and improve the upstream Electron product path.

## Sustained stress baseline, 2026-12-15

### Median results

Three independent prepare-and-measure runs were executed for each Library size. The table reports the median; all three readings are preserved in the aggregate artifact.

Memory is the summed Electron process-tree **working set** on Linux. CPU is process-tree CPU time divided by elapsed wall time and expressed as a share of one core; **100% means one fully occupied core**, and values above 100% mean more than one core worth of CPU time.

| Scenario | 100 Saves | 5,000 Saves |
| --- | ---: | ---: |
| Idle, window open | 833.6 MB · 56.7% CPU | 905.5 MB · 97.7% CPU |
| Browsing | 951.5 MB · 81.0% CPU | 1,643.7 MB · 218.9% CPU |
| Media previews | 1,058.2 MB · 124.2% CPU | 1,647.7 MB · 128.3% CPU |
| Idle, window closed | 469.3 MB · 0.4% CPU | 490.5 MB · 0.5% CPU |

## What this does and does not show

Useful conclusions, limited to this environment and workload:

- A closed-window Electron Pond process tree still measured about **0.47–0.49 GB** before quitting.
- The open-window 5,000-Save baseline measured about **0.91 GB** after the harness's 20-second settle period.
- Synthetic browsing of the 5,000-Save grid peaked at a median **1.64 GB** process-tree working set.
- The high open-window CPU numbers are not instantaneous launch spikes: the window-open scenario measures a 15-second window after the 20-second settle. They should be investigated rather than dismissed.

Do **not** overread them:

- The preview scenario runs after browsing in the same process, so its media and renderer caches are already warm. It is not an isolated preview-memory measurement.
- The original 2026-12-15 stress runs did not measure dropped frames, input latency, cold start to first card, query latency, thumbnail cold/warm cache behavior, installer size, or update size. The 2026-12-18 realistic baseline below adds browsing frame timing and first-card observation, but the other gaps remain.
- The corpus is a narrow image-grid stress fixture: 24 deterministic synthetic image templates copied into many Save folders as hard links. It has no real-world mix of folders, tags, notes, documents, videos, archives, missing thumbnails, or varied source media.
- Hard-linked duplicate file bytes are deliberate so large Libraries fit on the benchmark machine. That is useful for grid scale, but it can distort filesystem, page-cache, decoder-cache, and duplicate-media behavior.
- Windows are real headed Chromium windows parked offscreen with painting/timers forced on. They are suitable for memory/CPU comparison, not perceived-performance or human smoothness claims.
- Linux working set is not macOS physical footprint and must not be compared numerically across platforms as if the units match.
- The 50,000-Save tier has not been run on this 4 vCPU/8 GiB instabox. Treat that as missing evidence, not as a passed or failed result.
- The measured upstream build contains Cove's `window.pond` inventory instrumentation in its inert default mode; `POND_WINDOW_INVENTORY` was not set. The measurement hook returns the original API object unchanged when disabled.

## Corpus and method

The harness is upstream [`apps/desktop/scripts/benchmark-libraries.mjs`](../apps/desktop/scripts/benchmark-libraries.mjs), which delegates each size to [`apps/desktop/scripts/benchmark-library.cjs`](../apps/desktop/scripts/benchmark-library.cjs).

For every run and every size, the harness:

1. creates a fresh throwaway application sandbox;
2. imports 24 deterministic synthetic PNG image Saves and waits for upstream processing to complete;
3. copies those Save folders until the target size, hard-linking non-JSON payload files and rewriting JSON IDs;
4. runs upstream `library.rescan` until `saves.queryCount` reaches the target;
5. exits, then opens the prepared Library in a fresh Electron process;
6. measures window-open idle, synthetic wheel browsing, twelve image previews, and window-closed idle in that fixed order.

Benchmark window size is 1440×1000. Browsing sends one 120-pixel mouse-wheel step about every 16 ms for 15 seconds, reversing direction every 200 steps. Previews are opened one after another and held for 800 ms after the details pane appears.

Host environment:

- machine: `instabox-cove`;
- OS: Debian GNU/Linux 13 (trixie);
- kernel: Linux 6.18.60-instabox, x86_64;
- CPU: 4 vCPU AMD EPYC, one thread per core;
- memory: 7.8 GiB;
- display: Xvnc `:1`, with benchmark windows parked offscreen.

## Raw artifacts

- [Run 1 raw output](baselines/electron-linux-x64-2026-12-15-run1.json)
- [Run 2 raw output](baselines/electron-linux-x64-2026-12-15-run2.json)
- [Run 3 raw output](baselines/electron-linux-x64-2026-12-15-run3.json)
- [Median aggregate with per-run readings and environment metadata](baselines/electron-linux-x64-2026-12-15-median.json)

## Realistic warm-grid baseline, 2026-12-18

The realistic baseline uses the same 5,000-Save synthetic image corpus and Electron build, but replaces the sustained stress input with burst skimming: one 120-pixel wheel step about every 32 ms during 1.2-second bursts, followed by 0.9-second rendering pauses. The 15-second pattern reverses upward every third burst. Before measurement, the harness warms pagination until all 5,000 Saves are already loaded, so this is controlled warm-grid browsing rather than cold first-use scrolling.

Three trusted-input runs measured the dose-controlled median. One untrusted-input diagnostic run additionally exposed which frames occurred inside input bursts. The untrusted run missed 8 of its 276 commanded steps because renderer-side input generation is coupled to main-thread availability, so use it for active-frame diagnosis rather than as a dose-exact median.

### Trusted-input median, 5,000 Saves

| Scenario | Memory | CPU |
| --- | ---: | ---: |
| Idle, window open | 896.8 MB | 56.3% |
| Realistic browsing | 1,666.6 MB | 132.4% |
| Media previews | 1,644.0 MB | 125.9% |
| Idle, window closed | 492.6 MB | 0.5% |

The trusted runs delivered the controlled 276-step median dose exactly, with a median 32,844 px of scroll movement. Median fresh-window first-card time was 642 ms before the settle and warm-up phases.

### Frame timing during realistic browsing

| Measurement | Mean | p50 | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| Trusted median, all frames | 22.9 ms | 16.7 ms | 50.0 ms | 66.7 ms | 83.5 ms |
| Untrusted diagnostic, active bursts only | 31.9 ms | 33.3 ms | 50.1 ms | 66.8 ms | 83.4 ms |

Interpretation:

- Realistic input is much less severe than the sustained stress ceiling. The corrected sustained 5,000-Save control measured an untrusted-input median p95 of 83.4 ms, with one trusted-input run at 116.7 ms.
- Realistic browsing is still not smooth. During active skimming bursts, the untrusted diagnostic averaged about 31 fps (31.9 ms mean interval). Its median frame interval was already 33.3 ms, so the median active frame missed at least one 60 Hz frame, and its p95 was about 50 ms.
- There was no evidence of a multi-second scrolling stall in this warm-grid scenario; the maximum observed interval was about 83 ms.
- Memory pressure did not materially fall with the kinder input pattern: browsing still peaked at a median 1.67 GB process-tree working set. CPU did fall from roughly two cores in the sustained stress control to about 1.32 cores.
- The first optimization target should therefore be per-frame renderer work during card mount/scrolling, not an assumed catastrophic input or layout stall.

Important caveats:

- The grid is pre-hydrated. Cold query/hydration behavior is a separate missing measurement and may be worse.
- The corpus remains a hard-linked synthetic image grid, not a representative mixed-media Library.
- One trusted run observed 275 rather than 276 probed wheel events, consistent with one input being coalesced; the other two trusted runs matched exactly, and all three delivered the commanded 276 renderer steps.
- The measured application build is the same upstream build used for the 2026-12-15 baseline. Grid-relevant renderer/main behavior is unchanged through current control `main`; intervening source differences are unrelated agent-operation access classification and test-only changes. Benchmark harness scripts are loaded at runtime from the measured checkout.
- These are Linux x64 offscreen headed-Chromium measurements. Do not treat them as macOS or Windows evidence.

Realistic-baseline artifacts:

- [Trusted run 1 raw output](baselines/electron-linux-x64-2026-12-18-realistic-trusted-run1.json)
- [Trusted run 2 raw output](baselines/electron-linux-x64-2026-12-18-realistic-trusted-run2.json)
- [Trusted run 3 raw output](baselines/electron-linux-x64-2026-12-18-realistic-trusted-run3.json)
- [Untrusted diagnostic raw output](baselines/electron-linux-x64-2026-12-18-realistic-untrusted-run1.json)
- [Realistic baseline aggregate](baselines/electron-linux-x64-2026-12-18-realistic-5000-aggregate.json)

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
  --json="$PWD/docs/baselines/electron-linux-x64-2026-12-18-realistic-trusted-run1.json"
```

The default input mode remains the legacy trusted-input baseline. For an input-controlled comparison, run the same command with `--input=untrusted`. Both modes execute the shared `apps/desktop/scripts/bench-input.js` implementation. Electron result JSON records the input implementation, first-card observation, input dose/trust split, scroll geometry/movement, frame-interval statistics, thumbnail completeness, previews, and input-validity warnings. In realistic mode, untrusted input also reports active-burst frame timing.

## Required next baseline work

Before production renderer optimization can be called evidence-backed, this baseline still needs:

- renderer profiling/attribution during the realistic browsing scenario, so optimization targets the dominant cost rather than guessing;
- query/filter/search latency at the required sizes;
- cold and warm start to first usable card, including cold pagination/hydration rather than only the pre-warmed grid;
- thumbnail cache cold/warm behavior;
- installer/update artifact measurements;
- a 50,000-Save run on a machine with enough memory;
- macOS and Windows baselines before any cross-platform performance claim.
