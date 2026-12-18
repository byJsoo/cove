# Cove production adaptation scope

**Status:** measurement gate complete; shell-replacement path stopped
**Date:** 2026-12-18
**Input evidence:** PR #1 vertical-slice cycle and [`vertical-slice-review.md`](vertical-slice-review.md)  
**Standing contract:** [`tauri-port-spec.md`](tauri-port-spec.md) and [`proof-checklist.md`](proof-checklist.md)

This document scopes the next Cove cycle after the **adapt** decision. It is an execution contract for moving as close as credibly possible toward a production-ready Tauri replacement while preserving the evidence standard. It does not redefine “production-ready” downward.

## 0. Final measurement-gate outcome

The measurement-correction portion of this scope has now completed far enough to answer the central shell hypothesis. The first process-tree matrix was invalidated by unequal input delivery and lazy-pagination artifacts. The corrected harness controls pagination warm-up, smooth scrolling, input dose, frame/input telemetry, and blank-thumbnail counts; it also supports real Linux XTest input as a cross-check.

The corrected Linux x64 evidence is negative for Tauri/WebKitGTK as a production shell replacement:

- controlled-input medians at 5,000 Saves: Electron frame p95 about **83.4 ms**, Cove/WebKitGTK about **482 ms**;
- visible-window Linux XTest spot check: Electron frame p95 about **83.4 ms**, Cove/WebKitGTK about **516 ms**;
- Cove also delivered less scroll distance in the XTest run, so the comparison remains directional rather than pixel-perfect;
- memory and CPU are broadly similar during active browsing, while the renderer/webview dominates memory in both shells;
- warm repeated-query latency remains the same order of magnitude, so the Rust data plane does not provide a meaningful ordinary-query user-visible speedup;
- Cove's lower open/idle memory and CPU are real for this scoped shell, but they do not compensate for the large-library responsiveness regression.

**Decision:** stop the shell-replacement production path. Do not begin write-capable shell work, broad operation porting, or tri-platform product claims. Preserve the Rust read/query plane and corrected oracle/benchmark harness as experimental or possible hybrid infrastructure, and move the production-critical performance work back to the upstream Electron renderer.

Detailed tables and raw-artifact paths are in [`vertical-slice-review.md`](vertical-slice-review.md). The rest of this document remains the historical execution contract that led to that gate decision. Sections describing future shell expansion are no longer active work unless a later, stronger measurement contradicts the Linux WebKitGTK result.

## 1. Reality boundary

The vertical slice proved that the unchanged upstream renderer can boot in a Linux x64 Tauri/WebKitGTK shell and that the implemented read/query surface can match the Electron oracle for the captured scenarios. It did **not** prove a performance or product migration case:

- active browsing CPU was worse in the caveated Linux measurement;
- the unchanged webview/renderer dominates memory;
- warm query latency is only the same order of magnitude;
- initial input injection was not comparable;
- most product subsystems are absent;
- writes and data safety have not begun;
- macOS/WKWebView and Windows/WebView2 runtime evidence is absent.

A full production parity port is a multi-month program because the typed upstream surface contains exactly 448 query operations across 47 groups in the initial machine-readable inventory, plus capture, sync, ingest, inference, archive replay, Agent, updater, platform integration, signing, secondary preload surfaces, and data-migration safety. It is not honest to promise that as complete by the end of this week.

The user-facing objective for this cycle is therefore:

> Get Cove as close as possible to a production-credible Tauri replacement by the end of the week, and only continue if the performance evidence justifies it.

“As close as possible” means maximizing verified product/architecture readiness, not making an unsupported production claim.

## 2. End-of-week target definition

The maximum credible end-of-week target is **Production-credible measurement alpha**, not full production parity.

That means the following evidence package should exist or be explicitly blocked with evidence:

1. **Measurement-valid performance comparison**
   - comparable input methodology, or a quantified explanation of why exact equivalence is impossible;
   - startup to first usable card;
   - input-to-render latency, frame timing/dropped frames, and blank-thumbnail detection;
   - cold/warm query behavior;
   - cold/warm webview profile behavior;
   - process-tree memory plus unique/PSS-style memory where the platform exposes it;
   - renderer/webview cost separated from shell/data-plane cost.

2. **A measured transport decision**
   - Tauri JSON invoke, raw/binary payload paths, chunked/streaming responses, custom-protocol transport, and an Electron/Rust-core control are benchmarked for small and large query payloads;
   - latency, serialization time, copy count or proxy memory amplification, and p95/p99 behavior are reported;
   - the next query expansion uses the measured transport rather than accidental `postMessage` fallback behavior.

3. **A reusable Rust core boundary**
   - upstream-SQLite query semantics are extracted from the monolithic shell into a core/store boundary that can serve both the Tauri shell and a control host;
   - the Electron comparison can use the same core where practical, so shell cost and data-plane value are measured separately;
   - the legacy `cove-store`/`cove-domain` scan prototype is either reconciled with the real upstream-index implementation or explicitly retired.

4. **A read-complete scoped alpha surface**
   - the exact operations in the alpha surface are inventoried and dispositioned;
   - keyword/FTS, ordering/pins, non-`savedAt` sorts, cursor behavior, split-post reads, notes scopes, and other high-traffic read gaps are implemented in priority order;
   - the upstream oracle matrix is expanded before or alongside implementation;
   - unsupported operations fail loudly rather than silently becoming product behavior.

5. **Media runtime evidence**
   - real renderer playback/seeking evidence for the supported video/audio matrix, not only protocol unit tests;
   - thumbnail generation/cache semantics measured and compared;
   - PDF/EPUB/canvas behavior is either validated or explicitly excluded;
   - path confinement and byte-range behavior remain security gates.

6. **Platform/product shell evidence**
   - Linux, macOS, and Windows development/CI artifacts boot the upstream renderer or fail with precise platform evidence;
   - basic shell lifecycle is represented: single-instance behavior, close/tray policy, window state, menu/shortcuts, clipboard/file-drop adapters, and error handling;
   - installer/update artifact sizes are measured honestly. Signing/notarization may remain blocked on secrets/approval, but the packaging shape must not be hand-waved.

7. **A production-readiness scorecard**
   - every upstream operation/subsystem is classified as implemented, read-only adapted, sidecar/deferred, explicitly unsupported, or unknown;
   - performance and correctness claims are labelled by level: read-only slice, controlled write alpha, beta candidate, or production replacement;
   - the final recommendation is one of continue Tauri, hybridize Rust core with Electron, narrow scope, or stop.

## 3. Readiness levels

These levels prevent the word “production” from drifting.

| Level | Name | Meaning | End-of-week expectation |
| --- | --- | --- | --- |
| L0 | Evidence loop | Bootable vertical slice plus oracle/benchmark evidence | Complete in PR #1 |
| L1 | Measurement-valid read alpha | Read-only browsing/search/details/media evidence with valid performance attribution and platform smoke evidence | Aggressive target |
| L2 | Controlled write alpha | Low-risk writes on copies only, with migrations, transactions, undo/recovery, and upstream round-trip proof | Design now; implementation only after explicit write approval and L1 evidence |
| L3 | Production beta candidate | Full high-traffic product surface, packaging/updater/platform integration, realistic scale, no unsupported silent operations | Not credibly guaranteed this week |
| L4 | Production replacement | Product parity or explicitly accepted deltas across capture/sync/ingest/inference/agent/archive, migration tooling, support/update channel, and tri-platform validation | Multi-month program |

The next cycle may enter L2 design, but no write-capable implementation begins without explicit user approval because that is the first point where Cove can damage a Library copy.

## 4. Workstreams

### WS0 — Program gatekeeping and evidence hygiene

**Priority:** P0, continuous  
**Goal:** preserve one truthful control plane.

Deliverables:

- operation/subsystem readiness matrix;
- raw artifact index for every measurement;
- a single scorecard updated at each merge;
- disk budget enforcement and artifact retention policy;
- no personal Libraries in development, benchmarks, screenshots, or fixtures.

Acceptance:

- every performance/product claim links to raw artifacts and states the readiness level;
- omitted subsystems are explicit in every comparison;
- no claim depends on the small Rust launcher process alone.

### WS1 — Measurement truth and performance attribution

**Priority:** P0, first implementation lane  
**Goal:** determine whether Cove can plausibly win before porting more surface.

Required work:

1. Build an input abstraction with two measurement modes:
   - OS/windowing-system input where feasible (`xdotool`/X11 or platform equivalents on Linux, native event injection on macOS/Windows);
   - identical renderer-injected input in both Electron and Cove as a controlled fallback.
2. Validate that injected input actually reaches the webview and produces the same scroll distance, event ordering, and reversal count in both shells.
3. Instrument startup to first usable card, input-to-render latency, `requestAnimationFrame`/frame distribution, long tasks, dropped-frame proxy, and visible blank-thumbnail detection.
4. Add memory attribution beyond summed RSS where available: Linux PSS/smaps rollup, macOS physical footprint, Windows private working set or closest documented equivalent. Do not compare unlike units as equal.
5. Normalize CPU by completed work where possible rather than reporting only CPU percentage over time.
6. Measure cold and warm profiles, cold and warm query caches, and startup behavior.
7. Prepare a realistic media-mix fixture and a 50,000-Save fixture plan. Do not run 50,000 Saves on this 8 GiB control machine unless disk/memory evidence says it is safe.

Acceptance gate:

- three-run medians with raw artifacts;
- input validity evidence;
- renderer/network/shell memory attribution;
- a clear statement of whether the Tauri shell meets the viability gates in the migration spec.

Stop/adapt trigger:

- if active CPU remains more than 10% worse or memory does not meet the viability gate after measurement correction, stop expanding the shell and evaluate the hybrid Rust-core/Electron-shell route first.

### WS2 — Rust core extraction and transport measurement

**Priority:** P0, parallel with WS1 after interface boundaries are fixed  
**Goal:** make the Rust work reusable and choose IPC transport on evidence.

Required work:

1. Extract upstream-index query logic from `crates/cove-shell/src/db.rs` and `db/filters.rs` into a core/store boundary that is not tied to Tauri.
2. Reconcile or retire the older `cove-store`/`cove-domain` filesystem-scan prototype so there is one authoritative data-plane architecture.
3. Define versioned Rust-core API types independent of Tauri IPC JSON quirks.
4. Benchmark transport candidates at representative payload sizes:
   - current Tauri JSON invoke/fallback path;
   - Tauri raw/binary payload support where available;
   - chunked or streaming responses;
   - custom-protocol byte responses for large result sets if semantically appropriate;
   - loopback or local socket service only as a threat-modelled experiment;
   - a Node/Electron control using the same Rust core through napi-rs, a sidecar, or another measured binding.
5. Record end-to-end latency, Rust execution time, serialization time, renderer decode time, memory amplification, and p95/p99 behavior.
6. Preserve upstream structured-clone semantics at the adapter boundary, including `Date` revival and present-`undefined` keys where product behavior requires them.

Acceptance gate:

- a written transport decision record backed by raw measurements;
- no expansion of high-payload operations on an unmeasured accidental transport;
- the same core can be exercised outside the Tauri shell in a test/control harness.

### WS3 — Read correctness expansion

**Priority:** P1, starts after WS2 interface is stable enough to avoid rework  
**Goal:** move from measured slice parity toward read-complete alpha correctness.

Required work:

1. Maintain a machine-readable static inventory of upstream query operations, grouped by read/write/deferred subsystem. Reconcile it with runtime `window.pond` traces.
2. Use the generated inventory as the coverage baseline. It currently records 448 typed query operations: 110 upstream-classified reads, 176 review/write operations, and 162 hidden/internal-or-unclassified operations. Cove Shell has 29 implemented operations, 1 memory-only adaptation, 9 stubs, and 409 missing operations. These counts are evidence of distance from production parity, not a promise that every operation must be ported in L1.
3. Define the exact L1 read-alpha operation set. Initial candidates:
   - core Saves page/id/count/get/raw operations;
   - sidebar/folder/tag/view reads;
   - queue/task/status reads needed by the unchanged renderer;
   - keyword/FTS search and ranking;
   - manual/random ordering, pinned Saves, non-`savedAt` sorts, cursor semantics, and extension keyword scope;
   - split-post and notes read behavior used by browsing/details;
   - media metadata and preview reads.
4. Expand oracle scenarios before implementation where practical. New scenarios should include realistic fixture rows, not only empty-static behavior.
5. Implement in upstream-oracle order rather than convenience order.
6. Preserve loud failure for writes and unsupported operations.

Acceptance gate:

- zero normalized differences for the expanded captured matrix, with every normalization explicitly justified;
- exact equality wherever values are semantically stable;
- no silent fallback data in the L1 surface;
- query latency and memory measured through the selected transport.

### WS4 — Media pipeline and runtime validation

**Priority:** P1, parallel once protocol/API boundaries are stable  
**Goal:** prove media behavior as a product surface rather than a file server.

Required work:

1. Implement or adapt upstream-shaped thumbnail generation and cache behavior: exact sizes, format rules, orientation, animation behavior, eviction, byte budgets, and downgrade-while-scrolling behavior.
2. Measure cold/warm thumbnail cache behavior and memory impact.
3. Exercise real renderer playback and seeking for the supported video/audio matrix. Unsupported codecs must fail explicitly with a fallback plan.
4. Validate PDF.js/epub.js/canvas behavior or explicitly exclude those surfaces from L1.
5. Add adversarial protocol tests for traversal, encoded paths, symlink behavior, malformed ranges, cache-key collisions, and cross-Library access.
6. Keep FFmpeg/native media tools as bounded child processes initially; do not hide their memory cost.

Acceptance gate:

- media runtime matrix recorded per platform;
- derived-media quality checks pass or deviations are documented;
- original bytes remain untouched;
- protocol confinement tests pass.

### WS5 — Product shell and platform integration

**Priority:** P1, parallel but serialized carefully around `main.rs`  
**Goal:** make the shell product-shaped rather than a benchmark window.

Required work:

1. Define lifecycle policy: single instance, close-to-tray versus exit, reopen behavior, window-state restoration, multiwindow behavior, and shutdown ordering.
2. Implement basic platform adapters in priority order:
   - clipboard read/write;
   - file drop and drag-out behavior;
   - global and application shortcuts;
   - native menus/dock/taskbar behavior;
   - notifications and deep links/protocol registration where applicable;
   - keychain-backed secret storage interface;
   - native messaging host boundary for capture integrations.
3. Produce honest error surfaces for unsupported product behavior.
4. Validate Linux x64 first, then macOS arm64 and Windows x64. Intel macOS and Linux arm64 remain expansion targets unless runners are available.
5. Measure shell cost after adding these integrations; do not compare a feature-stripped shell against full Electron and call it product parity.

Acceptance gate:

- platform smoke matrix with artifact/boot evidence;
- close/tray/window lifecycle behavior measured rather than assumed;
- omitted integrations explicit.

### WS6 — Packaging, update shape, and artifact economics

**Priority:** P1/P2 depending on available secrets and runner access  
**Goal:** quantify one of Tauri's strongest claimed benefits without hiding packaging cost.

Required work:

1. Produce unsigned or development-signed Linux/macOS/Windows artifacts from CI where feasible.
2. Measure artifact size, installed size, first-run size, runtime dependency size, and update-download shape.
3. Validate a test updater manifest/channel if signing keys and infrastructure are available. Otherwise mark signing/notarization as explicitly blocked rather than pretending it exists.
4. Record media framework dependencies honestly, especially on Linux.
5. Compare against the current Electron artifacts using the tables and gates in the migration spec.

Acceptance gate:

- size evidence includes required runtime pieces;
- no production update claim without signing/notarization and rollback behavior;
- artifact output remains reproducible in CI.

### WS7 — Write-capable core design, gated before implementation

**Priority:** P2 design now; implementation blocked  
**Goal:** prepare the safest path toward writes without violating the read-only rule.

Required design work:

- schema migration ownership;
- one-writer enforcement;
- transaction/journal behavior;
- undo/redo model;
- backup/rollback model;
- crash, forced-shutdown, locked-database, and partial-write recovery tests;
- upstream round-trip validation;
- write operation prioritization, starting with low-risk metadata writes on copies.

Implementation prerequisites:

1. explicit user approval for a write-capable milestone;
2. L1 measurement/correctness evidence exists;
3. fixtures are copies or synthetic Libraries;
4. automatic pre-write backup and hash validation exist;
5. upstream Pond can open and interpret mutated fixtures.

No implementation begins before those prerequisites.

### WS8 — Heavy subsystem boundaries

**Priority:** P2, architecture only unless earlier gates pass quickly  
**Goal:** prevent hidden memory/performance omissions.

Required work:

- classify capture, ingest execution, sync, inference, archive replay, Agent, and browser automation as in-process, bounded helper, sidecar, or out-of-scope;
- measure helper startup/shutdown and memory return behavior in any prototype;
- include helper cost in process-tree and installer accounting;
- do not permanently port these systems before L1/L2 evidence justifies the architecture.

## 5. Lane ownership for parallel execution

Parallel lanes must not broad-edit the same files. `crates/cove-shell/src/main.rs` is a known conflict point; the control-plane integrator serializes edits there.

| Lane | Ownership | Inputs | Output |
| --- | --- | --- | --- |
| M: measurement | `apps/desktop/scripts/benchmark*`, benchmark adapter sections, new measurement docs | WS1 | measurement harness v2 and raw comparison artifacts |
| C: core | new/updated `crates/cove-core` or reconciled `cove-store`, query/filter modules | WS2 | shell-independent Rust core and tests |
| T: transport | IPC boundary, adapter serialization boundary, transport benches | WS2 | transport decision record and implementation |
| O: oracle | `apps/desktop/scripts/oracle*`, fixture/scenario generators, oracle docs | WS3 | expanded upstream/Cove matrices |
| R: runtime media | `protocol.rs`, media/thumbnail modules, media fixtures/tests | WS4 | media runtime evidence and pipeline |
| S: shell/platform | Tauri config, lifecycle/platform adapters, packaging workflows | WS5/WS6 | platform evidence and artifacts |
| W: write design | write-safety design docs only | WS7 | gated implementation plan |
| G: gatekeeper | docs, scorecard, integration, review, cleanup | all | accepted truth and final recommendation |

No lane may weaken oracle, security, or fixture rules to make a result pass.

## 6. Execution sequence

The sequence is dependency-aware but parallelized.

### First wave: measurement and architecture truth

1. Merge PR #1 after green CI.
2. Publish this scope and update the proof checklist with readiness levels.
3. Start WS1 input/startup/frame instrumentation and WS2 core-extraction design immediately.
4. Build transport microbenchmarks before adding more high-payload query operations.
5. Use the machine-readable operation inventory to define the exact L1 read-alpha surface.

### Second wave: measured alpha expansion

1. Implement the selected transport and extract/reconcile the Rust core.
2. Expand oracle coverage for keyword/ordering/pins/sorts and high-traffic reads.
3. Begin media runtime validation and platform lifecycle smoke.
4. Measure startup/input/frame/memory again through the corrected harness.

### Third wave: product-shaped evidence

1. Implement the highest-value read gaps and media cache behavior.
2. Produce platform artifacts and measure size/boot behavior.
3. Add shell lifecycle adapters that are required for a credible product shape.
4. Complete the write-safety design, but do not implement writes without explicit approval.

### Final wave: verdict

1. Re-run the complete oracle and benchmark matrices.
2. Produce the production-readiness scorecard.
3. Decide: continue Tauri, hybridize Rust core into Electron, narrow to a specialized shell, or stop.
4. Only then propose a write-capable alpha milestone.

## 7. Decision gates

| Gate | Pass requirement | Failure action |
| --- | --- | --- |
| Measurement validity | Same workload, validated input path, three-run medians, raw artifacts, platform-correct memory units | Do not use the numbers for architecture claims |
| Shell viability | Meets the migration spec's viability gates for memory/CPU/frames/startup after measurement correction | Pause shell expansion; evaluate hybrid core first |
| Transport | Large-payload transport selected from measurements; no accidental fallback path | Redesign before query expansion |
| Read correctness | Zero normalized differences on the expanded captured matrix; exact equality for stable fields | Do not broaden product claims |
| Media correctness | Runtime playback/seek/thumbnail matrix passes or unsupported behavior is explicit | Exclude affected media claims |
| Platform shape | Unsigned/dev artifacts boot or fail precisely on Linux/macOS/Windows | No tri-platform claim |
| Write safety | Explicit approval plus migrations/transactions/recovery/upstream round-trip proof | Stay read-only |
| Production claim | All required subsystems accounted, no silent unsupported operations, performance gates met | Do not call Cove production-ready |

## 8. Performance interpretation rules

A performance gain is justifiable only when it survives these rules:

- compare complete process trees, including helper processes and media workers;
- state whether background/product subsystems are present, absent, disabled, or cost-modelled;
- use the same renderer and fixture wherever the claim is about shell/data-plane architecture;
- report both working-set-style memory and unique/PSS-style memory where available;
- normalize CPU to completed work and report frame/input latency rather than relying on CPU percentage alone;
- report distribution tails, not only medians;
- separate shell advantage from optimizations that would also benefit Electron;
- include installer/update size separately from runtime memory;
- never extrapolate Linux WebKitGTK evidence to WKWebView or WebView2.

The existing migration-spec gates remain the adoption targets. In particular, “not worse” is a viability result, not a justification for migration. A migration case needs a material user-visible or operational win.

## 9. Explicit non-goals for this cycle

Unless evidence and time prove otherwise, this cycle does not claim:

- full Pond product parity;
- personal Library migration;
- write-capable behavior;
- capture/sync/ingest/inference/Agent/archive parity;
- production signing/notarization or a live updater channel;
- macOS/Windows runtime parity from Linux evidence;
- 50,000-Save production evidence on the current 8 GiB control machine;
- replacement UI invention.

## 10. Immediate first actions after merge

1. Create the post-merge adaptation branch and publish this scope.
2. Update `proof-checklist.md` with L0-L4 readiness status.
3. Keep the machine-readable operation inventory artifact current as operations and Cove status change.
4. Scaffold measurement harness v2:
   - input abstraction;
   - startup/first-card marker;
   - frame/input latency probes;
   - memory attribution collectors.
5. Scaffold transport benchmarks before expanding query payloads.
6. Open the core-extraction refactor as the first implementation PR.
7. In parallel, expand oracle scenarios for keyword/ordering/pins/sorts and define the L1 read-alpha surface.

## 11. Bottom line

The next cycle is not “port everything faster.” It is a gated production-adaptation program:

1. make the performance evidence valid;
2. isolate shell cost from renderer/data-plane cost;
3. choose transport on measurements;
4. expand correctness only after the architecture still looks justified;
5. make the shell product-shaped without hiding omitted subsystem cost;
6. treat writes as a separately approved safety milestone.

Those gates did **not** produce a shell win. The correct adaptation is therefore to stop the shell migration as the production path, preserve the validated Rust read/query plane as experimental or possible hybrid infrastructure, and focus production readiness on the upstream Electron application rather than shipping a slower, incomplete Tauri clone.
