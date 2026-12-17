# Upstream-renderer Tauri shell verdict

**Status date:** 2026-12-15<br>
**Scope:** Linux x64 smoke evidence for the first read-only vertical slice<br>
**Verdict:** **feasibility is proven for a narrow upstream-renderer boot slice; product parity and performance remain unproven.**

The unchanged upstream Pond renderer bundle can boot inside a Tauri shell, use an injected `window.pond` compatibility adapter, read a synthetic Pond SQLite index through Rust, render the upstream Library grid, serve upstream thumbnails through `pond://`, and open one image details page. This is the first evidence that the vertical-slice architecture is worth measuring.

It is not evidence that Cove is faster, lighter, feature-compatible, or ready for a real Library.

## Evidence artifacts

| Artifact | Evidence |
| --- | --- |
| [`boot-evidence/upstream-renderer-linux-x64-grid.json`](boot-evidence/upstream-renderer-linux-x64-grid.json) | Fresh-profile grid boot report: 6 cards, 0 details pages, 42 recorded operations, 6 `pond://` thumbnail requests, no recorded errors. |
| [`boot-evidence/upstream-renderer-linux-x64-grid.png`](boot-evidence/upstream-renderer-linux-x64-grid.png) | Visible grid screenshot: upstream sidebar, counts, cards, thumbnails, titles, dates, and empty details pane. |
| [`boot-evidence/upstream-renderer-linux-x64-details.json`](boot-evidence/upstream-renderer-linux-x64-details.json) | Interactive details report: 6 cards, 1 details page, all measured preview queries successful, original image served, no recorded errors. |
| [`boot-evidence/upstream-renderer-linux-x64-details.png`](boot-evidence/upstream-renderer-linux-x64-details.png) | Visible image-details screenshot: upstream image viewer, details panel, folder/tag/source/metadata surfaces. |
| [`boot-evidence/upstream-renderer-linux-x64-unshimmed.json`](boot-evidence/upstream-renderer-linux-x64-unshimmed.json) | Pre-shim boot report preserving the first renderer compatibility failure. Media logging did not exist yet in this artifact, so its absence of media entries is not evidence about media loading. |

The fixture was the disposable synthetic Library preserved at `/data/tmp/pond-window-inventory-evdX3y` on `instabox-cove`: six complete image Saves, three folders, six folder memberships, and zero queued tasks. It is not a personal Library.

## Measured environment

| Component | Value |
| --- | --- |
| Machine | `instabox-cove`, 4 AMD EPYC vCPUs, 7.8 GiB RAM |
| OS/kernel | Debian 13/trixie, Linux `6.18.60-instabox`, x86_64 |
| Rust | 1.100.1 |
| Tauri | 2.13.0 |
| WebKitGTK | 2.54.3 |
| GTK | 3.24.49 |
| Upstream reference | Pond after v2.11.0, upstream sync `e86cb6e4` |
| Renderer | unchanged `apps/desktop/out/renderer` production bundle |
| Fixture shape | image-only, six Saves |

The visual run used a 1400×1050 X11 display because the sandbox's initial 678×842 display left no meaningful grid area after the upstream sidebar and details pane. The offscreen JSON boot run used `--offscreen` plus an isolated `--profile-dir`.

## What booted

### Fresh Library grid

The final fresh-profile grid report records:

- `cardCount: 6`;
- `detailsCount: 0`;
- 42 recorded operations;
- six `pond://...png_thumbnail.webp` requests, all HTTP 200;
- no failed query, method, media request, renderer error, or unhandled rejection.

The grid screenshot shows the expected upstream Library shell rather than a replacement UI:

![Cove Shell upstream renderer grid](boot-evidence/upstream-renderer-linux-x64-grid.png)

### Image details page

A real pointer click selected the first card and a real Enter key press opened the details page. The details report records:

- `detailsCount: 1`;
- `saves.mentionedBy`, `excerpts.list`, `saves.rawJson`, `saves.sidebarCounts`, `settings.setPrefs`, and `queue.summary` successful;
- the thumbnail re-request and the original `5-Glacier.png` request through `pond://`, both HTTP 200;
- no recorded failures.

The details screenshot shows the upstream viewer and metadata surface:

![Cove Shell upstream renderer details](boot-evidence/upstream-renderer-linux-x64-details.png)

The details run used a fresh `--profile-dir`, clicked the first card about six seconds after shell start, and wrote the report after twenty seconds. Operation timestamps are relative to shell start. Future controlled performance runs must continue to choose fresh or warm profile state explicitly rather than accidentally reusing WebKit storage.

## Operation inventory comparison

The committed upstream inventory in [`window-pond-inventory.md`](window-pond-inventory.md) measured 22 distinct boot query operations. The shell's fresh grid report covers the same 22 distinct query names exactly:

`accounts.list`, `canvases.list`, `fish.list`, `fish.sections`, `folders.list`, `folders.memberships`, `library.info`, `library.recent`, `libraryHealth.overview`, `notifications.list`, `queue.summary`, `savedViews.list`, `saves.getMany`, `saves.listBlankDocuments`, `saves.listPage`, `saves.queryPage`, `saves.sidebarCounts`, `settings.getPrefs`, `tagGroups.list`, `tags.list`, `updates.currentNotice`, and `updates.lastInstall`.

The upstream preview inventory measured six distinct preview query operations. The interactive details report contains all six names over the full session:

`excerpts.list`, `queue.summary`, `saves.mentionedBy`, `saves.rawJson`, `saves.sidebarCounts`, and `settings.setPrefs`.

The timestamped post-click sequence is more precise: opening the details page directly caused `saves.mentionedBy`, `excerpts.list`, `saves.rawJson`, thumbnail/original media requests, `sendMenuRecents`, and `settings.setPrefs`, while `queue.summary` continued its periodic polling. `saves.sidebarCounts` was successful during boot but did **not** requery after this particular click. That differs from the upstream inventory sequence and is probably explained by recents/count inputs rather than a missing implementation, but it is not yet oracle-proven. It is recorded here rather than smoothed over.

The raw operation counts should not be compared directly with the Electron inventory. In upstream, the inventory instrumentation counts preload-local calls such as `libraryId()` and event-subscription registration as method events. In Cove Shell those are local adapter facilities and do not cross Tauri IPC. The meaningful smoke comparison is therefore distinct query coverage plus observed DOM/media behavior, not total event count.

Query-name coverage also does not prove payload equivalence. The wire conversion was written against upstream code and unit-tested for key invariants, but a systematic upstream-oracle response diff is still open.

## Measured renderer shims and platform adaptations

These are the adaptations currently required. They must remain visible in any future performance comparison.

### `requestIdleCallback` shim

The first unshimmed boot rendered the grid but recorded one uncaught renderer error at the compiled `requestIdleCallback` call site, about 2.4 seconds after boot. That timing matches upstream's delayed idle registration path. WebKitGTK did not expose `window.requestIdleCallback` to the renderer.

The adapter now installs a small `setTimeout`-based polyfill only when the API is absent. Subsequent grid and details reports have empty renderer-error lists. This polyfill is adequate for boot compatibility but is not necessarily timing-equivalent to Chromium's idle scheduler; it must be disclosed in CPU comparisons.

### Injected `window.pond` adapter

The adapter is installed through Tauri `initialization_script`, before the unchanged renderer bundle executes. It supplies:

- `query()` bridging to Rust through Tauri commands;
- local event subscription registration;
- local `libraryId()` and shell-hint exposure;
- explicit rejection stubs for several write, transaction, preview-window, external-open, reveal, haptic, and undo surfaces;
- renderer error/unhandled-rejection capture;
- boot-report capture;
- IPC transport tracing.

The adapter does not implement the full upstream `window.pond` surface. Operations outside the measured inventory are absent unless explicitly stubbed. This is deliberate for the first slice, but expanding navigation or interaction will quickly hit missing surface area.

### Fixed light shell hint

The shell currently injects a fixed light-theme `__pondShell` hint. It does not resolve the user's upstream theme or platform vibrancy/material behavior. This affects visual parity at the edges, although the upstream renderer itself supplies the visible product UI.

### In-memory preferences write compatibility

The details page calls `settings.setPrefs` as part of normal viewer state behavior. Cove Shell merges that patch into an in-memory overlay and returns the upstream-shaped `{ ok, prefs }` response. It deliberately does not write `settings.json`, `global.db`, or the SQLite index.

This preserves read-only Library safety, but it means viewer preferences do not persist across shell restarts. A future write-capable milestone must make an explicit data-safety decision rather than silently treating this overlay as parity.

### WebKit profile isolation

Upstream Pond persists route/presentation state in renderer storage. The same behavior appears in WebKitGTK: without a profile override, a later shell run can restore the previously open details page. The shell now accepts `--profile-dir` so measurements can choose a fresh or warm profile deliberately instead of accidentally depending on leftover state.

### CSP and Tauri IPC transport

The upstream renderer CSP does not include Tauri's `ipc:` scheme. The adapter trace observed exactly one `ipc:` fetch even though dozens of commands subsequently succeeded. Tauri's IPC implementation tries the custom protocol first and permanently falls back to `window.ipc.postMessage` when that fetch is rejected, so the evidence is consistent with a CSP-triggered fallback. The postMessage object itself was not wrap-able at adapter initialization, so this remains indirect but strong evidence rather than a direct count.

The important result is that the boot works without weakening the upstream CSP. The cost/performance of postMessage fallback versus custom-protocol IPC remains unmeasured and should not be assumed.

## Rust data plane implemented

The current SQLite plane is read-only but real:

- opens the upstream index with `SQLITE_OPEN_READ_ONLY`;
- mirrors the upstream list-row column set while excluding heavy `raw_json`, embedding, clip embedding, and transcript columns;
- renames `raw_slim` to wire `rawJson`, parses JSON text columns, normalizes booleans, and attaches task rows when present;
- implements `saves.listPage` keyset pagination with upstream cursor shape and first-page-only `total` behavior;
- implements `saves.queryPage`/`saves.queryIds` for the nested upstream `scope` shape, live complete-Save filtering, saved-at ordering, keyset cursors, `libraryId`, `sortSignature`, `revision`, totals, folder membership, tag, source, inbox, save-id, saved-since, and notes scopes;
- compiles upstream structured filter rules for all 40 upstream field IDs and their comparator sets, including nested `and`/`or`, `not`, predicate negation, upstream-style null-miss behavior, canonical source identity, dates/durations, arrays, folders, formats, posts, aspect ratios, and color-near matching;
- reads folder manual-order/pin state from preferences but explicitly rejects pinned/manual ordering rather than silently ordering incorrectly;
- implements `saves.getMany`, `saves.get`, `saves.rawJson`, `saves.sidebarCounts`, `queue.summary`, `folders.list`, `folders.memberships`, `tags.list`, and `savedViews.list` sufficiently for the measured boot.

Important unsupported query behavior includes keyword search/FTS, manual ordering, random ordering, pinned Saves, extension keyword scope, non-`savedAt` query sorts, semantic/retrieval behavior, generalized split-post product behavior, and most specialized product queries. Unsupported behavior must remain explicit; it must not be replaced with plausible-looking wrong results.

## Media protocol implemented

This subsection was updated after the media-protocol parity lane; the boot artifacts and measurements above remain the December 15 evidence snapshot.

The `pond` protocol currently:

- maps `pond://<save-id>/<file-path>` to `<library>/items/<save-id>.info/`;
- restores uppercase ULID Save ids when a webview lowercases URL hosts, matching the upstream Linux compatibility rule;
- rejects encoded path traversal, parent segments, separators inside segments, NULs, and paths escaping the item directory after canonicalization;
- emits explicit MIME types for upstream renderer/media formats;
- supports GET/HEAD, single byte ranges, `206` responses, `Content-Range`, `Accept-Ranges`, content length, and upstream-shaped cache headers;
- returns `416` for invalid, unsatisfiable, suffix, or multi-range requests rather than silently serving the wrong bytes;
- serves existing `_meta`, excerpt-image, and `_video_cache` files through their upstream hosts, and serves the four upstream `_replay` asset aliases;
- routes `preview`/`tw`/`w` through the upstream thumbnail-cache key grammar when the derived `.webp` already exists outside the Library. Cache hits can be immutable under the upstream `v`/preview rules; misses fall back to the source without generating or touching cache files;
- does not implement upstream on-demand thumbnail generation, render-card payloads, or video-proxy generation. `_render-card` returns an explicit `501` rather than a plausible wrong response.

The image fixture exercised full-file GETs only. Byte-range correctness is unit-tested with exact response bytes and headers, but video/runtime range seeking in the upstream renderer remains open.

## Security and data-safety posture

- The shell does not write to the Pond Library or index database.
- It writes only its requested JSON boot report and WebKit profile storage.
- Renderer preference writes are memory-only.
- SQLite access is read-only.
- Save-host `pond://` media is confined to the selected Library's addressed item directory. Special hosts are confined separately to their read-only Library directories or the static replay asset root.
- The upstream renderer is still powerful web content; this shell is a measurement harness, not a hardened multi-library product boundary.

## What this does **not** prove

- no definitive memory, CPU, startup, frame-time, or scroll-smoothness win;
- no 50,000-Save scaling behavior; the 100/5,000-Save shell measurements are Linux x64 WebKitGTK evidence with untrusted-input caveats;
- no exact SQLite response equivalence outside the explicitly captured oracle matrices;
- no keyword/FTS, manual ordering, random ordering, pin, generalized sort, write, or mutation behavior;
- no video, audio, PDF, EPUB, canvas, note editing, drag/drop, clipboard, multiwindow, capture, sync, write, update, or Agent compatibility;
- no macOS WKWebView or Windows WebView2 behavior;
- no artifact-size/updater conclusion;
- no performance meaning from sub-millisecond operations on a six-Save fixture.

## Immediate next blockers

1. Measure startup, query latency, frame timing, and warm-profile behavior with trusted or otherwise comparable input before treating the mixed Linux process-tree result as a performance verdict.
2. Implement keyword/FTS, manual ordering, random ordering, pins, extension keyword scope, and non-`savedAt` sorts only if another read-only expansion cycle is approved.
3. Exercise real video range playback through the upstream renderer rather than relying only on protocol unit tests.
4. Boot the same shell on macOS/WKWebView and Windows/WebView2 before making any tri-platform claim.
5. Decide whether Tauri's postMessage IPC fallback is acceptable after measuring large page/hydration payloads, or whether a carefully scoped CSP/protocol adaptation is required.

## Bottom line

Gate 2 has moved from “unknown” to **partial and promising**: the real upstream renderer can run on the Tauri/Rust slice for the measured image-grid/details path, and the implemented read/query surface now has normalized oracle parity on the base and rich matrices. The remaining honest question is whether the complete webview process tree can win under equally trustworthy input and whether the missing product semantics justify another cycle.
