# Cove proof checklist

**Status date:** 2026-12-18
**Current evidence:** upstream Electron baseline commit `d5865a1b`, renderer smoke evidence, renderer-boundary oracle matrices, corrected controlled-input/Linux XTest measurements, and Linux x64 shell process-tree measurements linked from this checklist<br>
**Purpose:** keep the experiment legible. This is the operational checklist for deciding whether the Tauri/Rust direction deserves more work.

The detailed contract remains [`docs/tauri-port-spec.md`](tauri-port-spec.md). Raw platform evidence lives in [`docs/compatibility-matrix.md`](compatibility-matrix.md). The focused execution sequence is in [`docs/execution-plan.md`](execution-plan.md). The end-of-cycle evidence review is [`docs/vertical-slice-review.md`](vertical-slice-review.md). The post-vertical-slice production adaptation contract is [`docs/production-adaptation-scope.md`](production-adaptation-scope.md). This checklist is the map; it does not replace those documents.

Status meanings:

- **Done:** proven for the stated scope only.
- **Partial:** some evidence exists, but an important caveat or missing case remains.
- **Open:** not yet proven.
- **Blocked:** cannot currently be measured.
- **Not started:** no meaningful work has begun.

## Current position

**We have passed the upstream-renderer boot smoke test, captured normalized oracle parity for the implemented read/query slice on base and rich synthetic fixtures, and completed the corrected Linux x64 controlled-input/XTest measurement cycle at 100 and 5,000 Saves. The shell-performance verdict is negative for Linux WebKitGTK.**

In plain language: the real upstream renderer can boot in a Tauri shell for the measured image-grid/details path, and the implemented read-only query surface matches the upstream oracle after only explicitly declared normalizations on the captured matrices. That makes the Rust data plane technically credible as experimental or hybrid infrastructure. It is still not a product port, not a tri-platform runtime verdict, and not a write-safe migration. Most importantly, the corrected measurement no longer supports a Tauri/WebKit shell replacement: large-library frame pacing is dramatically worse in WebKitGTK, active CPU is not lower, and the webview/renderer remains the dominant memory cost.

## Production adaptation readiness

The next cycle uses the readiness levels defined in [`production-adaptation-scope.md`](production-adaptation-scope.md). Current status:

| Level | Name | Current status | Evidence position |
| --- | --- | --- | --- |
| L0 | Evidence loop | Done | PR #1 contains the bootable vertical slice, oracle matrices, and process-tree measurements. |
| L1 | Measurement-valid read alpha | Partial, stopped at the shell-viability gate | Corrected controlled-input and Linux XTest evidence now exists for the measured browsing slice. The measurement is valid enough to answer the shell hypothesis, and the answer is negative on Linux WebKitGTK. Media runtime, transport attribution, broader reads, and platform smoke remain unproven. |
| L2 | Controlled write alpha | Not started | Do not begin for a shell-replacement milestone. Any future write design would need a separate hybrid-architecture justification and explicit write approval. |
| L3 | Production beta candidate | Not started | Requires high-traffic product coverage, packaging/updater/platform evidence, realistic scale, and no unsupported silent operations. |
| L4 | Production replacement | Not started | A multi-month parity/explicit-delta program, not an end-of-week claim. |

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
- [x] Implement the minimum query contract with exact IDs, ordering, counts, cursor behavior, revision behavior, and hydrated fields. Renderer-boundary oracle coverage now includes the base 96-scenario matrix and rich 136-scenario matrix; both have zero normalized differences. Exact-only differences are the declared volatile SQLite `revision` counter, so this is scoped normalized parity rather than universal exact equivalence.
- [x] Serve thumbnails/originals through a platform-aware protocol with correct MIME types, caching, CORS behavior, and ranges. Range correctness is unit-tested; runtime video seeking remains open.
- [x] Render enough of the upstream-shaped Library/grid surface for a meaningful comparison.
- [x] Record every renderer compatibility shim and omitted subsystem.

**Current Gate 2 answer:** partial and much stronger. On Linux x64 the unchanged upstream renderer booted in Tauri/WebKitGTK, rendered the upstream grid/details surface, served media through `pond://`, and the implemented query surface reached 96/96 plus 136/136 normalized scenario parity through the real renderer boundary. Structured filters, nonempty queue/tag/folder/view data, standalone keyword/FTS search, generalized ordered-ID queries, notes scopes, split-post fixture rows, folder previews/summaries/metadata, tag groups, non-null raw payload preservation, application settings state, recent-Library state, and Save file-path resolution are now exercised. This is still not product correctness: query-page keyword scopes, manual/random query-page ordering, pins, non-`savedAt` query-page sorts, writes, video runtime behavior, multiplatform boots, and broader product queries remain open.

## Gate 3: real performance comparison

**Status:** Partial  
**Review question:** does the Tauri/Rust slice actually beat equivalent Electron behavior on the same synthetic workload?

- [x] Measure the initial upstream Electron baseline on the same machine with comparable synthetic Libraries. See [`docs/electron-baseline.md`](electron-baseline.md); this is currently Linux x64 evidence at 100 and 5,000 Saves, not the full required matrix.
- [ ] Use comparable windows, card ordering, display scale, power state, thermal state, and settle periods. Window size, corpus, ordering, scale, settle periods, pagination warm-up, smooth scrolling, and input dose are controlled; power/thermal state is not separately controlled. The corrected comparison matrix now has both a shared renderer-input control and a Linux XTest visible-window cross-check.
- [ ] Measure installer/update artifact sizes with required runtime pieces included.
- [ ] Measure cold and warm start to first usable card.
- [x] Measure idle process-tree memory with the window open. Window-closed idle is unsupported in the current shell because closing the last window exits the process; there is no tray/resident mode to compare.
- [ ] Measure scroll peak memory, CPU, dropped frames, and blank visible thumbnails. Peak memory, CPU, frame-interval statistics, input dose/trust, and blank/incomplete thumbnail counts are measured in the corrected matrix. Fine-grained input-to-render latency remains missing.
- [ ] Measure query/filter/search latency at 100, 5,000, and 50,000 Saves.
- [ ] Measure thumbnail cache cold/warm behavior.
- [x] Publish the initial raw benchmark artifacts, medians, environment details, and slice-equivalence caveats. The missing scale/search/frame/artifact measurements remain open above.

**Current Gate 3 answer:** answered for the Linux x64 shell hypothesis, with a negative result. The first matrix was invalidated by lazy pagination, smooth scrolling, native/synthetic double input, and dropped final input turns. The corrected harness warms pagination and geometry, controls smooth scrolling and input dose, records frame/input/thumbnail telemetry, and supports real Linux XTest input. Corrected controlled-input medians at 5,000 Saves show Electron at an 83.4 ms frame p95 versus Cove/WebKitGTK at 482 ms, with broadly similar memory and CPU. A visible-window XTest spot check shows the same direction: Electron 83.4 ms p95 versus Cove 516 ms, while Cove also scrolled less distance. Cove does use less open/idle memory and CPU, but that does not compensate for active renderer responsiveness. Warm repeated-query latency remains the same order of magnitude, so there is no meaningful ordinary-query Rust speedup. The shell-viability gate therefore fails on Linux WebKitGTK. Detailed tables and raw-artifact paths are in [`vertical-slice-review.md`](vertical-slice-review.md). The 50,000-Save, artifact-size, macOS, and Windows measurements remain missing, but they are no longer the blocker for this decision: the Linux evidence is already sufficient to reject shell replacement as the production path.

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

1. Preserve the corrected benchmark/oracle harness as regression infrastructure for the production Electron renderer.
2. Establish realistic-use and stress-use Electron large-library baselines before optimizing; the existing sustained-scroll workload is deliberately extreme.
3. Profile and optimize upstream Electron renderer cost: hydration/page loading, virtualization mount churn, image decode lifetime/cache pressure, blurhash cost, overscan behavior, and main-thread scrolling work.
4. Treat the Rust read/query plane as oracle-validated experimental or possible hybrid infrastructure. Do not expand the Tauri shell or begin write-capable shell work as part of the production-critical path.
5. Reconsider a Tauri/WKWebView shell only if a future macOS visible-window measurement contradicts the Linux WebKitGTK result and the surrounding product architecture still justifies it.

The vertical-slice question now has a sharper answer: **the implemented oracle surface matches closely enough for measurement, but the corrected performance evidence rejects Tauri/WebKit as the production shell path. The correct adaptation is Electron-product optimization plus, at most, selective/hybrid reuse of the Rust data plane.**
