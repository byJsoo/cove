# Cove execution plan

**Status date:** 2026-12-17  
**Current cycle:** evidence-collection and final review completed  
**Canonical experiment contract:** [`docs/tauri-port-spec.md`](tauri-port-spec.md)  
**Operational proof map:** [`docs/proof-checklist.md`](proof-checklist.md)

This document is the control plane for the current Cove execution cycle. It consolidates the existing specification, probe evidence, upstream-renderer shell evidence, Electron baseline, and operating constraints into one plan. It does not replace the spec or proof checklist; it decides how the next work is sequenced and reviewed.

## 1. Mission for this cycle

Cove is testing whether a Tauri shell plus a Rust data plane can make Pond materially smaller, lighter, and smoother without changing Save semantics, degrading media, or inventing a replacement interface.

The current cycle is **not** an attempt to complete a full Pond port. Its goal is to produce the strongest feasible evidence-backed answer to the sharpened vertical-slice question:

> Can the shell match the upstream Electron oracle closely enough, and does its complete process tree actually win when both shells render the same controlled Library?

Success means verified evidence, not optimistic scope claims. A negative or mixed result is still a useful result if it is measured honestly.

## 2. Acceptance targets

Ordered by value:

1. **Oracle response diff harness** for the implemented `window.pond` query surface, with exact and normalized comparisons on the same synthetic fixture.
2. **Initial oracle findings** for the core Save read path: `saves.listPage`, `saves.queryPage`, `saves.queryIds`, `saves.getMany`, `saves.get`, and `saves.rawJson`.
3. **Correctness fixes for already-implemented reads** where the oracle or code audit shows drift, especially sidebar counts, complete/deleted filtering, notes semantics, cursor/null behavior, and task hydration.
4. **Comparable shell benchmark harness** that measures the complete Tauri/WebKit process tree using the same 100/5,000-Save image-grid corpora and scenario structure as the Electron baseline.
5. **At least one defensible shell performance measurement** at 100 Saves and, if time and resources allow, 5,000 Saves. Three independent runs and warm/fresh profile comparison are preferred but not required before reporting preliminary evidence.
6. **A final evidence report** updating the proof checklist, explaining exactly what passed, what failed, what remains unknown, and whether the Tauri/Rust direction deserves another cycle.

Stretch-target outcome:

- structured filter equivalence: implemented and included in the 66-scenario rich oracle matrix;
- keyword/FTS equivalence: still open;
- manual ordering, random ordering, pins, and generalized cursors: still open;
- adapter completeness and mailbox replay semantics: partially advanced through renderer-boundary oracle capture, still not complete;
- media protocol parity beyond the original narrow image path: advanced for confined file/range/cache-hit behavior, still not full generation/video parity;
- upstream-shaped thumbnail generation and cache behavior: still open;
- real video range playback through the renderer: still open;
- three-run benchmark medians: achieved for fresh profiles at 100 and 5,000 Saves; warm-profile comparison still open;
- 5,000-Save shell evidence: achieved within the Linux x64 image-grid benchmark scope.

Explicitly out of scope for this cycle:

- writes, ingest, sync, capture, inference, archive replay, updater behavior, or migration of personal Libraries;
- full product parity;
- macOS/WKWebView or Windows/WebView2 product claims;
- 50,000-Save evidence on this 8 GiB host;
- claims based only on the small Rust launcher process rather than the complete webview process tree.

## 3. Milestones

| Milestone | Output | Gate |
| --- | --- | --- |
| M0. Control plane | This document, consolidated context, cleaned workspace, parallel-lane ownership | Complete |
| M1. Oracle harness | Upstream capture script, Cove oracle mode, comparator, raw artifacts | Complete |
| M2. Core query parity | 73/73 base and 92/92 rich normalized scenario parity through the renderer boundary | Complete for the implemented read/query slice |
| M3. Benchmark harness | Shell process-tree sampler and scenario driver comparable to the Electron baseline | Complete |
| M4. Benchmark evidence | Three fresh-profile shell runs at 100 and 5,000 Saves against the prepared corpora | Complete with input-method caveats |
| M5. Query expansion | Structured filter implementation and rich-matrix coverage | Complete for structured filters; keyword/ordering/pins remain open |
| M6. Final review | Updated proof checklist, verdict, raw evidence index, and next/stop recommendation | Complete in [`vertical-slice-review.md`](vertical-slice-review.md) |

## 4. Parallel lanes and ownership

The implementation is split so workers do not share broad file ownership. The central integrator may reassign boundaries when a dependency requires it.

| Lane | Scope | Primary files | Dependency |
| --- | --- | --- | --- |
| L0 | Control plane, integration, review, final verdict | `docs/execution-plan.md`, `docs/proof-checklist.md`, final evidence docs | none |
| L1 | Upstream oracle capture and comparator | `apps/desktop/scripts/oracle*`, `docs/oracle*` | none |
| L2 | Cove oracle mode | `crates/cove-shell/src/oracle.rs`, narrow CLI wiring in `src/main.rs` | coordinates with L1 on artifact schema |
| L3 | Core read correctness | `crates/cove-shell/src/db.rs` or its split modules, focused tests | depends on L1/L2 schema only for validation |
| L4 | Shell benchmark runner | `apps/desktop/scripts/benchmark-shell*`, package script, process sampler | independent; uses shell binary but not query internals |
| L5 | Shell bench-mode scenario driver | `crates/cove-shell/src/adapter.js`, narrow boot/config/report wiring | coordinates with L4 on scenario markers |
| L6 | Adapter surface completeness | `crates/cove-shell/src/adapter.js`, dispatch registry in `src/main.rs` | conflicts with L5 in `adapter.js`; sequence or assign one owner |
| L7 | Media protocol and thumbnail research/implementation | `crates/cove-shell/src/protocol.rs`, possible new thumbnail module | independent of DB lanes |
| L8 | Query semantics expansion | future `db/` submodules for filters, keywords, ordering | requires a serial `db.rs` split first |

### Conflict rules

- Do not start broad filter/keyword/ordering implementation in the un-split `db.rs` while multiple lanes are active.
- If `db.rs` is split, that split must be small, mechanical, and integrated before dependent lanes begin.
- `adapter.js` and `src/main.rs` are high-conflict files; only one implementation lane may own each at a time unless changes are strictly additive and coordinated.
- Evidence artifacts must be additive and uniquely named.

## 5. Gatekeeping protocol

The control-plane owner is the integration gate. No worker result is accepted on its own claim.

Every accepted slice must have:

1. a narrow diff with no unrelated edits;
2. a clear statement of what is proven and what is not;
3. targeted tests or runnable evidence;
4. no personal Library data, secrets, tokens, or machine-private paths baked into committed artifacts;
5. Rust formatting/clippy/tests for Rust changes;
6. upstream TypeScript checks when upstream scripts or package metadata change;
7. a central review of the actual diff before integration.

Workers may commit locally in isolated branches/worktrees. They must not push directly to `main`. The control-plane owner integrates, verifies, cleans up, and publishes.

## 6. Measurement discipline

- Use synthetic Libraries only.
- Preserve raw JSON artifacts before summarizing them.
- Treat upstream Electron as the behavioral oracle.
- Keep exact response equality separate from explicitly normalized semantic equality.
- Do not hide volatile fields; list every normalization.
- Measure complete process trees, including WebKit helper processes.
- Label Linux x64 WebKitGTK results as Linux x64 WebKitGTK evidence only.
- Do not compare sub-millisecond smoke timings from the six-Save fixture with the Electron baseline.
- Do not claim tri-platform support from a Linux-only measurement.

## 7. Resource discipline

This execution environment has a 20 GiB persistent disk. The control plane must keep enough free space for builds and benchmark corpora.

Rules:

- Reuse the canonical checkout at `/data/workspace/cove` for integration.
- Use isolated worktrees for parallel implementation, then remove clean integrated worktrees promptly.
- Do not delete unverified or unintegrated work.
- Prefer one shared Cargo target location for repeated shell builds when practical.
- Do not run multiple full release builds or full `pnpm check` runs concurrently on this 4 vCPU/8 GiB host.
- Remove generated build output after evidence collection when it is no longer needed, but preserve source fixtures and raw evidence.
- Check `df -h /data` before launching heavy lanes.

## 8. Current known evidence baseline

- Upstream Electron baseline: [`docs/electron-baseline.md`](electron-baseline.md).
- `window.pond` slice inventory: [`docs/window-pond-inventory.md`](window-pond-inventory.md).
- First upstream-renderer shell boot verdict: [`docs/upstream-renderer-shell.md`](upstream-renderer-shell.md).
- Oracle harness and current normalized-parity evidence: [`docs/oracle-response-diff.md`](oracle-response-diff.md).
- End-of-cycle evidence review and adapt decision: [`docs/vertical-slice-review.md`](vertical-slice-review.md).
- Shell implementation map: [`crates/cove-shell/README.md`](../crates/cove-shell/README.md).
- Compatibility-probe evidence: [`docs/compatibility-matrix.md`](compatibility-matrix.md).

The shell has booted the unchanged upstream renderer on Linux x64, reached normalized oracle parity on the captured base/rich matrices, and produced three-run fresh-profile process-tree measurements at 100 and 5,000 Saves. That is scoped vertical-slice evidence only. It is not product parity, not a decisive performance verdict, not write safety, and not tri-platform evidence.

## 9. Review decision required at the end

The final report for this cycle must classify the direction as one of:

- **continue:** oracle parity is close enough and process-tree evidence shows a meaningful win;
- **adapt:** the architecture is promising but requires scoped changes before another measurement cycle;
- **stop:** the evidence does not justify further Tauri/Rust data-plane work;
- **unknown:** the cycle did not produce enough trustworthy evidence to decide.

The evidence points to **adapt** rather than an unconditional continue: oracle parity is close enough for measurement, but the process-tree evidence is mixed and input-method caveats prevent a decisive performance claim. The final report must cite raw artifacts, not only summaries.
