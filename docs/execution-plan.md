# Cove execution plan

**Status date:** 2026-12-17  
**Current cycle:** maximum feasible verified progress in one focused execution window  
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

Stretch targets, only after the critical path is stable:

- structured filter equivalence;
- keyword/FTS equivalence;
- manual ordering, random ordering, pins, and generalized cursors;
- adapter completeness and mailbox replay semantics;
- media protocol parity beyond the current narrow image path;
- upstream-shaped thumbnail generation and cache behavior;
- real video range playback through the renderer;
- warm-profile and three-run benchmark medians;
- 5,000-Save shell evidence.

Explicitly out of scope for this cycle:

- writes, ingest, sync, capture, inference, archive replay, updater behavior, or migration of personal Libraries;
- full product parity;
- macOS/WKWebView or Windows/WebView2 product claims;
- 50,000-Save evidence on this 8 GiB host;
- claims based only on the small Rust launcher process rather than the complete webview process tree.

## 3. Milestones

| Milestone | Output | Gate |
| --- | --- | --- |
| M0. Control plane | This document, consolidated context, cleaned workspace, parallel-lane ownership | Complete before implementation lanes start |
| M1. Oracle harness | Upstream capture script, Cove oracle mode, comparator, raw artifacts | Gate 2 |
| M2. Core query parity | Exact or explicitly normalized parity for the core Save read path, or a precise failure list | Gate 2 |
| M3. Benchmark harness | Shell process-tree sampler and scenario driver comparable to the Electron baseline | Gate 3 |
| M4. Benchmark evidence | Raw shell baseline JSON plus summary at 100 Saves, then 5,000 Saves if feasible | Gate 3 |
| M5. Query expansion | Additional exact filters/keywords/ordering only where time remains and ownership is isolated | Gates 2/4 |
| M6. Final review | Updated proof checklist, verdict, raw evidence index, and next/stop recommendation | Review |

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
- Shell implementation map: [`crates/cove-shell/README.md`](../crates/cove-shell/README.md).
- Compatibility-probe evidence: [`docs/compatibility-matrix.md`](compatibility-matrix.md).

The shell has booted the unchanged upstream renderer on Linux x64 for a narrow six-Save image grid/details path. That is smoke evidence only. It is not oracle equivalence, product parity, scale evidence, or a performance verdict.

## 9. Review decision required at the end

The final report for this cycle must classify the direction as one of:

- **continue:** oracle parity is close enough and process-tree evidence shows a meaningful win;
- **adapt:** the architecture is promising but requires scoped changes before another measurement cycle;
- **stop:** the evidence does not justify further Tauri/Rust data-plane work;
- **unknown:** the cycle did not produce enough trustworthy evidence to decide.

The review must cite raw artifacts, not only summaries.
