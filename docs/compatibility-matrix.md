# Cove webview compatibility matrix

This matrix records measured platform evidence for the Tauri experiment. It is not a feature-parity claim and not yet a performance comparison against Pond.

Status meanings:

- **Pass:** the measured behavior worked in this run.
- **Partial:** the behavior works only with an adaptation or has an important caveat.
- **Fail:** the measured behavior did not work.
- **Untested:** the probe cannot yet answer the question.

## macOS arm64 evidence pass

| Field | Value |
| --- | --- |
| Probe version | 0.1.0 |
| Tauri version | 2.13.0 |
| Platform | macOS arm64 |
| Webview | WKWebView, user agent `AppleWebKit/605.1.15` |
| App origin | `tauri://localhost` |
| Raw reports | [corrected autorun report](../crates/cove-probe/results/macos-aarch64-tauri-2.13.0-2026-12-15.json); [manual file-drop report](../crates/cove-probe/results/macos-aarch64-tauri-2.13.0-2026-12-15-file-drop.json) for native/DOM drop evidence; [initial manual report](../crates/cove-probe/results/macos-aarch64-tauri-2.13.0-2026-12-14.json) only for clipboard-write evidence, because its WebGL 2 and audio playback measurements are superseded |
| Run mode | API, decode, playback, and IPC rows used offscreen autorun in the unsigned packaged release `.app`; use those rows for API and decode evidence only, not visual smoothness, idle footprint, or perceived performance. The file-drop row used a manual visible run in the same packaged `.app` with a real Finder drag of the synthetic `image.png` fixture. |

### Runtime and rendering APIs

| Capability | Status | Evidence and implication |
| --- | --- | --- |
| Web Workers | Pass | A blob worker echoed a message successfully. Ordinary CPU isolation is available. |
| WebGPU adapter | Pass | `navigator.gpu` returned an adapter with Apple vendor/architecture info. |
| WebGPU compute shader | Pass | A small storage-buffer compute shader produced `[2, 4, 6, 8]` as expected. This does not prove model inference performance or dtype coverage. |
| WebGL 1 | Pass | Context creation succeeded. |
| WebGL 2 | Pass | Context creation succeeded when requested on a fresh canvas. The first-pass failure was a probe artifact caused by requesting WebGL 1 and WebGL 2 on the same canvas. |
| `OffscreenCanvas` | Pass | API exists. |
| `createImageBitmap` | Pass | API exists. |
| `ImageDecoder` | Fail | API is unavailable. GIF/frame extraction and some media pipelines need a native or wasm fallback. |
| localStorage | Pass | Write/read succeeded on `tauri://localhost`. |
| sessionStorage | Pass | Write/read succeeded. |
| IndexedDB | Pass | Open, write, read, and delete succeeded. Persistence across restarts is still untested. |
| Cookies | Partial | `navigator.cookieEnabled` was true, but cookie semantics on custom schemes were not tested. Do not depend on them yet. |

### `pond://` custom protocol and media

| Capability | Status | Evidence and implication |
| --- | --- | --- |
| Full custom-protocol fetch | Pass | Both `pond://probe-media/image.png` and `pond://localhost/image.png` returned status 200, the expected 1,873 bytes, and `image/png`. |
| Custom-protocol host preservation | Pass | The Rust handler could distinguish `probe-media` from `localhost`; the diagnostic `x-cove-host` header reached the webview after being exposed through CORS headers. |
| Range fetch | Pass | `Range: bytes=0-31` returned status 206, exactly 32 bytes, `content-range: bytes 0-31/1873`, and `content-length: 32`. |
| Range-seek video playback | Pass for supported codecs | H.264, HEVC, and VP9 videos seeked to 0.5 seconds and then advanced during playback. |
| GIF display/decode | Pass | The animated GIF loaded and decoded. Animation quality and frame timing are not yet measured. |
| JPEG/PNG/WebP display/decode | Pass | All fixtures loaded and decoded at expected dimensions. |
| HEIC display/decode | Pass on macOS | The HEIC fixture loaded at 40 × 80. This is platform evidence only and says nothing about Windows or Linux. |
| Canvas use of ordinary custom-protocol images | Fail by default | Images loaded without CORS mode tainted the canvas. This matches the upstream media-proxy hazard. |
| Canvas use of CORS-mode custom-protocol images | Pass with adaptation | The same images did not taint the canvas when loaded with `crossOrigin="anonymous"` and `access-control-allow-origin: *`. A production adapter must deliberately opt media elements into CORS-safe loading or keep pixel work native. |
| H.264 playback | Pass | `canPlayType` was `probably`; MediaCapabilities reported supported, smooth, and power efficient; real playback advanced. |
| HEVC playback | Pass on this Mac | `canPlayType` was `probably`; MediaCapabilities reported supported, smooth, and power efficient; real playback advanced. Hardware and OS support must not be generalized. |
| VP9 playback | Pass despite contradictory capability data | `canPlayType` was `probably`, MediaCapabilities reported unsupported, but real playback seeked and advanced. Capability APIs alone are insufficient evidence. |
| AV1 playback | Fail | `canPlayType` was empty, MediaCapabilities reported unsupported, and playback timed out even though container metadata could appear. AV1 needs a fallback or transcoding strategy. |
| AAC audio playback | Pass | Metadata loaded and the playback position advanced from 0 to 0.186 seconds during the measurement window. |
| MP3 audio playback | Pass despite contradictory capability data | `canPlayType` was `maybe`, MediaCapabilities reported unsupported, but the playback position advanced from 0 to 0.242 seconds during the measurement window. |

### Service workers, clipboard, and file input

| Capability | Status | Evidence and implication |
| --- | --- | --- |
| Service worker on `tauri://` | Fail | Registration failed because service-worker script URLs must use HTTP or HTTPS. Archive replay cannot rely on the default custom-scheme origin. |
| Service worker on isolated loopback origin | Pass with adaptation | A service worker registered on a random `127.0.0.1` port, controlled the page after reload, and intercepted `sw-ping`. This is a viable archive-replay direction only with per-session tokens, strict CSP, no IPC exposure, and a threat model. |
| Clipboard write text | Pass in manual run | `navigator.clipboard.writeText` succeeded from a click handler in the initial manual report; it was not exercised in offscreen autorun. |
| Clipboard write PNG | Pass in manual run | `navigator.clipboard.write` accepted a generated PNG blob in the initial manual report; it was not exercised in offscreen autorun. |
| Clipboard read | Fail through web API | `readText` and `read` were rejected as not allowed in the current context, even from click handlers. Paste/import parity needs a native Tauri clipboard adapter or plugin-backed bridge. |
| Native file-drop listener registration | Pass | Tauri drag event listeners registered successfully. |
| Actual file drop | Partial with adaptation | A real one-file `image.png` drop produced `tauri://drag-enter`, repeated `tauri://drag-over`, and `tauri://drag-drop`. Enter/drop payloads included one path and a position; over payloads included position only. No DOM `dragenter`, `dragover`, `drop`, or `File` object events fired while Tauri's default drag handler was enabled. Native events are a viable import adapter input, but upstream-style DOM dropzones need a deliberate adapter or hybrid. Disabled-handler DOM behavior, multi-file drops, folder drops, cancellation, and hover feedback remain untested. |
| Rich clipboard formats | Untested | HTML, files, and platform-specific representations were not measured. |

### IPC microbenchmark

These are median round-trip times inside the corrected probe run, measured with millisecond precision over seven iterations per size after one warmup. They are directional only, not a Pond workload benchmark. Small-payload values vary by about a millisecond between runs.

| Payload | JSON invoke | Raw binary invoke |
| --- | ---: | ---: |
| 1 KiB | 1 ms | below 1 ms |
| 64 KiB | 1 ms | below 1 ms |
| 1 MiB | 3 ms | below 1 ms |
| 8 MiB | not measured for JSON | 2 ms |

Implication: binary/raw IPC is materially cheaper at large payload sizes. Narrow queries should still be the default because transport cost is only one part of the data-plane cost.

### Size and idle-memory floor

These measurements are for the almost empty compatibility probe, not Pond. They must not be quoted as a Pond performance win.

| Measurement | Result | Caveat |
| --- | ---: | --- |
| Packaged macOS `.app` size | 5,616,335 bytes, about 5.36 MiB | Unsigned local release bundle measured by file sizes, with the synthetic fixtures included as bundled resources. The executable inside it is 5,534,496 bytes. |
| macOS `.dmg` size | 1,882,639 bytes, about 1.80 MiB | Unsigned local compressed installer image. DMG compression output can vary slightly between otherwise unchanged local builds. This is an empty-probe floor, not a Pond installer projection. |
| Idle physical footprint, main process | 40 MB | macOS `footprint`, visible diagnostic page loaded in the optimized raw executable. |
| Idle physical footprint, WebKit GPU process | 12 MB | Associated process started with the probe. |
| Idle physical footprint, WebContent process | 52 MB | Includes rendering the diagnostic page. |
| Idle physical footprint, Networking process | 6.3 MB | Associated process started with the probe. |
| Approximate idle process total | 110 MB | Addition of macOS `footprint` values is approximate because graphics and shared-memory attribution is not identical across processes. |

The release-binary number is encouraging for installer size, but the memory number proves only the probe floor. The memory rows were captured before the later portability-only fixture-resource and report-path cleanup, so they must be rerun on the exact comparison build before any adoption decision. Pond's real renderer, media thumbnails, models, capture sessions, and data plane can dominate this baseline regardless.

## Pending platform matrix

| Platform | Runtime | Status |
| --- | --- | --- |
| Windows x64 | WebView2/Chromium | Untested |
| Windows arm64 | WebView2/Chromium | Untested |
| Linux x64, X11 | WebKitGTK | Untested |
| Linux x64, Wayland | WebKitGTK | Untested |
| Linux arm64 | WebKitGTK | Untested |
| Intel macOS | WKWebView | Untested |

## Evidence gaps before Phase 2

The first pass does not answer these questions:

1. File-drop parity beyond the first native-event measurement: disabled-handler DOM `File` behavior, multi-file drops, folder drops, cancellation, hover feedback, and integration with upstream-style DOM dropzones.
2. Rich clipboard reads and file/image paste parity through a Tauri-native adapter.
3. Webview teardown and memory reclamation after heavy media use.
4. Storage persistence across restarts.
5. PDF.js and epub.js rendering.
6. Multiwindow behavior and swipe/back navigation.
7. Pond-scale signed installer sizes, updater download bytes, and Electron control measurements. The almost empty probe's unsigned macOS artifacts are recorded above and are not enough.
8. Windows URL shape, WebView2 media behavior, Linux WebKitGTK media behavior, and Linux input behavior.
9. Any comparison against Pond's real Library grid.

## Probe iteration notes

The first implementation and packaging passes exposed measurement traps that are now part of the migration contract:

- Cross-origin response headers existed in Rust but were invisible to fetch until `access-control-expose-headers` included them.
- A loopback service worker could register before it controlled the page. The probe now reloads once inside the isolated loopback origin and verifies an intercepted response rather than mistaking registration for control.
- The first packaging pass used source-checkout fixture paths. The probe now bundles `fixtures/media` as Tauri resources, and the macOS `.app` was verified to contain byte-identical fixture copies before the package sizes above were recorded.
- The first-pass WebGL 2 failure was a measurement artifact: once a canvas has a WebGL 1 context, a WebGL 2 request on the same canvas must fail. The probe now uses separate canvases.
- Treating `play()` resolution as playback success was too weak: AAC and MP3 initially resolved without their positions advancing. The probe now records start/end positions and requires measurable advancement.
- A completely hidden probe window did not execute the offscreen run reliably. Autorun therefore uses a real window positioned far offscreen; it is a repo-native offscreen evidence harness, not a visual or performance proof harness.
- Three unwarmed IPC samples were too noisy for small-payload comparisons. The probe now uses one warmup plus seven measured samples and records min, median, max, and raw samples.
- The first real file drop confirmed that Tauri's default drag handler is not merely a theoretical compatibility concern on macOS: native `tauri://drag-*` events arrived with paths and positions while the DOM dropzone saw no events. Treat native-drop and DOM-drop modes as separate inputs until disabled-handler behavior is measured.
