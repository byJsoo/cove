# Cove Tauri migration spec

**Status:** proposed measurement experiment, not a rewrite proposal  
**Audience:** Raphaël, Pond contributors, and anyone evaluating Cove  
**Upstream baseline:** [`raphaelsalaja/pond@e86cb6e4`](https://github.com/raphaelsalaja/pond/commit/e86cb6e4d2533198190d7e5c15e20e02654da0cd), current `main` after v2.11.0 on 2026-12-14  
**Experiment repository:** [`byJsoo/cove`](https://github.com/byJsoo/cove)

## 1. Executive position

Cove should test whether a **Tauri shell plus a Rust data plane** can make Pond meaningfully smaller, lighter, and smoother without changing what a Save means, degrading media quality, or rewriting Pond's interface.

This is not a claim that Tauri automatically beats Electron. Upstream already reached the correct negative conclusion for a shell-only port. Plan 009, now removed from upstream docs but preserved in git history, says:

> Tauri or another webview shell keeps the React UI, swaps Chromium for the OS webview and Node for Rust. It saves the bundled Chromium and some memory, but WebKitGTK on Linux and WKWebView behave differently from Chromium, and harvest still needs a real browser engine per Account. It has Option A's backend rewrite cost without its rendering win. Not recommended.

That objection stands as the null hypothesis. Cove exists to test a stricter version of the idea:

1. Keep Pond's React interface rather than rewriting it.
2. Move the data plane and heavy local work into Rust rather than merely swapping the shell.
3. Serve media bytes through native protocol handlers rather than JSON IPC.
4. Treat browser automation, inference, and other heavy subsystems as bounded workers rather than permanent residents.
5. Measure every claim against the same synthetic Libraries and stop when the evidence fails.

If Tauri does not win on the agreed measurements, the correct outcome is to stop the port and feed any reusable Rust-core and benchmark results back upstream. Cove must never become a demand that Pond freeze feature work or accept a giant parity rewrite.

Use [`docs/proof-checklist.md`](proof-checklist.md) as the concise operational map of what must be proven and when review decisions happen. This spec remains the detailed contract; the checklist is the high-level status and review surface.

## 2. What success means

The user's product requirement is simple:

- the app and updates are smaller;
- memory and CPU use are lower;
- interaction feels smoother;
- Saves and media do not lose quality;
- macOS, Windows, and Linux remain supported.

For Raphaël, the bar has to be more precise:

| Requirement | Meaning in this spec |
| --- | --- |
| Smaller app | Signed installer artifacts are materially smaller on all three desktop platforms, after required media/native dependencies are included. |
| Smaller updates | The normal update download is materially smaller. Tauri's stock updater downloads the full installer, so installer size still matters. Delta updates are optional later work, not a baseline assumption. |
| Lower memory | Total process-tree memory, including WebKit helper processes and workers, is lower for the same Library and scenario. Never measure only the small Rust launcher process. |
| Lower CPU | CPU is lower for the same scroll/query/background workload, measured as a share of one core. |
| Smoother | Equal or fewer dropped frames, fewer long tasks, equal or faster first usable paint, and no blank thumbnail regions in the benchmark grid. |
| No quality loss | Original bytes are untouched, derived media is visually equivalent, metadata and search behavior match, and the Library remains readable by upstream Pond. |
| Tri-platform | macOS arm64/x64, Windows x64, Linux x64/arm64 build and pass the same compatibility gates. Windows arm64 can remain explicitly out of scope because upstream does not support it yet. |

## 3. Why revisit this after the GPUI spike

The GPUI spike was valuable because it proved what a custom native renderer can do. It also proved why Pond should not rewrite itself into GPUI today.

From [`apps/desktop/scripts/spikes/gpui-grid/README.md`](../apps/desktop/scripts/spikes/gpui-grid/README.md):

| 10,000 Saves on the tested M4 Max | Electron whole app | Electron renderer + GPU | GPUI prototype |
| --- | ---: | ---: | ---: |
| Idle footprint | 441 MB | 319-320 MB | 127-128 MB |
| Peak footprint, 8,000 px/s scroll | 1,907-1,964 MB | 1,770-1,828 MB | 660-681 MB |
| Dropped frames, 8,000 px/s scroll | 2.5-3.6%, with one worse pass | not split by process | 0% |

At 50,000 Saves, GPUI idle footprint was 157-158 MB against 632-779 MB for the whole Electron app and 325-326 MB for renderer plus GPU. Those are real numbers. They are also numbers for the easiest screen to port, on one fast Mac, with no accessibility, editor, Canvas, PDF, EPUB, video, harvest, or feature-parity burden.

The correct lesson is not "never touch native." The correct lesson is:

- a custom renderer has the highest performance ceiling and the highest parity cost;
- Tauri has a lower ceiling because the interface remains browser-rendered;
- the Rust data plane is valuable in either architecture;
- a Tauri experiment is only worth doing if it attacks the data plane and media pipeline, not just the shell.

The GPUI record also recommends a cheaper competitor to this experiment: trace and reduce Electron's grid GPU memory in place. Cove must not compare itself only against an intentionally frozen, untuned Electron baseline. If exact-size thumbnails, smaller caches, raster tuning, or image lifetime fixes can produce most of the win inside Electron, that is the better upstream outcome. Cove's results need to separate **shell advantage** from **media/cache discipline that would also help Electron**.

## 4. Current upstream facts that shape the experiment

These measurements are inventory, not criticism. They define the compatibility burden.

### 4.1 Scale of the existing application

At the upstream baseline, approximate non-test TypeScript line counts are:

| Area | Approximate lines | Notes |
| --- | ---: | --- |
| `apps/desktop/src/renderer/src` | 173,000 | React UI, viewers, editor, Canvas, inference client, media UI |
| `apps/desktop/src/main` | 157,000 | SQLite, ingest, Sources, capture, updater, windows, protocol, Agent |
| `apps/desktop/src/preload` | 1,600 | 10 preload surfaces |
| `apps/desktop/src/shared` | 12,100 | Contracts and cross-process types |
| `packages/schema/src` | 7,700 | Shared domain schemas and query/filter definitions |
| `packages/ui/src` | 19,700 | Pond UI primitives |

The typed query/IPC contract inventory contains roughly **440 operations across roughly 45 top-level groups**, depending on whether secondary preload surfaces are counted with the main query interface. The largest groups are `saves` with about 131, `folders` with 27, `agent` with 24, and `library` with 24. A full parity port is therefore a multi-month program, not a shell swap.

### 4.2 Heavy subsystems

Approximate non-test line counts in main:

| Subsystem | Approximate lines | Migration implication |
| --- | ---: | --- |
| `core/refresh` | 32,300 | Source harvest/sync logic. Browser-bound and network-bound. Do not port first. |
| `core/pipeline` | 16,700 | Ingest orchestration. Correctness-critical. Defer writes. |
| `core/agent` | 10,700 | TypeScript AI SDK ecosystem. Keep in TypeScript or a sidecar. |
| `core/memory` | 3,400 | Fish memory indexing and retrieval. Later. |
| `core/duplicates` | 2,200 | Pure, CPU-heavy, already proven suitable for Rust. |
| `core/library-sync` | 1,400 | Encrypted Library sync client orchestration. New upstream surface. Defer. |
| `core/capture` | 1,100 | Source-specific capture inputs. Browser-bound. |

Upstream now also includes the encrypted Library sync engine, a hosted Pond Sync service, and a rapidly evolving native iOS app. Cove must pin a baseline and expect upstream drift. The desktop shell experiment is not the center of upstream's current product direction.

### 4.3 Package size evidence

Pond v2.11.0 release artifact sizes are:

| Artifact | Size |
| --- | ---: |
| macOS arm64 dmg | 206.2 MB |
| macOS x64 dmg | 214.9 MB |
| Windows x64 exe | 182.5 MB |
| Linux x64 AppImage | 230.1 MB |
| Linux x64 deb | 184.3 MB |
| Linux arm64 AppImage | 216.6 MB |
| Linux arm64 deb | 165.1 MB |

A small real Tauri macOS app the user already owns, Geoid, publishes a universal dmg of about 17 MB. That comparison proves the shell overhead difference is real. It does not prove Cove can reach 17 MB, because Pond ships FFmpeg, image codecs, SQLite extensions, model-adjacent native code, platform extensions, and possibly browser helpers. Cove's target must be measured after those dependencies are included.

### 4.4 Memory evidence

Plan 009 recorded Electron 44 idle medians:

| Platform | Scenario | Main | Renderer | GPU | Utility | Total |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| macOS arm64 | idle, window open | 395 MB | 194 MB | 92 MB | 47 MB | 736 MB |
| macOS arm64 | window closed | 396 MB | 0 MB | 94 MB | 47 MB | 536 MB |
| Windows x64 | idle, window open | 163 MB | 189 MB | 72 MB | 50 MB | 476 MB |
| Ubuntu x64 | idle, window open | 297 MB | 334 MB | 182 MB | 93 MB | 906 MB |

Two implications matter:

1. Main-process memory is a major target, so Rust can help even if the webview remains expensive.
2. Renderer plus GPU memory remains large, so Tauri cannot promise GPUI-like grid numbers while reusing the DOM interface.

### 4.5 Runtime platform facts

Tauri uses different web engines per platform:

| Platform | Engine | Consequence |
| --- | --- | --- |
| macOS | WKWebView | No bundled Chromium, but feature support depends on the user's macOS/WebKit version. |
| Windows | WebView2 | Chromium-based and modern, but memory behavior may resemble Chromium. The main win is removing Electron/Node, not replacing the engine. |
| Linux | WebKitGTK | Highest compatibility and media risk. Tauri maintainers themselves warn that WebKitGTK is not a good target for serious Linux applications without careful testing. |

Tauri documents a broad floor of macOS 10.15+, Windows 7+, and Linux distributions with WebKitGTK 4.1. That floor is not a product-support commitment for Cove. Modern media, WebGPU, service-worker, and rendering behavior depends on the actual runtime version. Cove should inherit Pond's practical support matrix, use Ubuntu 22.04 or Debian 12 as the Linux build baseline, and decide the macOS floor only after feature probes rather than pretending every supported WebKit version is equivalent.

Tauri's own AppImage documentation says bundling dependencies can move an AppImage from the small single-digit MB range to 70 MB or more. Audio/video playback needs `bundleMediaFramework`, which copies additional GStreamer files into the AppImage. Linux size and media claims therefore need separate evidence rather than extrapolation from macOS.

### 4.6 Data compatibility constraints

The database is not an implementation detail Cove can approximate:

- [`packages/schema/src/db.ts`](../packages/schema/src/db.ts) is about 680 lines. The `saves` table carries source identity, file metadata, media/camera metadata, hashes, blurhashes, captions, OCR, transcripts, embeddings, aesthetic/sensitive metadata, edit state, color, Inbox state, and timestamps.
- Filter compilation is split across `packages/schema/src/filters`, with `to-sql.ts` plus field modules. Query shape, ordering, null behavior, and cursor behavior are compatibility surfaces.
- [`apps/desktop/src/main/database/migrations.ts`](../apps/desktop/src/main/database/migrations.ts) is about 595 lines, with another 409 lines of migration tests. [`lifecycle.ts`](../apps/desktop/src/main/database/lifecycle.ts) owns startup/shutdown behavior.
- The Library database uses WAL, `synchronous=NORMAL`, foreign keys, memory temporary storage, a 256 MB mmap, a 5 second busy timeout, a 16 MiB Library page cache (2 MiB for the global database), WAL autocheckpointing, analysis limits, and SQLite `optimize` flags. Rusqlite's bundled SQLite does not automatically reproduce extension loading or every operational behavior.
- `saves_fts` is FTS5 with `porter unicode61`, driven by triggers over both `saves` and `save_document_text`. Migrations detect older trigger layouts and rebuild the index. Exact trigger behavior affects search results.
- Vector search uses sqlite-vec `vec0` tables plus `vec_meta`. Upstream also has a fast path that reads sqlite-vec 0.1 shadow tables directly, measured at about 236 ms against 5.7 s for 100,000 rows. That fast path is layout-dependent and must be treated as a versioned compatibility contract.

This is why "open the SQLite file" is not enough. Cove's read path can start read-only, but write-capable work requires the full migration, trigger, transaction, recovery, and extension matrix.

## 5. Target architecture

The target is not Electron-with-a-different-badge. It is a small webview face over a disciplined native core.

```text
React interface, visually upstream Pond
  |
  | narrow typed commands and events
  v
cove-bridge
  |
  v
cove-core, Rust
  |-- SQLite read/write model, queries, filters, FTS, vector access
  |-- Library scan, reconcile, integrity, duplicate engine
  |-- thumbnails, metadata, fingerprints, cache budgets
  |-- protocol handler for original and derived media bytes
  |-- updater, platform services, keychain, native host
  |
  +-- bounded media workers
  +-- bounded inference worker
  +-- temporary Chromium capture engine
```

### 5.1 Architecture rules

1. **The interface stays upstream-shaped.** Cove does not invent a replacement product UI. Where a slice renders Pond UI, it uses upstream screens, tokens, components, copy, interaction, and motion as the specification.
2. **Rust owns hot local work.** SQLite, scanning, hashing, filters, vector access, thumbnails, metadata, fingerprints, and cache enforcement belong behind native interfaces.
3. **The webview receives narrow data.** Do not serialize whole Save graphs for invisible rows. The first grid contract should carry only the fields a card needs.
4. **Media bytes never cross JSON IPC.** Use a custom protocol or scoped localhost endpoint with range support. Tauri invoke responses are for control messages, not video or large image bytes.
5. **Heavy helpers are disposable.** Capture Chromium, inference, transcoding, and archive replay should start on demand, have memory ceilings, exit when idle, and be restartable.
6. **Writes are forbidden until compatibility is proven.** Early slices open synthetic Libraries read-only. No personal Library is ever a benchmark input.
7. **Upstream compatibility is a contract.** `info.json` schema v4, `organization.json`, SQLite semantics, transaction recovery, file naming, sync behavior, and shutdown behavior are compatibility surfaces.
8. **Every phase has a stop condition.** A failed measurement is a successful experiment because it prevents a bad migration.

## 6. Feature-surface disposition

### 6.1 Stay in the React/webview layer initially

These areas are expensive to rewrite and are not the primary performance bottleneck:

- Library navigation and layout composition;
- settings and ordinary forms;
- Notes and the Lexical editor;
- Canvas and xyflow;
- PDF and EPUB viewers;
- Fish chat presentation;
- keyboard, focus, accessibility, menus inside the interface;
- Save inspector and ordinary DOM cards.

They may still need renderer performance work, but that work is shell-independent: virtualization, smaller payloads, lazy loading, releasing object URLs, simpler layers, and bounded cache lifetime.

### 6.2 Move to Rust early

These are narrow, testable, CPU-bound, or main-thread-blocking:

| Area | Why it belongs in Rust | Compatibility oracle |
| --- | --- | --- |
| SQLite read path | Removes synchronous main-thread blocking and enables connection pooling | Existing query and sidebar-count tests plus a SQL fixture corpus |
| Filter execution | Shared schema is only about 1,000 lines of filter logic, small enough to port exactly | Same query plans and same result ordering as upstream |
| FTS and counts | Hot Library operations | Existing query tests and benchmark fixture results |
| Startup scan/reconcile | Parallel filesystem walk and bulk index comparison | Synthetic mutation fixtures and upstream scan tests |
| Duplicate engine/fingerprints | Pure CPU work with an existing Rust proof | `native-engine` fixtures and exact pair/group equality |
| Thumbnail generation/cache | Largest memory lever when exact sizes and budgets are enforced | Dimension, format, timing, and visual-diff fixtures |
| Metadata extraction | ffprobe/ffmpeg orchestration and parsing | Existing metadata fixtures |
| Vector access | Binary `f32` access, sqlite-vec integration, no JSON parsing | Existing vector fixtures and distance equality |
| Library integrity/storage walks | Parallel hashing and filesystem traversal | Existing health/integrity fixtures |

### 6.3 Keep in TypeScript or defer

These are ecosystem-heavy, correctness-critical, or poor Rust-port candidates:

| Area | Reason |
| --- | --- |
| Agent provider clients, MCP, AI SDK adapters | The useful ecosystem is TypeScript. A rewrite adds risk without attacking Pond's hottest path. |
| Ingest pipeline orchestration | Correctness-critical, heavily tested, and mostly I/O policy. Move only after the read path and media plane are proven. |
| Source sync and harvest adapters | Browser-bound and network-bound. Rust does not make site compatibility easier. |
| Share Page/Share Link generation | Important but not a performance hot path. Port after core write parity. |
| Pond Sync client/server protocol | New upstream surface. Pin as a compatibility contract and defer until desktop fundamentals are proven. |

### 6.4 Isolate in a browser engine or worker

Some features should remain Chromium-shaped even in a Tauri architecture:

- Source harvest/sync, because Pond depends on real signed-in site behavior, cookies, request interception, and SPA internals;
- archive replay, because wabac.js is service-worker based and WebKit does not register service workers from custom schemes;
- optional playback fallback for codecs the platform webview cannot decode;
- any capture path that requires Chromium-specific devtools behavior.

The strategic choice is not "Chromium or no Chromium." It is **permanent Chromium shell versus temporary Chromium power tool**. A capture engine may exist while sync runs and then disappear. That preserves the idle-memory benefit without pretending browser automation is portable.

### 6.5 Native platform adapters

Tauri must reproduce or deliberately replace these Electron capabilities:

| Electron surface | Tauri/native direction | Risk |
| --- | --- | --- |
| `pond://` privileged protocol, range media, thumbnail hosts | Rust URI scheme handlers using streaming responses; Linux media needs explicit GStreamer validation | High |
| `window.pond` preload API | TypeScript adapter over Tauri invoke/events/channels | High because the surface is large |
| MessageChannel agent streaming | Tauri `Channel` or event stream; binary payloads only where needed | Medium |
| Drag file paths through `webUtils.getPathForFile` | Tauri has a hard interaction tradeoff: native drag events expose absolute paths but suppress DOM drag/drop events, while disabling native handling restores DOM events but loses paths. The adapter must preserve hover affordances and paths together. | High |
| `safeStorage` | `keyring` crate with platform backends | Low |
| Dialogs, shell open, window state, menus, tray | Tauri plugins/native Rust | Low to medium |
| Global shortcuts | Tauri global shortcut plugin or native adapter | Medium |
| macOS swipe back/forward and mouse X1/X2 | Process-level `NSEvent` monitor in Rust; WKWebView does not receive the Electron behavior automatically | Medium |
| `.appex` extensions in `Contents/PlugIns` | Tauri bundle resources plus nested code signing validation | High packaging risk |
| `pond-native-host` socket/pipe | Keep the existing C host and reimplement the local framed JSON server in Rust | Medium |
| Auto-update | Tauri updater with signed artifacts; full-package downloads by default | Medium |
| Deep links/protocol registration | Tauri deep-link plugin and installer registration | Medium |
| Rich clipboard formats/files | Pond copies real file references through `text/uri-list`, reads copied files, and writes PNG image data. The official clipboard plugin covers text, HTML, and images but not the full file-reference/RTF matrix uniformly, so this needs a dedicated native spike or carefully audited third-party plugin. | High |

## 7. Portability risk register

Severity means damage to the migration thesis if unresolved. Probability means likelihood the risk materializes.

| Risk | Severity | Probability | Evidence | Mitigation and gate |
| --- | --- | --- | --- | --- |
| Linux WebKitGTK fragmentation | Critical | High | Tauri uses WebKitGTK on Linux; upstream Linux Electron baseline is already worst at 906 MB idle; Tauri maintainers openly warn about WebKitGTK for serious Linux apps | Dedicated Linux probe before any product slice. Test Ubuntu 22.04/24.04, Fedora, X11, Wayland, software GL. Stop or mark Linux unsupported if parity is impossible. |
| Media over custom schemes on Linux | Critical | High | WebKitGTK/GStreamer rejects non-http(s) media schemes in some versions; Tauri 2.13 added a GStreamer plugin path but it depends on packaging and environment | Probe `asset://` and `pond://` with mp4/webm/range requests. Decide asset protocol, custom protocol, or loopback server before building the media plane. |
| Pond's media URL grammar is not portable across Tauri platforms | Critical | High | Pond renders URLs such as `pond://<save-id>/<file>`. Tauri serves custom protocols as `{scheme}://localhost` on macOS/Linux but `http(s)://{scheme}.localhost` on Windows/Android, so merely registering a `pond` scheme does not prove the existing URLs work everywhere. | The first probe must test the exact Save-id-host URL shape, not only a static asset. Expect to introduce a platform-aware media URL builder in upstream-shaped renderer code. Validate MIME, range seeking, CSP, cache keys, canvas tainting, and cross-origin behavior. |
| Service workers do not register on custom schemes in WKWebView | Critical for archives | High | Tauri issue `#13031` and WebKit bug `206741`; `serviceWorker.register()` requires HTTP/HTTPS | Keep archive replay out of the first slice. Later use an isolated loopback origin with a random port, tokenized URLs, strict CSP, and no remote IPC exposure, or keep a Chromium helper. |
| AV1/VP9/WebM support differs by OS and chip | High | High | Safari AV1 depends on hardware decode; Chromium ships software decoders. Linux depends on GStreamer plugins. | Build a codec matrix from real sample files. Never alter original bytes. If playback is unsupported, use a derived proxy or native/ffmpeg-backed fallback while preserving the original. |
| WebGPU is not uniformly available | High for inference | High | WKWebView and Linux WebKitGTK do not provide Chromium-equivalent WebGPU coverage | Do not base inference on renderer WebGPU. Move inference to native ONNX Runtime or keep it in an isolated worker with feature detection. |
| `ImageDecoder` is absent from stable Safari | Medium | High | GIF loop editing uses `ImageDecoder`; current stable Safari support is absent or only emerging | Probe first. If absent, implement GIF frame decoding in Rust or accept a reduced feature in the slice, explicitly marked as not parity. |
| File-drop interaction cannot be replicated directly | High | High | Tauri's native file-drop events expose absolute paths but suppress DOM drag events. Disabling native handling restores DOM drag events but loses filesystem paths. Pond needs both paths and polished drop feedback. | Prototype the adapter before import is in scope. Measure hover state, multi-file drops, folder drops, cancellation, and interaction with existing DOM dropzones. Do not accept a visibly degraded interaction. |
| Rich clipboard parity is incomplete in the official plugin | High | Medium | Pond writes `text/uri-list` file references and PNG clipboard items and reads copied files/images. Official Tauri clipboard coverage is narrower than Electron's `ClipboardItem` behavior. | Spike custom platform clipboard code or a carefully audited plugin. Verify copy file, copy image, paste file, paste image, and paste URL behavior in Finder/Explorer/Nautilus and major target apps. |
| Windows memory win may be modest | Medium | Medium | WebView2 is Chromium, so the renderer engine remains Chromium-shaped | Compare process-tree memory rather than claiming a web engine win. Windows success may come mostly from removing Node/Electron and moving the data plane to Rust. |
| Multiwebview is unstable | Medium | Medium | Tauri child webviews require the `unstable` cargo feature and do not match Electron `<webview>` | Do not depend on multiwebview for the first slice. Archive viewer is deferred. If needed later, evaluate iframe plus loopback origin first. |
| Linux package size may not shrink enough | Medium | Medium | AppImages can grow to 70+ MB once WebKitGTK/GStreamer dependencies are bundled | Measure deb and AppImage separately. Do not use macOS dmg size as evidence for Linux. |
| IPC serialization can erase the Rust win | High | Medium | Tauri invoke payloads are convenient but can copy and serialize large objects. Pond's current bottleneck is often transport rather than SQL. | Benchmark narrow pages, compact rows, binary channels, and protocol streaming in the first slice. Media bytes and large embeddings never cross JSON invoke. |
| sqlite-vec packaging is unproven in Rust | High for search | Medium | Upstream's fast vector path depends on sqlite-vec 0.1 shadow-table layout. A bundled rusqlite SQLite does not automatically provide the extension. | Static-link or load sqlite-vec reproducibly on every target and validate vector fixtures byte-for-byte where possible. If this fails, keep vector search in a temporary isolated compatibility worker rather than silently changing ranking. |
| libvips packaging in Rust is nontrivial | High | Medium | Pond's format coverage depends on sharp/libvips. Pure Rust `image` does not cover HEIC/RAW/PSD-equivalent breadth. | Spike a libvips FFI or reuse proven prebuilt native libraries legally and reproducibly. If format coverage regresses, stop the media migration. |
| ONNX inference is more than model loading | High | Medium | transformers.js handles tokenization, preprocessing, generation, quantized dtypes, and model-specific postprocessing | Treat inference as its own milestone. First validate EmbeddingGemma or CLIP, not Florence generation. Keep a TypeScript/native-worker fallback. |
| ONNX Runtime prebuilts may not fit every supported machine | Medium | Medium | `ort` prebuilt x86-64 binaries generally expect x86-64-v3/Haswell-or-newer, Linux binaries carry libc++ constraints, and CoreML/DirectML packaging differs by OS | Test Intel Mac and Linux x64 explicitly. Use CPU feature detection, a compatible build, or a fallback worker. Never let inference crash the shell. |
| Capture session behavior will not match Electron | Critical | High | Pond harvest depends on persistent per-account sessions, XHR/fetch hooks, request interception, cookies, and SPA behavior | Do not use the system webview for harvest. Validate `chromiumoxide` plus downloaded Chromium against one source fixture before committing. |
| Chromium download cost undermines the small-app story | Medium | Medium | Capture still needs a browser engine. Downloading it on demand costs disk and first-sync bandwidth. | Count browser runtime disk use separately from installer size. Make it explicit in the UI/spec. Evaluate using an installed browser only when profile isolation and automation requirements allow it. |
| Capture profiles hold sensitive session state | Critical for security | High | A Chromium `user_data_dir` can contain cookies and tokens for signed-in source accounts. Electron/Chromium platform storage behavior does not automatically carry over to a sidecar layout. | Threat-model before capture work. Use per-account directories with restrictive permissions, documented encryption-at-rest behavior, keychain-backed secrets where applicable, no cookie logging, and explicit sign-out/deletion semantics. |
| Upstream is a moving target | High | Certain | iOS and Pond Sync landed immediately after v2.11.0 | Pin a baseline, sync upstream weekly or per milestone, and keep slices small. Never promise date-based parity. |
| Write-path correctness | Critical | Medium until proven | SQLite migrations, executor journal, Undo, transactions, shutdown, and recovery are correctness-critical | No writes until fixture suites pass. One writer at a time. Backup and rollback required before any write-capable alpha. |
| Loopback server security | High | Medium | Tauri localhost plugin documentation warns that unauthenticated localhost assets can be read by other local processes | Prefer custom protocols. If loopback is required, bind `127.0.0.1`, use a random port, per-session tokens, strict CSP, no IPC exposure, and no network interface binding. |
| macOS platform integrations | Medium | Medium | `.appex` embedding and nested signing are possible but easy to break; swipe gestures need a native monitor | Spike packaging early with one extension before assuming all five can ship. Test notarization on CI, not only local builds. |
| Update experience regresses | Medium | Medium | Tauri updater downloads full installers; Electron updater artifacts already have blockmaps | Compare actual update download bytes. Consider delta updater only after the baseline is proven. |
| Electron-to-Tauri installation migration is unresolved | High for production | Unknown | Bundle identifiers, install locations, updater trust keys, protocol registration, native-messaging registration, open-with registration, and uninstall behavior differ. A naive parallel install can leave two Ponds fighting over `pond://` and the same Library. | Before any production alpha, test upgrade from the real Electron installation in disposable VMs. Decide whether identifiers are preserved or migration is explicit. Never silently dual-install. |
| Renderer storage does not carry across origins | Medium | Certain | The renderer inventory has extensive `localStorage` use and some IndexedDB use. Electron/Chromium storage is not automatically visible to WKWebView/WebKitGTK/WebView2 under a different origin. | Inventory keys and classify cosmetic versus important state. Move durable UI state behind the backend or write a one-time migration. Never treat the Library database as browser storage. |

## 8. Measurement and quality methodology

### 8.1 Fixture rules

- Never point development or benchmark runs at a personal Library.
- Use deterministic synthetic Libraries at 100, 5,000, and 50,000 Saves.
- The existing upstream benchmark uses 24 generated images copied into many Saves. Cove must extend that fixture with a more realistic matrix:
  - JPEG, PNG, WebP, GIF, AVIF, HEIC where supported;
  - landscape, portrait, square, very large, and corrupt/partial files;
  - h264 mp4, hevc mp4, vp9 webm, av1 webm/mp4 where sample licensing permits;
  - PDFs, EPUBs, text documents, Notes, archives, fonts, audio;
  - mixed thumbnail presence, missing thumbnails, and differing aspect ratios.
- Use copies for compatibility tests. Read-only mode remains the default even then.

### 8.2 Measurement rules

Every comparison must use:

- the same machine, OS version, display scale, power state, and thermal conditions;
- the same Library bytes and the same card ordering;
- at least three runs with the median reported;
- process-tree memory, not only the main executable;
- a defined settle period before idle readings;
- peak memory during the entire workload, not a final reading;
- frame timings from the actual webview where possible;
- both cold start and warm start;
- raw JSON output committed as benchmark artifacts, with a markdown summary;
- where a Cove optimization is shell-independent, an Electron control build with the same optimization or a clear explanation of why no control exists.

Platform-specific memory measurement must be documented per runner. macOS should use physical footprint where available. Windows and Linux need their closest equivalents and must not be compared as if the units are identical.

### 8.3 Scenarios

Minimum benchmark scenarios:

1. Installer/update artifact size.
2. Cold start to first usable Library card.
3. Idle with window closed.
4. Idle with window open after 20 seconds.
5. Uniform-grid scroll at 2,000 px/s and 8,000 px/s, five seconds down and five seconds back.
6. Preview open/close loop for 12 Saves.
7. Query/filter/search response at 100, 5,000, and 50,000 Saves.
8. Thumbnail cache cold and warm behavior.
9. Duplicate scan/fingerprint workload once implemented.
10. Background ingest/sync memory once implemented, including helper startup and shutdown.

### 8.4 Correctness and quality gates

| Area | Required check |
| --- | --- |
| Original files | SHA-256 identical before and after every operation. Writes outside the designated Library index/cache are forbidden in read-only phases. |
| SQLite results | Same IDs, ordering, counts, cursor behavior, revision behavior, and hydrated fields as upstream for the fixture query corpus. |
| SQL compatibility | Migrations produce the same schema shape and important indexes/triggers. Data written by Cove must open in upstream Pond before any write-capable milestone is accepted. |
| Images | Derived thumbnails match target dimensions, orientation, alpha behavior, frame count and timing for animated inputs, ICC/color behavior, HDR or gain-map behavior where upstream supports it, and RAW/HEIC/AVIF behavior where those formats are in scope. Use SSIM or perceptual diff plus human review for edge cases. Byte equality is not required for derived images. |
| Video | Playback start, pause, seek, poster, duration, audio sync, frame copy/save behavior, and quality match the upstream feature matrix. Unsupported codecs must have an explicit fallback rather than a black box. |
| Search | Keyword, filters, Ask fallbacks, vector ranking, and FTS ordering match the upstream oracle within documented floating-point tolerance. Embeddings carry a model/version/input-preprocessing fingerprint. If native inference changes vector values beyond tolerance, Cove must re-version or recompute the index rather than mixing incompatible vectors. |
| Accessibility | Keyboard navigation, focus order, labels, and screen-reader semantics are not regressed in slices that reuse the DOM interface. Canvas-only experiments need an explicit accessibility plan. |
| Security | Custom protocol handlers cannot escape the Library scope. Localhost servers are loopback-only and tokenized. No secrets appear in logs, URLs, or benchmark artifacts. |

### 8.5 Performance gates

These are decision gates, not promises. The first vertical slice must report raw results even when it fails.

| Metric | Viability gate | Adoption target |
| --- | --- | --- |
| Installer size | At least 40% smaller than the comparable Electron artifact on macOS/Windows and at least 20% smaller on Linux, with required runtime pieces included | At least 50% smaller on macOS/Windows; at least 30% smaller on Linux formats |
| Update download size | Materially smaller than the comparable Electron update artifact | Tracks the installer target; delta updates optional later |
| Idle memory, window open | No more than 10% worse than Electron on the same slice | At least 25% lower on macOS; no regression on Windows/Linux |
| Idle memory, window closed | No more than 10% worse | At least 30% lower, because capture/inference helpers should not remain resident |
| Scroll peak memory | No more than 10% worse | At least 20% lower |
| Scroll CPU | No more than 10% worse | At least 20% lower |
| Dropped frames | No worse than Electron under the same driver | 1% or less at 2,000 px/s and 3% or less at 8,000 px/s on the reference machine |
| Blank visible thumbnails | Zero | Zero |
| Cold start to first card | No worse than Electron | At least 25% faster |
| Query correctness | Exact fixture equality | Exact fixture equality |
| Query latency | p95 no worse than upstream | At least 2x faster on hot read paths |
| Duplicate scan CPU work | Exact pair/group equality | Preserve or exceed the roughly 10x improvement demonstrated by the upstream Rust spike |
| Media fingerprint generation | Exact fingerprint equality for each fixture | No slower than upstream for the same file type; report per codec/container rather than averaging away regressions |

A vertical slice must label comparisons as slice-equivalent, not full-app parity. It is valid to compare a read-only grid against the same upstream grid workload. It is not valid to claim full Pond parity because capture, Notes, Agent, ingest, or settings are absent.

## 9. Phased execution plan

Durations are rough engineering sizes, not promises. They assume focused work by someone already comfortable with the codebase.

### Phase 0: repository reset and measurement contract

**Size:** day-scale  
**Goal:** make Cove an active, honest experiment repository with the spec visible.

Tasks:

- Preserve the first GPUI slice with the `archive/gpui-first-slice` tag.
- Sync Cove to upstream `main` by merge rather than deleting history.
- Remove the GPUI application target and `gpui-kit` dependency.
- Keep the non-GPUI Rust domain/store/harness crates only while they remain useful for compatibility fixtures.
- Rewrite the README around the Tauri measurement experiment.
- Publish this spec.
- Unarchive the GitHub repository and update its description.

Exit criteria:

- `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo fmt --check` pass.
- The repository clearly states that Cove is experimental, read-only, and not an official Pond release.
- The spec names the null hypothesis, success metrics, and stop conditions.

### Phase 1: webview compatibility probes

**Size:** 2-4 days for a first matrix  
**Goal:** answer platform questions before product code depends on them.

Build a minimal Tauri probe app, not a Pond clone. It should test and record:

- WebKit/WebView2/WebKitGTK version and user agent;
- custom-protocol image/video/audio loading, range requests, and seek behavior;
- the exact `pond://<save-id>/<file>` URL shape on macOS/Linux and the corresponding `http(s)://pond.localhost` form on Windows;
- `asset://` versus custom `pond://` behavior on Linux;
- service-worker registration on default scheme and loopback origin;
- codec support through `canPlayType` and `MediaCapabilities.decodingInfo()`;
- real playback of representative mp4/webm/av1/vp9/hevc samples;
- `WebGPU`, `ImageDecoder`, `OffscreenCanvas`, `createImageBitmap`, IndexedDB, localStorage persistence, clipboard, file-drop behavior;
- PDF.js and epub.js smoke rendering;
- drag events, file paths, clipboard rich formats, keyboard/mouse back buttons;
- multiwindow behavior and webview teardown memory.

Deliverable: [`docs/compatibility-matrix.md`](compatibility-matrix.md) with exact OS/runtime versions and pass/fail/notes.

First-pass status: the initial macOS arm64 probe now exists in [`crates/cove-probe`](../crates/cove-probe/README.md), and its measured results are recorded in [`docs/compatibility-matrix.md`](compatibility-matrix.md). The first pass already validates custom-protocol byte ranges on macOS, shows that direct custom-scheme service workers fail while an isolated loopback service worker can control a page, shows that clipboard reads need a native adapter, demonstrates why capability detection must be checked against real playback, and confirms that Tauri's default drag handler emits native path/position events while suppressing DOM dropzone events. The corrected offscreen autorun also shows WebGL 2 context creation succeeding on a fresh canvas and AAC/MP3 positions genuinely advancing; that autorun is API and decode evidence, not visual or perceived-performance proof. Windows, Linux, disabled-handler DOM file-drop behavior, multi-file/folder drops, PDF/epub rendering, persistence, teardown memory, and packaged updater evidence remain open.

Stop conditions:

- no viable service-worker strategy for archive replay;
- primary mp4 playback or range seeking fails on any target platform with no acceptable mitigation;
- Linux WebKitGTK instability is severe enough that a read-only grid cannot run reliably;
- drag/drop or clipboard behavior cannot support core import/export interactions even with adaptation.

### Phase 2: read-only Tauri vertical slice

**Size:** 2-4 weeks  
**Goal:** measure the real Pond interface shape, not a toy grid.

Scope:

- Tauri shell loads the upstream React renderer or the smallest faithful extraction of the upstream Library grid.
- A `window.pond` compatibility adapter exposes only the operations needed for the slice and fails loudly for everything else.
- Rust opens a synthetic Pond Library index read-only with rusqlite.
- Implement the minimal query contract: Library info, first/next page, count, and enough sidebar data to render the screen.
- Serve existing thumbnails/originals through a custom protocol with correct MIME types, caching headers, and range behavior.
- Start wire-compatible with the real renderer, then treat narrower row payloads as a separate measured optimization rather than assuming them in the baseline.
- Match upstream visual treatment closely enough that performance results are meaningful.

Implementation preference:

1. First try the real upstream renderer bundle in the Tauri shell. A smaller hand-assembled grid would measure a different product and weaken the evidence.
2. Inject a `window.pond` compatibility adapter before the renderer boots. The adapter records every operation the real UI requests. Writes return a deliberate unsupported-operation result rather than silently succeeding.
3. The initial read contract should start with `library.info`, `settings.getPrefs`, `saves.sidebarCounts`, `saves.queryPage`, `saves.queryIds`, `saves.queryCount`, `saves.get`, `saves.getMany`, plus the folder/tag/view list operations required by the sidebar. The measured first-pass boundary now lives in [`docs/window-pond-inventory.md`](window-pond-inventory.md); do not treat even that document as final, because the Tauri adapter inventory remains the source of truth once the real renderer boots there.
4. The measured inventory corrects one earlier assumption: the unmodified upstream renderer expects broad `SavePatch` rows from `saves.listPage`/`saves.getMany`, not a narrow card DTO. The first real-renderer slice must therefore prioritize wire compatibility. Narrower payloads become a separate optimization only after the baseline is measured, or they require a deliberately documented faithful extraction rather than the unmodified renderer.
5. Static preference reads may be fixture data. Preference writes can be in-memory only, because they do not mutate the Library, but every such adaptation must be visible in the slice report.
6. Solve media URL generation before judging rendering performance. The existing `pond://<save-id>/<file>` grammar is not portable across Tauri platforms without a platform-aware builder or another deliberate replacement.
7. If booting the real renderer requires an expanding compatibility shim before the first card, that is evidence. Record the cutoff. A faithful extraction is acceptable only after the real-bundle path is documented as impractical, and the report must name every omitted subsystem.

Explicit non-goals:

- no writes;
- no ingest;
- no source sync;
- no archive viewer;
- no Notes editing;
- no Agent;
- no feature parity claim.

Exit criteria:

- exact query results for the fixture corpus;
- benchmark report against upstream Electron for the same synthetic Library and window size;
- artifact-size report for unsigned/dev or signed CI builds;
- memory, CPU, dropped-frame, and blank-thumbnail results published in the repository;
- explicit go/no-go recommendation.

Stop conditions:

- memory or CPU is worse without a clear fix;
- frame behavior is worse enough to make the interface feel heavier;
- required upstream renderer dependencies cannot run acceptably in WKWebView/WebKitGTK;
- the adapter effort already resembles rewriting the whole preload surface before a single measured win exists.

### Phase 3: Rust data plane and media pipeline

**Size:** 4-8 weeks  
**Goal:** move the furniture, not just the truck.

Scope:

- Port the hot read path: filters, FTS, counts, cursors, vector access, and sidebar queries.
- Port startup scan/reconcile using parallel filesystem walking.
- Port duplicate matching and media fingerprints, using the upstream Rust spike as the oracle where applicable.
- Implement exact-size thumbnail generation, byte-bounded caches, downgrade-while-scrolling behavior, and deterministic eviction.
- Validate libvips or an equivalent native media stack for format coverage.
- Keep FFmpeg as a child-process tool initially rather than binding multimedia deeply into the app process.

Exit criteria:

- exact output equality against upstream fixtures;
- query and scan benchmarks meet the targets;
- thumbnail quality gates pass;
- cache memory ceiling is enforced and measurable;
- no personal Library required for any test.

Stop conditions:

- format coverage regresses;
- visual quality regresses;
- Rust query output diverges in ways not explainable as upstream bugs;
- cross-platform native packaging becomes too fragile to maintain.

### Phase 4: platform integration and packaging proof

**Size:** 3-6 weeks, partly parallel with Phases 2-3  
**Goal:** prove that a real desktop product can ship, not just a debug window.

Scope:

- macOS signing/notarization, titlebar/vibrancy/traffic-light behavior, menu, dock behavior, swipe shim, close-to-dock semantics;
- one `.appex` embedded and re-signed successfully before committing to all five;
- Windows installer, signing plan, WebView2 bootstrapper behavior, open-with/clipboard/file-drop integration;
- Linux deb/AppImage, x64 and arm64 runners, media framework packaging, desktop file, protocol registration;
- updater signing keys and static update endpoint;
- native messaging host socket/pipe server compatibility;
- keychain-backed secret storage;
- global shortcuts, tray, window-state restoration.

Exit criteria:

- CI builds all target artifacts;
- update artifacts are produced and the update manifest validates in a test channel;
- signed macOS build notarizes;
- Linux media package plays the probe matrix on a clean VM/container where feasible;
- artifact sizes are published.

Stop conditions:

- macOS extensions cannot be embedded and notarized reliably;
- updater/signing cannot reproduce Pond's trust requirements;
- Linux packages cannot ship required media behavior without becoming unacceptably large or fragile.

### Phase 5: write-capable core alpha

**Size:** multi-week and explicitly gated  
**Goal:** allow controlled Library mutation only after the read path is exact.

This phase requires explicit approval because it is the first point where Cove can damage a Library copy.

Scope:

- Implement migrations, transaction behavior, executor journal, Undo, and shutdown recovery against copies.
- Start with low-risk writes: rating, favorite, tags, notes metadata, or import of a local file.
- Keep one writer. Do not let TypeScript sidecars and Rust write concurrently.
- Test forced shutdown, crash recovery, locked databases, partial writes, and migration idempotency.
- Verify upstream Pond can open and correctly interpret every mutated fixture.

Exit criteria:

- upstream compatibility fixtures pass;
- backup/rollback passes;
- concurrent-write prevention is proven;
- write latency and correctness are better or equal;
- a written fixture survives round-trip through upstream Pond.

Stop conditions:

- any data corruption, schema drift, or unrecoverable journal state;
- upstream Pond cannot open a Cove-written fixture;
- write ownership cannot be kept simple.

### Phase 6: capture, inference, Agent, and archive subsystems

**Size:** multi-month if pursued  
**Goal:** attack the heavy subsystems independently, without blocking earlier evidence.

Recommended order:

1. **Capture proof of concept:** drive one downloaded Chromium instance with `chromiumoxide`, inject one existing source hook, preserve a persistent test profile, intercept the required network traffic, and shut the browser down cleanly. Validate against one source before touching the rest.
2. **Inference proof of concept:** run one embeddings model in Rust `ort` with CPU first, then CoreML/DirectML. Do not start with Florence generation. Measure memory before/after idle eviction.
3. **Agent:** keep the TypeScript AI SDK in an isolated sidecar if needed. Do not rewrite the provider ecosystem.
4. **Archive replay:** prototype the loopback service-worker approach in isolation and threat-model it before integration.

Exit criteria per subsystem:

- memory returns toward baseline after the worker exits;
- correctness fixtures match upstream;
- failure of a helper does not corrupt the Library or wedge the shell;
- installer size accounting includes the helper honestly.

### Phase 7: migration decision

The decision is not "did we build Tauri?" It is "did the measured product architecture justify continuing?"

Possible outcomes:

| Outcome | Meaning | Action |
| --- | --- | --- |
| A: continue Tauri | Tauri meets adoption targets without critical portability failures | Continue parity slices and discuss a narrow upstream RFC with measurements. |
| B: stop shell, reuse core | Tauri shell fails, but Rust data plane wins | Carry the Rust core/benchmark evidence back toward upstream Electron, likely through napi-rs or a helper process. |
| C: stop entirely | Neither shell nor core produces enough benefit | Archive the experiment with the evidence public. This is a valid result. |
| D: hybrid product shape | Tauri shell works, but capture/archive/inference require permanent helpers | Compare honest total memory and complexity against Electron before deciding. Do not hide helper costs. |

## 10. Repository strategy

### Recommendation

Keep and clean the existing `byJsoo/cove` repository. Do not delete it and do not force-push over public history.

Reasons:

- The experiment has only two Cove-specific commits beyond the original upstream fork point, so cleanup is cheap.
- Those commits remain available through git history and the `archive/gpui-first-slice` tag.
- The repository is already public and has the right name. Deleting it would break links for no benefit.
- It is not a GitHub fork in metadata, but that does not prevent upstream synchronization by git remote. A merge-based upstream sync preserves provenance and avoids pretending Cove is upstream.
- A clean, documented experiment is more credible to Raphaël than a freshly erased repository with no archaeological trail.

### Operating rules

- `upstream` is `https://github.com/raphaelsalaja/pond.git`.
- `main` tracks Cove's experiment, with upstream merged regularly rather than cherry-picking blindly.
- Pin every experiment report to an upstream commit.
- Do not file Cove experiment bugs upstream unless reproduced in upstream Pond.
- Do not open a giant upstream rewrite PR. If evidence is strong, open a small measured proposal or discussion first.
- Preserve upstream attribution and license.
- Keep Cove read-only by default.

### Immediate cleanup decisions

- Remove `crates/cove-app` because it is the GPUI shell experiment.
- Remove `gpui-kit` from the workspace.
- Keep `cove-domain`, `cove-store`, and `cove-harness` initially because they are not GPUI-specific and can support compatibility fixtures. Reassess them when the Tauri scaffold exists.
- Update the Rust CI workflow to test the remaining workspace rather than building the removed GPUI app.
- Restore Cove-specific repository links in issue templates after upstream merges.

## 11. Day-one realism

A complete tri-platform port cannot honestly be finished in one day. Pond is too large, upstream is moving quickly, and capture/media/platform integration are the hard parts rather than the shell.

What can realistically be done in day one:

- clean and reactivate Cove;
- sync it to current upstream;
- preserve the GPUI experiment in a tag;
- remove the GPUI application target;
- publish this spec;
- validate the remaining Rust workspace;
- scaffold and run the first macOS compatibility probe, while labeling it as probe evidence rather than a product measurement.

What cannot honestly be done in day one:

- a working Pond replacement;
- full feature parity;
- meaningful tri-platform performance conclusions;
- production-quality capture, inference, archive, updater, or write migration;
- a claim that Tauri is smoother before measurements exist.

## 12. Questions this experiment must answer for Raphaël

1. Does WKWebView actually reduce process-tree memory for Pond's real React grid, or does the same image/compositor pressure simply reappear?
2. Does removing Electron/Node and moving hot reads into Rust produce a large enough win to justify three web engine behavior matrices?
3. Can Linux WebKitGTK support Pond's media and interface requirements reliably enough to remain a first-class platform?
4. Can capture become a temporary Chromium helper without breaking Source behavior or making first sync feel like a browser installer?
5. Can media quality and codec coverage remain equal when Chromium's bundled decoders are gone?
6. Is the resulting architecture simpler than Electron plus targeted optimization, or merely smaller on the installer page?
7. If Tauri fails, which Rust data-plane pieces are still worth upstreaming into Electron?

## 13. References

Primary upstream evidence:

- [Issue #363: performance-focused native architecture exploration](https://github.com/raphaelsalaja/pond/issues/363)
- [Issue #1038: benchmark memory and CPU on fixed Libraries](https://github.com/raphaelsalaja/pond/issues/1038)
- [Issue #1039: cut memory with no window open](https://github.com/raphaelsalaja/pond/issues/1039)
- [Issue #1040: frame drops on Intel Macs](https://github.com/raphaelsalaja/pond/issues/1040)
- [Issue #1041: native GPUI Library grid prototype](https://github.com/raphaelsalaja/pond/issues/1041)
- [Historical plan 009 at `f3ee7f6d`](https://github.com/raphaelsalaja/pond/blob/f3ee7f6d3054808ee210d062d644817f4ccb85cd/plans/009-native-architecture.md)
- [GPUI grid spike record](../apps/desktop/scripts/spikes/gpui-grid/README.md)
- [Upstream benchmark runner](../apps/desktop/scripts/benchmark-libraries.mjs)
- [Upstream benchmark scenario](../apps/desktop/scripts/benchmark-library.cjs)

Tauri and webview evidence:

- [Tauri webview versions](https://v2.tauri.app/reference/webview-versions/)
- [Tauri Linux AppImage distribution](https://v2.tauri.app/distribute/appimage/)
- [Tauri Debian distribution](https://v2.tauri.app/distribute/debian/)
- [Tauri Windows installer/WebView2 modes](https://v2.tauri.app/distribute/windows-installer/)
- [Tauri 2.13 Linux `asset://` media support](https://v2.tauri.app/blog/tauri-2.13/)
- [Tauri localhost plugin security warning](https://v2.tauri.app/plugin/localhost/)
- [Tauri drag-and-drop behavior with react-dropzone](https://react-dropzone.js.org/guide/tauri/)
- [Tauri clipboard manager API](https://v2.tauri.app/reference/javascript/clipboard-manager/)
- [Tauri custom-protocol origin behavior](https://github.com/tauri-apps/tauri/blob/tauri-v2.13.0/crates/tauri/src/protocol/mod.rs)
- [Tauri streaming custom-protocol example](https://github.com/tauri-apps/tauri/blob/dev/examples/streaming/main.rs)
- [Tauri issue #13031: service workers on custom schemes](https://github.com/tauri-apps/tauri/issues/13031)
- [Cove compatibility matrix](compatibility-matrix.md)
- [Cove compatibility probe](../crates/cove-probe/README.md)
- [WebKit bug 206741: WKWebView service-worker limitations](https://bugs.webkit.org/show_bug.cgi?id=206741)
- [Tauri issue #14963: bundled Chromium renderer discussion](https://github.com/tauri-apps/tauri/issues/14963)
- [`tauri-runtime-cef` crate](https://crates.io/crates/tauri-runtime-cef), experimental and not a production answer
- [`chromiumoxide`](https://github.com/mattsse/chromiumoxide) and [`chromiumoxide_fetcher`](https://docs.rs/chromiumoxide_fetcher/latest/chromiumoxide_fetcher/)
- [`ort` execution providers](https://ort.pyke.io/perf/execution-providers)
- [libvips format and memory behavior](https://github.com/libvips/libvips)
