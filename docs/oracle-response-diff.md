# Upstream/Cove oracle response diff

- **Status date:** 2026-12-17
- **Scope:** read-only `window.pond.query` responses on a synthetic Pond Library
- **Artifacts:** write raw captures and diff reports only under `/data/cove-shared/bench-artifacts/`; do not commit them.

This harness compares the upstream Electron implementation with Cove Shell's Rust data plane scenario by scenario. It is designed to make response drift precise before any performance measurement is interpreted.

The harness has these pieces:

| Piece | Path | Role |
| --- | --- | --- |
| Shared base scenario matrix | [`apps/desktop/scripts/oracle/scenario-matrix.json`](../apps/desktop/scripts/oracle/scenario-matrix.json) | Canonical six-Save scenario IDs, operations, static inputs, dynamic references, volatile-field declarations, and unordered-array declarations; 96 scenarios total. |
| Rich scenario matrix | [`apps/desktop/scripts/oracle/scenario-matrix-rich.json`](../apps/desktop/scripts/oracle/scenario-matrix-rich.json) | The base scenarios plus structured-filter, note/media, excerpt-anchor, and rich-fixture coverage; 136 scenarios total. |
| Upstream capture | [`apps/desktop/scripts/oracle-window-pond.cjs`](../apps/desktop/scripts/oracle-window-pond.cjs) | Boots the unchanged upstream Electron app and invokes every scenario through `window.pond.query`. |
| Cove capture | [`crates/cove-shell/src/oracle.rs`](../crates/cove-shell/src/oracle.rs) | Runs the same matrix through the real Rust query implementation and exits before creating a Tauri window. |
| Cove renderer capture | [`crates/cove-shell/src/oracle-renderer.js`](../crates/cove-shell/src/oracle-renderer.js) | Boots the Tauri shell with the upstream renderer and runs the same matrix through the real `window.pond.query` adapter path. |
| Comparator | [`apps/desktop/scripts/oracle/compare.cjs`](../apps/desktop/scripts/oracle/compare.cjs) | Produces exact and explicitly normalized diffs. |

No upstream preload or product query handler is modified. The capture script evaluates calls in the real renderer, so upstream responses pass through the same `window.pond.query` IPC boundary used by the product.

The two Cove captures are complementary. `--oracle-report` runs the matrix inside the Rust process without a webview, which is fast but cannot observe adapter behavior: `window.pond.query` revives `Date` objects on `folders.list`, `tags.list`, and `savedViews.list`, and converts Tauri string rejections into `Error` objects carrying the Electron-shaped `Error invoking remote method 'pond:query': ...` message. `--oracle-renderer-report` adds a second webview initialization script that executes the matrix through the real adapter, then reports to Rust to write the artifact and exit; its artifacts use `implementation: "cove-shell-renderer"` plus a `capture` provenance block so they cannot be confused with the non-renderer capture.

## Scenario matrix semantics

Scenario IDs are stable and shared by both implementations. Most inputs are static JSON. Dynamic inputs use an explicit reference object:

```json
{
  "$oracleRef": {
    "scenario": "saves.queryPage.default-limit2-first",
    "path": ["output", "nextCursor"]
  }
}
```

Each implementation resolves references against **its own prior successful outputs**. In particular, page-two cursor scenarios feed each implementation's own cursor into that implementation's page-two call. The artifact records both the input template and the actual resolved input, so this behavior is visible rather than hidden.

Absent inputs remain absent in the artifact envelope. Cove's internal query entry point receives `{}` for them because upstream's shared `QueryParamsSchema` catches absent or otherwise unparsable top-level input to `{}` before any wrapped handler runs; this is an explicit upstream coercion, not a hidden comparator normalization.

A scenario may declare `repeat` for timing probes. Both renderer-boundary runners then invoke the operation repeatedly inside the renderer, record the average renderer-side milliseconds per invocation, and preserve only the final output for response comparison. The correctness matrices do not use `repeat`; it exists so small queries can be measured despite coarse webview timer granularity without changing oracle semantics.

The base matrix currently covers:

- `saves.listPage`, including absent/empty input, null and invalid cursor shapes, keyset page chaining, and limit clamping;
- `saves.queryPage` and `saves.queryIds`, including ascending/descending saved-at order, keyset page chaining, cursor validation, Library mismatch errors, folder/save/untagged/uncategorized/source/saved-since scopes;
- `saves.getMany`, `saves.get`, and `saves.rawJson`, including missing and empty IDs;
- `settings.get` and `library.recent` shell state;
- `saves.filePath` primary-file resolution plus auxiliary, out-of-range, missing-Save, and empty-ID failures;
- `saves.sidebarCounts`, `queue.summary`, `folders.list`, `folders.memberships`, `folders.metadata.get`, `folders.previews`, `folders.downloading`, `folders.summaries`, `tags.list`, `tagGroups.list`, `savedViews.list`, plus the `saves.list`, `saves.query`, `saves.searchFts`, `saves.splitPosts`, `saves.listBlankDocuments`, and `saves.mentionedBy` surfaces;
- `saves.readNote`, `saves.listNoteVersions`, `saves.readNoteVersion`, and `saves.mediaTiming`, including missing-row/null-result paths and validation failures;
- `excerpts.get`, `excerpts.getMany`, and `excerpts.list`, including absent IDs, empty result sets, ULID validation, nested `ids` validation, limit/offset/source-ID validation, and pagination boundaries.

The rich matrix repeats those scenarios and adds coverage for structured filters, nonempty registry/task/post data, note-shaped Saves, blank-document-shaped rows, split posts, fixed-date ranges, canonical source identity, folder scope, color-near matching, aspect ratios, rating coercion, format filters, unsupported-comparator failure, no-files and missing-file `saves.filePath` failures, non-null raw JSON payload preservation, rich `saves.get`, and rich sidebar/queue/tag/folder/view read surfaces. Its note/excerpt slice covers plain-description notes, Markdown files with frontmatter and a repeated title heading, note-version listing/reading/missing versions, a real probed video frame rate, intact/changed/lost text anchoring, unchanged-hash region and PDF fast paths, missing assets, trashed and deleted sources, changed-PDF text extraction, batch hydration, source filtering, and pagination.

Structured filters, standalone keyword/FTS search, generalized ordered-ID queries, split-post reads, note/version/media reads, excerpt hydration and anchoring, folder metadata/preview/summary reads, tag-group reads, mention reads, application settings state, recent-Library state, and Save file-path resolution are implemented in Cove Shell for the captured matrix. `queryPage`/`queryIds` keyword scopes, manual ordering, random ordering, pinned Saves, non-`savedAt` query-page sorts, locked-note decryption, and subtitle loading remain outside the implemented slice. The base six-Save fixture still has null `raw_json`/`raw_slim` on every Save; the rich fixture is the raw-payload fixture.

Changed-PDF re-anchoring uses the same `pdfjs-dist` page-text extraction logic as upstream through a bounded Node helper. In this development harness the helper resolves `pdfjs-dist` from the desktop workspace (or `POND_PDFJS_DIST`) and Node from `POND_NODE_PATH`/PATH; production packaging still needs to bundle that extractor or replace it with a native PDF text implementation. Cove's note reads also remain strictly read-only: upstream can persist description/file-metadata drift while reading a Note, so oracle captures compare post-settled working copies rather than reproducing those bookkeeping writes.

## Artifact encoding

Artifacts use schema `pond-oracle-artifact/v1`. Inputs and outputs are encoded as JSON without collapsing distinctions that JSON cannot represent natively:

- a present `undefined` property is distinct from both `null` and an absent key;
- JavaScript `Date` objects remain typed values rather than silently becoming strings;
- non-finite numbers and bigints have explicit tagged representations;
- product objects that themselves contain the encoding tag key are escaped as entries, so encoding tags cannot collide with data.

Errors serialize the observable `name` and `message`, plus `code` when the implementation exposes one. Error text is not normalized away.

## Exact, normalized, and unordered comparisons

The comparator always reports exact semantic JSON diffs first. Object key order is not significant, but array order is significant for ordered APIs. It then applies only the normalizations declared in the matrix and repeats every one of them in the diff report:

- `saves.queryPage.output.revision` and `saves.queryIds.output.revision` are volatile because `revision` is SQLite `total_changes()` on each process's own connection;
- `saves.sidebarCounts.output.recentlyAdded` is volatile because it depends on wall-clock query time;
- `library.info.output.path` is volatile because it is machine-local;
- `settings.get.output.libraryRoot`, the first `library.recent` output path, and `saves.filePath.output.path` are volatile because they are machine-local absolute paths.

Unordered APIs are reported separately rather than silently treated as ordered:

- `saves.getMany` rows are a hydration lookup keyed by Save ID and upstream does not define input-order preservation;
- `excerpts.getMany` rows are likewise an `IN` hydration lookup with no upstream `ORDER BY` clause;
- `folders.memberships` has no upstream `ORDER BY` clause;
- `tags.list` has no upstream `ORDER BY` clause.

For those operations the report distinguishes an order-only exact mismatch from a substantive order-insensitive mismatch. Arrays inside ordered query APIs remain order-sensitive.

## Current evidence snapshot

The current captured evidence is stronger than the original smoke matrix but still has explicit boundaries:

- Base six-Save renderer-boundary matrix: 96 scenarios, 78 exact matches, 18 exact differences, **96/96 normalized matches and 0 normalized differences**. Every exact-only difference is the declared volatile `output.revision` field.
- Rich frozen-fixture renderer-boundary matrix: 136 scenarios, 104 exact matches, 32 exact differences, **136/136 normalized matches and 0 normalized differences**. Every exact-only difference is the declared volatile `output.revision` field.
- The newly added note/media/excerpt scenarios are exact even before normalization: 23/23 in the base matrix and 44/44 in the rich matrix.
- `revision` is SQLite `total_changes()` on each process's own connection. Upstream Electron can write during maintenance, while Cove opens the index read-only and normally reports `0`. This field is therefore volatile in the comparator; normalized parity is strong evidence, not a claim that the two database connections literally observe the same mutation counter.
- The base upstream artifact recorded 80 successful scenarios and 16 intentional error scenarios; the rich upstream artifact recorded 119 successful scenarios and 17 intentional error scenarios. Neither had dynamic-reference resolution errors. The Cove renderer artifacts match those outcome distributions after normalization.

Current raw artifacts on the measurement machine:

- Base upstream capture: `/data/cove-shared/bench-artifacts/oracle-reads-20261217-batch3/upstream.json`
- Base Cove renderer capture: `/data/cove-shared/bench-artifacts/oracle-reads-20261217-batch3/cove-renderer.json`
- Base diff: `/data/cove-shared/bench-artifacts/oracle-reads-20261217-batch3/diff-renderer.json`
- Rich upstream capture: `/data/cove-shared/bench-artifacts/oracle-rich-reads-20261217-batch3/upstream.json`
- Rich Cove renderer capture: `/data/cove-shared/bench-artifacts/oracle-rich-reads-20261217-batch3/cove-renderer.json`
- Rich diff: `/data/cove-shared/bench-artifacts/oracle-rich-reads-20261217-batch3/diff-renderer.json`

Two renderer-boundary behaviors were discovered only because the matrix runs through the real adapter:

1. Electron's structured-clone IPC revives `Date` objects automatically; the Cove adapter must revive date-shaped wire values at the renderer boundary for folder/tag/view rows.
2. Upstream task-shaped wire objects own an `interactive` key even when its value is `undefined`. Tauri JSON cannot transport `undefined`, so the Rust boundary omits that key. The adapter recursively restores the own key on task-shaped objects before returning data to the renderer. The typed oracle encoding treats present-undefined and absent keys as distinct, which is what exposed the drift.

## Rich fixture and freeze methodology

The rich fixture source is `/data/cove-shared/oracle-rich-fixture/sandbox`, with its build script and manifest beside it. It is synthetic and copied; it is not personal data. It contains 19 Saves, 6 folders, 14 folder memberships, 5 registry tags, 1 tag group, 4 saved views, 47 pipeline tasks, 3 queue generations, and 3 post relations. It covers nested folders, trashed rows, ingesting/failed/skipped rows, note-shaped rows, a blank-document-shaped row, a three-Save split-post group, nonempty tag registry data, saved views, nonempty queue-summary buckets, and nine rows with non-null raw payloads. The batch-3 enrichment adds deterministic plain/Markdown note content, two note versions plus an ignored non-version file, eleven indexed excerpts across text/image-region/PDF states, a small real PDF whose changed text is extracted, and a small real video whose frame rate is probed.

The requested source `working-sandbox-current` was absent when the fixture was built, so the builder used `working-sandbox-proof` and fingerprinted that source byte-for-byte before and after copying. This fallback is recorded in `/data/cove-shared/oracle-rich-fixture/manifest.json` and `README.txt`.

The compared input was not the live rich fixture directly. It was `/data/cove-shared/oracle-rich-frozen/sandbox`, a copy whose freeze manifest is `/data/cove-shared/oracle-rich-frozen/freeze-manifest.json`. The freeze moved 13 pending/deferred/blocked task `next_run_at` values to 2100-01-01 so upstream Electron would not execute synthetic pipeline tasks while the read-only matrix was captured. Task statuses and queue-summary buckets were preserved. The later batch-3 enrichment is recorded in the same freeze manifest. Both implementations were compared against the same frozen working copy, so the comparison is fair, but these transformations must be disclosed with the result.

For a preserved fixture, the upstream capture script intentionally does **not** wait for every row to become `complete`: rich fixtures deliberately contain ingesting, failed, skipped, and deleted rows. It waits for rows to become visible and then captures. Freshly seeded fixtures retain the stricter all-complete wait.

## Capture against the preserved synthetic fixture

The preserved fixture at `/data/tmp/pond-window-inventory-evdX3y` is a synthetic six-image Library, not personal data. The upstream capture treats it as read-only input even though Electron itself is write-capable: the script copies the sandbox, removes the copied Chromium profile, rewrites Library-location JSON inside the copy, and boots only that copy. The preserved directory is never the running sandbox.

Pass `--sandbox-copy` when comparing with Cove. This leaves the booted working copy under the bench-artifacts directory. That matters because upstream Pond is allowed to perform its normal maintenance while it boots: for example, it may backfill missing `blurhash` values in the copied index. The capture waits for the read surface (`saves.listPage`, `saves.queryIds` including its revision, `saves.sidebarCounts`, and `queue.summary`) to remain unchanged for consecutive polls before running the matrix. Running Cove against the same working copy then compares the same post-settled logical fixture rather than confusing upstream maintenance writes with query drift. Choose a working-copy path that does not already exist; the script refuses to overwrite one.

Build the upstream app once, then capture upstream:

```bash
pnpm --filter @pond/desktop build
pnpm --filter @pond/desktop exec electron ./scripts/oracle-window-pond.cjs \
  --sandbox=/data/tmp/pond-window-inventory-evdX3y \
  --sandbox-copy=/data/cove-shared/bench-artifacts/oracle-working-sandbox \
  --output=/data/cove-shared/bench-artifacts/upstream-oracle.json
```

Run the Cove oracle against the same working copy. Cove opens the index read-only and exits before creating the Tauri window:

```bash
CARGO_TARGET_DIR=/data/cove-shared/cargo-target \
cargo run --manifest-path crates/cove-shell/Cargo.toml --locked -- \
  --library-root '/data/cove-shared/bench-artifacts/oracle-working-sandbox/home/Pond/My Pond.pond' \
  --index-db '/data/cove-shared/bench-artifacts/oracle-working-sandbox/app-data/indexes/a14fc0469a34f78009fb20a10f7e40e0.db' \
  --global-db '/data/cove-shared/bench-artifacts/oracle-working-sandbox/app-data/global.db' \
  --oracle-report '/data/cove-shared/bench-artifacts/cove-oracle.json'
```

For the renderer-boundary capture, add the built upstream renderer and a profile directory; the shell boots a real window and exits after writing the artifact (bounded by `--oracle-timeout-ms`, default 240000):

```bash
CARGO_TARGET_DIR=/data/cove-shared/cargo-target \
cargo run --manifest-path crates/cove-shell/Cargo.toml --locked -- \
  --library-root '/data/cove-shared/bench-artifacts/oracle-working-sandbox/home/Pond/My Pond.pond' \
  --index-db '/data/cove-shared/bench-artifacts/oracle-working-sandbox/app-data/indexes/a14fc0469a34f78009fb20a10f7e40e0.db' \
  --global-db '/data/cove-shared/bench-artifacts/oracle-working-sandbox/app-data/global.db' \
  --renderer-root /data/workspace/cove/apps/desktop/out/renderer \
  --profile-dir /data/cove-shared/bench-artifacts/oracle-renderer-profile \
  --offscreen \
  --oracle-renderer-report '/data/cove-shared/bench-artifacts/cove-oracle-renderer.json'
```

Both oracle modes accept `--oracle-matrix <file>` to run a different scenario matrix file; the embedded shared matrix is the default.

Compare them:

```bash
node apps/desktop/scripts/oracle/compare.cjs \
  --upstream /data/cove-shared/bench-artifacts/upstream-oracle.json \
  --cove /data/cove-shared/bench-artifacts/cove-oracle.json \
  --output /data/cove-shared/bench-artifacts/oracle-diff.json
```

The comparator exits zero when it successfully produces a report, even if the implementations differ. The report is evidence, not a pass/fail gate by itself.

## Seeding a fresh synthetic sandbox

With no `--sandbox` argument, the upstream capture creates a throwaway sandbox and seeds the same six synthetic images in three folders used by the inventory harness:

```bash
pnpm --filter @pond/desktop exec electron ./scripts/oracle-window-pond.cjs \
  --output=/data/cove-shared/bench-artifacts/upstream-oracle-fresh.json
```

To preserve that fresh sandbox for a Cove run, set `POND_KEEP_SANDBOX=1`:

```bash
POND_KEEP_SANDBOX=1 \
pnpm --filter @pond/desktop exec electron ./scripts/oracle-window-pond.cjs \
  --output=/data/cove-shared/bench-artifacts/upstream-oracle-fresh.json
```

The launcher prints `POND_SANDBOX_KEPT <path>`. A fresh sandbox has not been through a prior upstream maintenance pass, so the first upstream capture may backfill index fields while it settles. For a strict comparison, keep that sandbox, reuse it as the `--sandbox` source with a new `--sandbox-copy`, and run Cove against the new working copy as above. Inside a kept sandbox:

- the Library is normally `<sandbox>/home/Pond/My Pond.pond`;
- the index database is under `<sandbox>/app-data/indexes/<library-id>.db`;
- the global database is `<sandbox>/app-data/global.db`.

Read the Library ID from `<library>/metadata.json`; do not guess it. A later upstream run can reuse the preserved sandbox through `--sandbox=<path>` because the script boots a disposable copy. Never point the harness at a personal Library.

## Targeted verification

```bash
node --test \
  apps/desktop/scripts/oracle/format.test.cjs \
  apps/desktop/scripts/oracle/compare.test.cjs
CARGO_TARGET_DIR=/data/cove-shared/cargo-target \
  cargo test --manifest-path crates/cove-shell/Cargo.toml --locked
```

These tests cover the typed encoding, undefined/null/absence behavior, scenario-reference resolution, ordered/unordered comparison semantics, volatile-field normalization, and matrix integrity.
