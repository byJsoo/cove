# Cove Shell

Cove Shell is a standalone Tauri/Rust experiment that boots the **unmodified upstream Pond renderer bundle** behind a small injected `window.pond` compatibility adapter.

It exists to answer one narrow question before a larger migration is considered:

> Can the real Pond Library/grid/details surface run accurately enough on a Tauri shell and Rust read-only SQLite plane that performance measurements mean something?

It is not a product shell, not a write-capable port, and not a performance result by itself.

## Current measured scope

As of 2026-12-15, on Linux x64 with Tauri 2.13.0 and WebKitGTK 2.54.3, the shell has booted the unchanged upstream renderer against the preserved six-image synthetic inventory fixture:

- the Library grid rendered six upstream cards;
- all six card thumbnails were served through `pond://` with HTTP 200;
- opening the first image details page rendered the details panel and original image;
- the measured shell covered all 22 distinct boot query operations and, at session level, all six distinct preview query operations in the committed upstream inventory;
- no recorded query, method, media, renderer error, or unhandled rejection failed in the final grid/details reports.

The evidence and caveats are curated in [`../../docs/upstream-renderer-shell.md`](../../docs/upstream-renderer-shell.md). Do not extrapolate product parity or performance from those smoke artifacts.

## Hard boundaries

- Pond Libraries are opened read-only. The SQLite index is opened with `SQLITE_OPEN_READ_ONLY`.
- `settings.setPrefs` updates only an in-memory overlay for renderer compatibility. It does not write `settings.json`, `global.db`, or the index database.
- `pond://` Save media is confined to `<library>/items/<save-id>.info/`; encoded path traversal is rejected. `_meta`, `_excerpts`, and `_video_cache` are read-only Library routes, `_replay` serves only the upstream static asset allowlist, and `_render-card` fails explicitly. Thumbnail query parameters serve existing upstream-compatible cache hits only.
  Cove does not generate thumbnails or write the cache; misses fall back to the source file, matching upstream's generation-failure fallback but not its write-capable derivative pipeline.
- The query plane is a read-only subset. It covers the measured boot/details surface, upstream structured filter compilation for the implemented field/comparator matrix, standalone keyword/FTS search, generalized ordered-ID queries, application settings, recent Libraries, and read-only Save file-path resolution.
- Query-page keyword scopes, manual ordering, random ordering, pinned Saves, extension keyword scope, non-`savedAt` query sorts, writes, capture, sync, inference, multiwindow previews, and most product subsystems are not implemented.
- Empty placeholder answers are used where the boot only needs a correctly shaped empty surface, such as accounts, canvases, fish, excerpts, notifications, and blank-document applications.
- Linux WebKitGTK evidence does not imply macOS WKWebView or Windows WebView2 behavior.

## Building

Rust 1.100.1 is the pinned CI toolchain. Linux builds need the same system packages as the probe:

```bash
sudo apt-get install -y \
  libwebkit2gtk-4.1-dev \
  libgtk-3-dev \
  libayatana-appindicator3-dev \
  librsvg2-dev \
  pkg-config
```

Build the upstream renderer first so `apps/desktop/out/renderer` exists:

```bash
pnpm install
pnpm --filter @pond/desktop build
```

Then check this crate:

```bash
cargo fmt --manifest-path crates/cove-shell/Cargo.toml --check
cargo clippy --manifest-path crates/cove-shell/Cargo.toml --locked --all-targets -- -D warnings
cargo test --manifest-path crates/cove-shell/Cargo.toml --locked
```

The crate is deliberately excluded from the root Cargo workspace, like `cove-probe`, because Tauri has a large platform dependency graph and the shell has its own lockfile. CI covers it through the standalone Tauri matrix in `.github/workflows/rust.yml`.

## Synthetic fixture

Do not point this shell at a personal Library.

One way to create the current small upstream-shaped fixture is to run the inventory harness with sandbox preservation enabled:

```bash
pnpm --filter @pond/desktop build
POND_KEEP_SANDBOX=1 pnpm --filter @pond/desktop inventory:window-pond -- \
  --output=/tmp/window-pond-inventory.json
```

The harness prints `POND_SANDBOX_KEPT <path>`. Inside that sandbox:

- the Library is usually `<sandbox>/home/Pond/My Pond.pond`;
- the index database is under `<sandbox>/app-data/indexes/<library-id>.db`;
- the global database is `<sandbox>/app-data/global.db`.

Read the Library id from `<library>/metadata.json`; do not guess it.

## Running

```bash
cargo run --manifest-path crates/cove-shell/Cargo.toml -- \
  --library-root '/path/to/My Pond.pond' \
  --index-db '/path/to/app-data/indexes/<library-id>.db' \
  --global-db '/path/to/app-data/global.db' \
  --profile-dir '/tmp/cove-shell-profile'
```

Useful measurement arguments:

- `--renderer-root <dir>`: use a different upstream renderer build. The default is `apps/desktop/out/renderer` relative to the repository.
- `--profile-dir <dir>`: isolate WebKit storage. Use a new directory for a fresh-profile measurement and reuse it deliberately for warm-profile measurements. Without this option Tauri uses its default application data directory, so upstream renderer state such as the last route can persist between shell runs.
- `--offscreen`: park the window far offscreen while still leaving it visible to the windowing system. This is useful for API/boot evidence, not for visual or perceived-performance proof.
- `--report-path <file>`: ask the injected adapter to write a JSON boot report containing DOM counts, recorded operations, renderer errors, media requests, and IPC transport observations. The app exits after writing.
- `--report-ms <ms>`: delay before writing the report. The default is 12000 ms.
- `--bench`: run the injected benchmark scenario automation instead of the fixed-time boot report. It settles, measures window-open idle, browses the grid, opens image previews, writes the report, and exits. It requires `--report-path` so completion is observable outside the shell.
- `--bench-events-path <file>`: write newline-delimited scenario boundary markers for the external process-tree sampler. It requires `--bench`.
- `--bench-settle-ms <ms>`, `--bench-window-ms <ms>`, and `--bench-previews <n>`: tune the benchmark timing and preview count. The defaults match the Electron baseline's 20 second settle, 15 second windows, and 12 preview target.

Example evidence run:

```bash
profile="/tmp/cove-shell-profile-$(date +%s)"
DISPLAY=:1 crates/cove-shell/target/debug/cove-shell \
  --library-root '/path/to/My Pond.pond' \
  --index-db '/path/to/app-data/indexes/<library-id>.db' \
  --global-db '/path/to/app-data/global.db' \
  --profile-dir "$profile" \
  --offscreen \
  --report-path /tmp/cove-shell-grid.json \
  --report-ms 12000
```

## Process-tree benchmark

The additive runner is [`apps/desktop/scripts/benchmark-shell.mjs`](../../apps/desktop/scripts/benchmark-shell.mjs), exposed as:

```bash
pnpm --filter @pond/desktop bench:shell -- \
  --sizes=100,5000 \
  --artifact-dir=/tmp/cove-shell-benchmark \
  --json=/tmp/cove-shell-benchmark/result.json
```

Without `--sandbox`, the runner uses the upstream Electron benchmark's `prepare` phase to create each synthetic corpus and deliberately preserves it. `--sandbox=<prepared sandbox>` skips preparation for exactly one `--sizes` value. The runner locates the Library through `metadata.json`, requires the matching `app-data/indexes/<library-id>.db`, passes `global.db` when present, and never deletes the sandbox, profile, logs, boot report, event stream, launch record, or raw process samples.

On Linux the sampler recursively follows the shell's child process tree through `/proc` and sums RSS bytes plus `utime`/`stime` jiffies. Scenario boundaries come from shell-side JSONL markers written before each transition; the runner takes boundary snapshots when it observes those markers and samples memory continuously. `--profile-mode=fresh` uses a newly empty WebKit profile for every measurement, while `--profile-mode=warm` deliberately reuses a stable profile directory (or an explicit `--profile-dir`).

Benchmark input is **not trusted operating-system input**. WebKitGTK does not expose Electron's `sendInputEvent` equivalent to this harness, so Cove uses the shared `apps/desktop/scripts/bench-input.js` implementation: untrusted DOM wheel/mouse/keyboard events plus programmatic `scrollTop` movement. The Electron benchmark can run the same file with `--input=untrusted`, while its default `--input=trusted` mode remains the legacy control. Cove and Electron outputs carry input dose/trust, scroll geometry/movement, frame-interval, blank-thumbnail, first-card, and input-validity telemetry; Cove also surfaces browsing/preview details directly in each scenario object. WebKitGTK offscreen throttling behavior is likewise not guaranteed to match the explicitly unthrottled Chromium baseline.

`window-closed` is reported as skipped: cove-shell currently exits when its last window closes and has no tray/resident or hide-instead-of-exit design. Do not compare the small Rust launcher alone with Electron's closed-window resident tree.

## Implementation map

- `src/main.rs` — CLI, shell state, Tauri window, initialization-script injection, command dispatch, in-memory preferences overlay, operation recording.
- `src/adapter.js` — pre-renderer `window.pond` compatibility adapter, subscription registry, loud unsupported stubs, renderer error capture, boot-report capture, IPC transport tracing, benchmark boundary/telemetry events, and the measured `requestIdleCallback` shim.
- `src/db.rs` — read-only SQLite query plane and upstream wire-shape conversion for the measured boot/details path.
- `src/system_reads.rs` — upstream-shaped application settings, recent-Library, download-default normalization, and confined Save file-path resolution reads.
- `src/db/filters.rs` — upstream structured-filter compiler, value coercion, boolean combinators, and deterministic source/color SQLite functions for the implemented filter field/comparator matrix.
- `src/oracle.rs` and `src/oracle-renderer.js` — shared-matrix oracle capture without and with the real renderer adapter boundary.
- `src/protocol.rs` — `cove-app` renderer asset serving and confined `pond` media serving with MIME types, upstream single-range semantics, special host routing, and read-only thumbnail-cache hits.
- `web/index.html` — placeholder frontend required by Tauri configuration; the shell actually loads the upstream renderer through `cove-app://localhost/`.

## Interpreting operation timings

The boot report records query/method timings so obvious failures and hot spots can be diagnosed. Timings on the six-Save fixture are smoke evidence only. They are not a Library-scale latency benchmark and must not be compared with the Electron baseline.
