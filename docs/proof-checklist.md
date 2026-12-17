# Cove proof checklist

**Status date:** 2026-12-15  
**Current evidence:** upstream Electron baseline commit `d5865a1b` plus the shell-slice evidence linked from this checklist<br>
**Purpose:** keep the experiment legible. This is the operational checklist for deciding whether the Tauri/Rust direction deserves more work.

The detailed contract remains [`docs/tauri-port-spec.md`](tauri-port-spec.md). Raw platform evidence lives in [`docs/compatibility-matrix.md`](compatibility-matrix.md). The focused execution sequence is in [`docs/execution-plan.md`](execution-plan.md). This checklist is the map; it does not replace those documents.

Status meanings:

- **Done:** proven for the stated scope only.
- **Partial:** some evidence exists, but an important caveat or missing case remains.
- **Open:** not yet proven.
- **Blocked:** cannot currently be measured.
- **Not started:** no meaningful work has begun.

## Current position

**We have passed the first upstream-renderer boot smoke test on Linux x64, but we have not completed vertical-slice correctness or any performance comparison.**

In plain language: the real upstream renderer can boot in a Tauri shell for the measured image-grid/details path. That makes the direction worth measuring. There is still no product port, no performance verdict, no tri-platform runtime verdict, no write-safe migration, and no proof that the Rust query plane matches the upstream oracle exactly.

## Gate 0: repository and measurement contract

**Status:** Done  
**Review question:** do we have an honest public experiment setup instead of a misleading rewrite demo?

- [x] Cove is public again and clearly marked experimental.
- [x] The GPUI-first slice is out of the active workspace and preserved at `archive/gpui-first-slice`.
- [x] The upstream Pond implementation remains in the repository as the behavioral oracle.
- [x] Synthetic fixtures are required; personal Libraries are not benchmark inputs.
- [x] The spec names the null hypothesis, correctness gates, performance gates, and stop conditions.
- [x] The first probe harness and evidence matrix are public.
- [x] The current evidence commit is green in CI.

## Gate 1: webview and platform compatibility

**Status:** Partial  
**Review question:** can the target shells support Pond's foundations, even if some behavior needs adapters?

### Proven on macOS arm64 so far

- [x] `pond://` custom-protocol full-file and exact byte-range requests work for both save-like and localhost-style hosts.
- [x] H.264, HEVC, VP9, AAC, and MP3 real playback positions advance in WKWebView.
- [x] AV1 fails in WKWebView rather than being ambiguous.
- [x] GIF, JPEG, PNG, WebP, and HEIC decode on macOS; HEIC is platform-specific evidence only.
- [x] WebGL 1, WebGL 2, WebGPU adapter/compute, workers, `OffscreenCanvas`, and `createImageBitmap` are available.
- [x] `ImageDecoder` is unavailable.
- [x] Ordinary custom-protocol images taint canvas; deliberate CORS-mode loading avoids that in the probe.
- [x] Direct service workers fail on `tauri://`, while an isolated loopback service worker can register, control a page, and intercept a request.
- [x] Clipboard text/PNG writes work from manual user gestures; clipboard reads fail through the web API and need native handling.
- [x] A real file drop produces native Tauri path/position events while DOM file-drop events do not fire with Tauri's drag handler enabled.
- [x] Large raw-binary IPC round trips are materially cheaper than JSON invoke round trips in the empty probe, as directional evidence only.
- [x] The empty probe artifact floor is small, without being treated as a Pond size projection.

### Still open in the compatibility probe

- [ ] Windows WebView2 runtime matrix, including the real `http://pond.<host>` URL shape, CSP behavior, media playback, and range seeking.
- [ ] Linux WebKitGTK runtime matrix on x64 and arm64, including X11/Wayland differences where relevant.
- [ ] Intel macOS runtime matrix.
- [ ] Storage persistence across app restarts.
- [ ] PDF.js and epub.js smoke rendering.
- [ ] Webview teardown and memory reclamation after media-heavy use.
- [ ] Disabled-handler DOM file-drop behavior, multi-file drops, folder drops, cancellation, hover feedback, and upstream-style dropzone integration.
- [ ] Rich clipboard formats and file/image paste parity through native adapters.
- [ ] Multiwindow behavior, swipe/back navigation, keyboard/mouse back buttons, and window-state behavior.
- [ ] Signed, notarized, updater-enabled packaging behavior.

**Current Gate 1 answer:** promising on macOS arm64 only. Not enough evidence for a tri-platform claim.

Not every open probe item blocks the first vertical slice. File import, rich clipboard, multiwindow behavior, signing, and updater behavior matter before product or platform claims, but they do not need to delay learning whether a read-only Pond-shaped macOS slice can win. Windows and Linux runtime evidence is still required before any tri-platform claim.

## Gate 2: read-only vertical slice correctness

**Status:** Partial<br>
**Review question:** can a small upstream-shaped Pond surface run on Tauri/Rust accurately enough that its measurements mean something?

- [x] Inventory the exact `window.pond` operations needed for the first read-only slice. See [`docs/window-pond-inventory.md`](window-pond-inventory.md).
- [x] Try to boot the real upstream renderer bundle in the Tauri shell, or document precisely why that is impractical. See [`docs/upstream-renderer-shell.md`](upstream-renderer-shell.md).
- [x] Implement the minimum preload compatibility adapter; unsupported operations must fail loudly.
- [x] Open a deterministic synthetic Library read-only through Rust.
- [ ] Implement the minimum query contract with exact IDs, ordering, counts, cursor behavior, revision behavior, and hydrated fields. The narrow boot path is implemented and unit-tested, but upstream-oracle payload equivalence is not yet proven.
- [x] Serve thumbnails/originals through a platform-aware protocol with correct MIME types, caching, CORS behavior, and ranges. Range correctness is unit-tested; runtime video seeking remains open.
- [x] Render enough of the upstream-shaped Library/grid surface for a meaningful comparison.
- [x] Record every renderer compatibility shim and omitted subsystem.

**Current Gate 2 answer:** partial and promising. On Linux x64 the unchanged upstream renderer booted in Tauri/WebKitGTK, rendered the six-card upstream grid, served all six thumbnails through `pond://`, opened one image details page, covered all 22 distinct boot query names and all six distinct preview query names at session level, and recorded no failures. This is smoke correctness only. Exact payload equivalence, broader query semantics, media-range runtime behavior, multiplatform boots, and scale evidence remain open.

## Gate 3: real performance comparison

**Status:** Partial  
**Review question:** does the Tauri/Rust slice actually beat equivalent Electron behavior on the same synthetic workload?

- [x] Measure the initial upstream Electron baseline on the same machine with comparable synthetic Libraries. See [`docs/electron-baseline.md`](electron-baseline.md); this is currently Linux x64 evidence at 100 and 5,000 Saves, not the full required matrix.
- [ ] Use comparable windows, card ordering, display scale, power state, thermal state, and settle periods.
- [ ] Measure installer/update artifact sizes with required runtime pieces included.
- [ ] Measure cold and warm start to first usable card.
- [ ] Measure idle process-tree memory with the window open and closed.
- [ ] Measure scroll peak memory, CPU, dropped frames, and blank visible thumbnails.
- [ ] Measure query/filter/search latency at 100, 5,000, and 50,000 Saves.
- [ ] Measure thumbnail cache cold/warm behavior.
- [x] Publish the initial raw benchmark artifacts, medians, environment details, and slice-equivalence caveats. The missing scale/search/frame/artifact measurements remain open above.

**Current Gate 3 answer:** partially evidenced but still unknown. The initial Linux x64 Electron baseline is real and published; there is no Tauri/Rust slice performance measurement yet, and the 50,000-Save, query-latency, startup, frame-timing, thumbnail-cache, artifact-size, macOS, and Windows measurements remain missing. The small empty probe is still not evidence that Pond-in-Tauri will be lighter or smoother.

## Gate 4: correctness, quality, and data safety

**Status:** Open  
**Review question:** does Cove preserve Pond behavior and media quality exactly enough to trust it?

- [ ] Original file SHA-256 hashes remain identical before and after every operation.
- [ ] SQLite query results match the upstream oracle exactly for the fixture corpus.
- [ ] Migrations, indexes, triggers, transaction behavior, journal recovery, and shutdown behavior match before any write-capable milestone.
- [ ] Derived thumbnails match dimensions, orientation, alpha, animation behavior, color behavior, and perceptual quality expectations.
- [ ] Video start, pause, seek, poster, duration, audio sync, and frame-copy behavior match the upstream matrix or fail explicitly.
- [ ] Search/FTS/filter/ranking behavior matches the oracle within documented tolerance.
- [ ] Keyboard navigation, focus order, labels, and screen-reader semantics are not regressed.
- [ ] Custom protocols cannot escape their intended Library scope; loopback servers remain loopback-only and tokenized.

**Current Gate 4 answer:** unknown. Read-only scaffolding exists, but compatibility is not yet proven.

## Gate 5: shipping and platform integration

**Status:** Not started  
**Review question:** can this ship as a real tri-platform desktop product rather than a local demo?

- [ ] macOS signing and notarization.
- [ ] macOS titlebar, menu, dock, close-to-dock, vibrancy/traffic-light, and embedded-extension behavior.
- [ ] Windows installer, signing plan, WebView2 bootstrapper behavior, open-with integration, clipboard, and file-drop integration.
- [ ] Linux deb/AppImage or chosen package formats, x64/arm64 runners, desktop integration, and media dependencies.
- [ ] Updater signing, manifest validation, update artifact sizes, and test-channel behavior.
- [ ] Native messaging host compatibility for browser capture.
- [ ] Keychain-backed secrets, global shortcuts, tray, and window-state restoration.

**Current Gate 5 answer:** unknown. Compile-only CI is not shipping evidence.

## Gate 6: expansion subsystems

**Status:** Not started  
**Review question:** can the heavy parts of Pond be represented honestly without hiding their cost?

- [ ] Write-capable core alpha on copies only, with upstream round-trip validation.
- [ ] Capture/harvest proof, isolated as a bounded browser helper if Chromium is required.
- [ ] Inference proof with measurable model memory startup/eviction behavior.
- [ ] Archive replay proof with a threat model.
- [ ] Agent provider sidecar or replacement strategy.
- [ ] Background ingest/sync memory and shutdown behavior.

**Current Gate 6 answer:** unknown. These must not be quietly omitted from a parity or memory claim.

## Review sessions

The experiment should stop and review with the user at these points rather than drifting:

1. **Probe review:** after the critical macOS gaps plus real Windows and Linux runtime matrices exist. Decision: continue shell work, adapt scope, or stop because platform behavior is incompatible.
2. **Vertical-slice review:** after Gate 2 correctness and Gate 3 measurements exist. This is the main go/no-go review. Decision: continue Tauri, reuse only the Rust core, hybridize, or stop.
3. **Shipping review:** after packaging, signing, updater, and platform integration evidence exists. Decision: whether the product can plausibly ship tri-platform.
4. **Expansion review:** before write-capable, capture, inference, archive, or Agent investment. Decision: which subsystems deserve bounded helpers, native ports, or explicit exclusion.

Every review should inspect raw evidence, compare it with the gates in the spec, classify each item as pass/adapt/fail/unknown, and publish the decision rather than letting positive isolated results blur into a product claim.

## Immediate next actions

1. Build an upstream-oracle response diff for the query operations already implemented by [`crates/cove-shell`](../crates/cove-shell/README.md); payload equivalence must come before performance interpretation.
2. Measure the shell process tree on the same 100/5,000-Save image-grid corpora and methodology used for the Electron baseline, with controlled fresh/warm WebKit profiles.
3. Implement only the additional query semantics needed by those benchmark paths, especially exact structured filters, keywords, manual ordering, and pinned Saves.
4. Exercise real video range playback through the upstream renderer rather than relying only on protocol unit tests.
5. Boot the same upstream renderer shell on macOS/WKWebView and Windows/WebView2 before making any tri-platform claim.
6. Fill remaining probe gaps when they block the slice or when they are cheap to measure.

The immediate critical path is still the vertical slice, but the question has sharpened: **can the shell match the oracle closely enough, and does its process tree actually win when both shells render the same controlled Library?**
