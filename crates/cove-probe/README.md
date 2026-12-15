# Cove compatibility probe

A small Tauri v2 application that measures the webview capabilities Pond depends on before any migration slice is built. It is a measurement harness, not a product prototype.

The probe currently covers:

- webview origin, user agent, workers, storage, canvas, WebGL, WebGPU, and `ImageDecoder`;
- `pond://` custom-protocol full-file and range requests;
- image decode and canvas tainting with and without CORS mode;
- real audio/video playback and seek behavior for representative fixtures;
- direct custom-scheme service-worker registration and isolated loopback service-worker behavior;
- JSON and raw-binary IPC round trips;
- manual clipboard write/read behavior;
- native Tauri file-drop events beside normal DOM drag events.

## Run

From the repository root:

```bash
cargo run --manifest-path crates/cove-probe/Cargo.toml
```

Press **Run Probe**, exercise the clipboard buttons if clipboard evidence is needed, then press **Save Report**. Reports are written to the probe's platform application-data directory, and the exact path is shown in the status line. Copy or rename a report into `results/` only when curating evidence for commit.

For a non-interactive offscreen evidence run, set `COVE_PROBE_AUTORUN=1`:

```bash
COVE_PROBE_AUTORUN=1 cargo run --manifest-path crates/cove-probe/Cargo.toml
```

Autorun positions the window far offscreen, runs the automated probes, saves a report, and exits. It is useful for API, decode, and playback evidence, but it is not visual proof and must not be used for perceived-performance, animation, or visible-rendering claims. Clipboard buttons and file drops still require a manual run.

Build unsigned macOS bundle artifacts from `crates/cove-probe`:

```bash
pnpm dlx @tauri-apps/cli@2.13.0 build --bundles app,dmg
```

For performance-sensitive macOS evidence, run the packaged release executable rather than the Cargo debug run:

```bash
COVE_PROBE_AUTORUN=1 "target/release/bundle/macos/Cove Compatibility Probe.app/Contents/MacOS/cove-probe"
```

Use the same minor Tauri CLI and crate versions for comparable artifact measurements. Record whether artifacts are unsigned, signed, notarized, compressed, or updater-enabled before comparing sizes. The media fixtures are bundled as Tauri resources so media probes do not depend on the source checkout; source-checkout fixtures are only a development fallback.

The probe is deliberately outside the root Cargo workspace so the lightweight compatibility crates do not inherit the Tauri and webview dependency graph. It has its own lockfile and target directory, and CI checks it separately across macOS, Windows, and Linux. Run its Cargo commands with `--manifest-path crates/cove-probe/Cargo.toml` or from `crates/cove-probe`.

## Evidence rules

- Do not test with a personal Library. The fixtures are synthetic and checked in; see [`fixtures/README.md`](fixtures/README.md).
- Treat one platform result as evidence for that platform only.
- Record exact Tauri, OS, webview, architecture, build profile, packaging mode, and fixture versions with every claim. Use packaged release builds for IPC, packaging, or performance-sensitive evidence; debug runs are smoke evidence only.
- Do not use capability detection alone when a real playback or decode probe can answer the question.
- Record the actual runtime origin in every matrix. On Windows and Android, wry maps custom-protocol URLs to `http://pond.<host>` by default rather than the `pond://<host>` form used on macOS and Linux.
- Timestamped `probe-report-*.json` files under `results/` remain local artifacts. Curated evidence uses explicit platform/version filenames.

## Security boundaries

The probe's custom-protocol handler serves only the checked-in fixture directory and rejects path traversal, but it deliberately sends broad CORS headers so canvas behavior can be measured. Do not copy that policy verbatim into a Library media handler. Production media protocol work still needs scope enforcement, cache-key analysis, and a threat model.

The loopback service-worker fixture binds only to `127.0.0.1`, uses a random port and per-session UUID path, serves a fixed in-memory fixture set, and does not expose Tauri IPC. It exists to measure archive-replay feasibility, not to prescribe the final archive architecture.

## Current evidence

The corrected macOS arm64 evidence run, captured in the unsigned packaged release `.app` through offscreen autorun, is recorded in [`results/macos-aarch64-tauri-2.13.0-2026-12-15.json`](results/macos-aarch64-tauri-2.13.0-2026-12-15.json) and summarized in [`../../docs/compatibility-matrix.md`](../../docs/compatibility-matrix.md). The initial [`2026-12-14 manual report`](results/macos-aarch64-tauri-2.13.0-2026-12-14.json) is retained only for clipboard-write evidence; its WebGL 2 result was a same-canvas measurement artifact, and its audio rows did not prove position advancement.

The supplementary [`2026-12-15 file-drop report`](results/macos-aarch64-tauri-2.13.0-2026-12-15-file-drop.json) records a real one-file drop of the synthetic `image.png` fixture in the packaged release `.app`. Native `tauri://drag-enter`, `tauri://drag-over`, and `tauri://drag-drop` events arrived with path/position payload shape, while the DOM dropzone received no events with Tauri's default drag handler enabled. Disabled-handler DOM behavior, multi-file drops, folder drops, cancellation, and hover feedback remain open manual evidence rows.
