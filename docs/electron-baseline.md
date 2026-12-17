# Upstream Electron baseline

**Status date:** 2026-12-15  
**Evidence scope:** Linux x64 instabox, Pond 2.11.0, Electron 44.4.0, synthetic image benchmark Libraries at 100 and 5,000 Saves.  
**Verdict scope:** baseline evidence only. This is not a Tauri comparison, not full-app parity evidence, and not a macOS/Windows measurement.

This is the first upstream Electron performance baseline for Cove's vertical-slice work. It exists so the Tauri/Rust slice cannot “win” against an imagined or incorrectly configured Electron control.

## Median results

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
- These runs do not measure dropped frames, input latency, cold start to first card, query latency, thumbnail cold/warm cache behavior, installer size, or update size.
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

## Reproduction

Build the upstream Electron reference first, then run the benchmark three times and preserve each output separately:

```bash
pnpm --filter @pond/desktop build
pnpm --filter @pond/desktop bench:libraries -- \
  --sizes=100,5000 \
  --json="$PWD/docs/baselines/electron-linux-x64-2026-12-15-run1.json"
```

Repeat the benchmark command with `run2` and `run3` output names. Do not point the benchmark at a personal Library; the harness creates and deletes its own sandboxed Libraries.

The default input mode remains the legacy trusted-input baseline. For an input-controlled comparison with Cove, run the same command with `--input=untrusted`; both shells then execute the shared `apps/desktop/scripts/bench-input.js` implementation. Electron result JSON records the input implementation, first-card observation, input dose/trust split, scroll geometry/movement, frame-interval statistics, thumbnail completeness, previews, and input-validity warnings.

## Required next baseline work

Before the vertical-slice review, this baseline still needs:

- a Tauri/Rust measurement against the same prepared Library bytes and card ordering on this machine;
- frame timing/dropped-frame measurement or an explicit explanation of why the first slice cannot measure it;
- query/filter/search latency at the required sizes;
- cold and warm start to first usable card;
- thumbnail cache cold/warm behavior;
- installer/update artifact measurements;
- a 50,000-Save run on a machine with enough memory;
- macOS and Windows baselines before any cross-platform performance claim.
