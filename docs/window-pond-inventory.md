# `window.pond` inventory for the read-only vertical slice

**Status date:** 2026-12-15  
**Evidence:** [`inventory/window-pond-inventory-linux-x64-electron-44.json`](inventory/window-pond-inventory-linux-x64-electron-44.json)  
**Method:** [`apps/desktop/scripts/inventory-window-pond.cjs`](../apps/desktop/scripts/inventory-window-pond.cjs) plus the opt-in preload recorder in [`apps/desktop/src/preload/index.ts`](../apps/desktop/src/preload/index.ts)

This document is the first exact inventory for Gate 2. It answers: **what does the real upstream renderer actually ask for when it boots the Library grid and opens one image preview?**

It is not a full parity API inventory. It is the minimum evidence-backed boundary for the first read-only Tauri/Rust slice. The compatibility adapter must still record operations when the Tauri slice first boots, because runtime evidence beats this static-plus-Electron inventory if they disagree.

**Update:** the first Tauri runtime comparison now exists in [`upstream-renderer-shell.md`](upstream-renderer-shell.md). It covers the same 22 distinct boot query names and, at session level, all six distinct preview query names for the narrow image fixture, subject to the payload-equivalence caveats documented there.

## Measured setup

The recorder launched the built Electron app on Linux x64, Electron 44.4.0, in a throwaway sandbox. It seeded six synthetic image Saves in three folders, reloaded into a fresh Library-grid boot, waited five seconds, then opened the first card's preview.

Measured totals:

| Stage | Events | Distinct query operations | Distinct non-query methods |
| --- | ---: | ---: | ---: |
| Fresh Library-grid boot | 68 | 22 | 27 |
| Open one image preview | 12 | 6 | 3 |

The small fixture is deliberate. It establishes the boot contract without confusing inventory with scale benchmarking. Scale belongs to Gate 3.

## Key finding

The real renderer does **not** boot from only the speculative nine-operation list in the spec. Even a six-Save Library grid requests 22 distinct query operations because the upstream shell includes sidebar state, workspace state, queue/health indicators, Fish/Canvas rails, notifications, and updater state.

That means the first Tauri adapter has three honest choices:

1. implement the read operations and return correct fixture-backed data;
2. stub ambient operations with explicit empty/read-only values;
3. omit subsystems only if the renderer still boots and every omission is written down.

What it cannot do is pretend that `library.info`, `settings.getPrefs`, `saves.queryPage`, and media URLs are the whole compatibility surface.

## Boot query operations

### Core Library/grid reads

These operations are required for the grid to be correct, not merely to avoid crashes.

| Operation | Why the renderer needs it | Slice disposition |
| --- | --- | --- |
| `settings.getPrefs` | Loads window, viewer, search, folder-view, startup, recents, and UI preferences before the boot cover can dismiss. | Fixture-backed read. Preference mutation may be memory-only in the read-only slice. |
| `library.info` | Boot gate and identity/path information for the active Library. | Implement exactly from the synthetic Library. |
| `saves.listPage` | Bootstraps the Save pool in pages of up to 250 rows. Rows are broad `SavePatch` wire rows, not narrow card DTOs. | Implement exactly, including cursor shape, ordering, total, and hydration fields required by the schema. |
| `saves.queryPage` | Executes the active grid query and returns ordered IDs, total, revision, Library ID, and cursor. | Implement exactly for the first fixture corpus. This is the hot query path. |
| `saves.getMany` | Hydrates IDs returned by `saves.queryPage` into the Save pool and refreshes visible rows. | Implement exact row shape and missing-row behavior. |
| `folders.list` | Loads the folder tree for sidebar, folder routes, and card/folder presentation. | Implement read-only. |
| `folders.memberships` | Loads save-to-folder memberships used by filtering, joining, and folder presentation. | Implement read-only. |
| `saves.sidebarCounts` | Computes Library/Inbox/Trash/tag/folder-adjacent counts for the sidebar. | Implement exactly enough for the fixture comparison. |
| `savedViews.list` | Loads saved views shown in the sidebar. | Implement read-only, or an empty fixture-backed list if the first corpus has none. |
| `tags.list` | Loads tags for sidebar/filter state. | Implement read-only. |
| `tagGroups.list` | Loads tag grouping metadata. | Implement read-only, or an empty fixture-backed list if unused. |

### Ambient shell reads measured during boot

These are not the grid query path, but the real upstream renderer asked for them before the five-second boot sample ended. Omitting them without a shim changes the product surface being measured.

| Operation | Source surface | Slice disposition |
| --- | --- | --- |
| `library.recent` | Workspace/Library menu. | Return the active synthetic Library only, or an exact empty shape if unused. |
| `saves.listBlankDocuments` | Blank-document/menu state. | Empty list is acceptable for an image fixture. |
| `queue.summary` | Sidebar/rail download and pipeline indicators. | Static empty/idle summary; document the substitution. |
| `libraryHealth.overview` | Notification/progress health signal. | Static healthy overview; document the substitution. |
| `accounts.list` | Source/account state used by shell/sidebar surfaces. | Empty list; source sync is a non-goal. |
| `canvases.list` | Canvas rail/sidebar state. | Empty list; Canvas is a non-goal. |
| `fish.list` | Fish rail/sidebar state. | Empty list; Fish/Agent are non-goals. |
| `fish.sections` | Fish section ordering/grouping. | Empty list. |
| `notifications.list` | Notification center state. | Empty list. |
| `updates.currentNotice` | Updater notice replay. | `null` in the slice. |
| `updates.lastInstall` | Update outcome announcement. | `null`/absent according to the upstream response contract. |

## Boot non-query methods

The inventory also shows that the compatibility layer is not just `query()`. These methods or subscriptions must exist, even when their correct first-slice implementation is a no-op.

### Required for lifecycle, identity, or data freshness

| Member | Why it matters | Slice disposition |
| --- | --- | --- |
| `systemLocale` | Plain property used by date/number formatting. It is not instrumented because it is not a function. | Provide the correct locale string or `undefined`. |
| `libraryId()` | Synchronous Library-scoped cache/key construction. Called repeatedly. | Must remain synchronous in the first adapter unless the renderer is changed. |
| `rendererReady()` | Tells the shell the renderer finished bootstrapping. | No-op or forward to the Tauri shell. |
| `onPrefsChanged()` | Preference update subscription. | Return a working unsubscribe; no events are needed for static fixture prefs. |
| `onSyncAction()` | Main-to-renderer data invalidation/streaming for Saves, folders, tags, and shell state. Multiple independent subscribers use it. | Implement the event shape. A read-only fixture can emit nothing, but subscription/unsubscription must work. |
| `onFullScreenChange()` | Toggles shell-level document attributes. | Implement subscription; no event required initially. |

### Shell integration methods measured during boot

These can be no-op subscriptions in a controlled read-only slice, but they must exist because the upstream renderer subscribes during boot.

| Member | Slice disposition |
| --- | --- |
| `machinePace()` / `onMachinePace()` | Return a valid conservative wire shape; no dynamic events required. |
| `sendMenuRecents()` / `onMenuOpenSave()` | Accept and drop recents; no native menu integration required for the first slice. |
| `onMenuAction()` | No-op subscription unless testing native-menu parity. |
| `onShortcutAction()` | No-op subscription; in-renderer shortcuts still need local keyboard behavior. |
| `onNavigate()` | No-op subscription unless testing external navigation/deep links. |
| `onNavigationSwipe()` | No-op subscription; platform swipe parity is a later Gate 5 item. |
| `onOpenFiles()` | No-op subscription; file import is a non-goal. |
| `onEditUndoRequested()` / `onEditRedoRequested()` | No-op subscriptions; Undo is a write subsystem. |
| `onUpdateNotice()` | No-op subscription. |
| `appInfo()` | Return valid name/version/platform/arch/user/package metadata. |
| `onLibrarySwitch()` | No-op subscription; switching Libraries is outside the first slice. |
| `onSyncStatus()` | No-op subscription; source sync is outside the first slice. |
| `onPreviewNeighborRequested()` | No-op subscription; separate preview windows are outside the first overlay slice. |
| `onNotifications()` | No-op subscription. |
| `onFish()` / `onFishOpen()` | No-op subscriptions. |
| `onAgentFilter()` / `onAgentCite()` / `onAgentOverlay()` | No-op subscriptions; Agent is a non-goal. |

`window.__pondShell` is a separate exposed value, not part of `window.pond`. The boot shell reads it before React paint for theme/background/foreground/accent/contrast. A Tauri slice must provide it or deliberately freeze the same shell-hint values.

## Preview operations measured

Opening one image Save produced these additional query operations:

| Operation | Why it appears | Slice disposition |
| --- | --- | --- |
| `saves.mentionedBy` | Finds Notes that mention the open Save. | Implement exact empty/nonempty result for the fixture. |
| `excerpts.list` | Loads excerpt associations for the detail surface. | Implement exact empty/nonempty page result for the fixture. |
| `saves.rawJson` | Lazily hydrates the full capture payload beyond the list row's trimmed `rawSlim`. | Implement for preview fidelity, or document preview metadata as omitted. |
| `saves.sidebarCounts` | Recomputed after selection/recent state changed. | Already part of boot contract. |
| `settings.setPrefs` | Records the visit in `saveRecents`. This is a write, but not a Library write. | Memory-only adaptation is acceptable under the spec; label it visibly. |
| `queue.summary` | Ambient polling, not preview-specific. | Static idle summary. |

Preview also re-used `onSyncAction`, `onMenuAction`, and `sendMenuRecents`.

The important preview finding is that even an image detail view is not purely passive. It updates recents through preferences and hydrates relationships/metadata. A read-only slice can keep those writes in memory, but it cannot claim the renderer is untouched if it blocks them.

## Static operations that did not fire in this small fixture but remain in the first contract

The measured run had only six Saves, so it did not exercise every paging/navigation branch. Static control-flow evidence keeps these operations in the slice contract:

| Operation | Why it remains required |
| --- | --- |
| `saves.queryIds` | Result navigation asks for the full ordered ID set when preview stepping needs IDs beyond the loaded pages. |
| `saves.queryCount` | Benchmark/harness validation and simple count checks use it; smart-folder UI also uses it. It is cheap to implement once `queryPage` exists. |
| `saves.get` | Single-Save hydration/verification paths use it even though the first grid path primarily uses `getMany`. |
| `saves.list` | Full-pool fallback and other Library maintenance paths use it. It does not need to be hot in the first slice, but unsupported-operation behavior should be deliberate. |

Scrolling beyond the first page reuses `saves.queryPage` with a cursor and then hydrates with `saves.getMany`. The operation names do not change, but cursor correctness is mandatory: `value`, `id`, optional `rank`, `libraryId`, and `sortSignature` must round-trip exactly.

## Media transport is separate from `window.pond`

Card media does not use query operations. The renderer constructs URLs directly:

```text
pond://<save-id>/<url-encoded-file-path>?v=<sha256-prefix>
pond://<save-id>/<url-encoded-file-path>?v=<sha256-prefix>&tw=<bucket>&tv=<cache-version>
pond://<save-id>/<url-encoded-file-path>?preview=<width>&tv=<cache-version>
```

The first slice therefore needs a platform-aware replacement for the Electron custom protocol before any performance result means anything:

- exact path resolution confined to the active synthetic Library;
- correct MIME types;
- byte-range support for media;
- cache validation using the file hash/version parameters;
- thumbnail-width behavior for `tw` and `tv`;
- renderer-safe preview behavior for `preview`;
- Windows-compatible host/origin mapping.

This is the media plane measured in the compatibility probe, not an IPC operation.

## Read-only adapter boundary

The minimum honest adapter for the first upstream-renderer slice is:

### Implement with real fixture-backed reads

- `library.info`
- `settings.getPrefs`
- `saves.listPage`
- `saves.queryPage`
- `saves.queryIds`
- `saves.queryCount`
- `saves.get`
- `saves.getMany`
- `saves.sidebarCounts`
- `saves.mentionedBy`
- `saves.rawJson`
- `folders.list`
- `folders.memberships`
- `savedViews.list`
- `tags.list`
- `tagGroups.list`
- `excerpts.list`

### Return deliberate empty/static read-only values

- `library.recent`
- `saves.listBlankDocuments`
- `queue.summary`
- `libraryHealth.overview`
- `accounts.list`
- `canvases.list`
- `fish.list`
- `fish.sections`
- `notifications.list`
- `updates.currentNotice`
- `updates.lastInstall`

### Adapt in memory only

- `settings.setPrefs` for `saveRecents` and cosmetic preference writes. It must not write the Library or upstream settings files.

### Provide as shell no-ops or static values

All boot methods in the tables above, especially `libraryId`, `rendererReady`, `onSyncAction`, `onPrefsChanged`, `machinePace`, `appInfo`, and the menu/navigation/subscription methods.

### Fail loudly

Every write or unsupported subsystem operation should fail loudly rather than silently succeeding. That includes `tx`, `batch`, Undo, ingest/import, folder mutation, save mutation, source sync, capture, Agent, downloads, conversion, share links, and archive operations.

## How to reproduce the inventory

Build the desktop app, then run the recorder:

```bash
pnpm --filter @pond/desktop build
pnpm --filter @pond/desktop inventory:window-pond -- \
  --output="$PWD/docs/inventory/window-pond-inventory-linux-x64-electron-44.json"
```

The recorder is opt-in measurement tooling. `POND_WINDOW_INVENTORY=1` causes the main process to pass `--pond-window-inventory` into the primary preload. The preload then records operation names and exposes `window.__pondInventory` only in that measurement mode. It does not record query payloads, so secrets and user data are not copied into inventory artifacts.

## Caveats

- This is Linux x64 Electron evidence, not a Tauri result.
- The fixture has six image Saves and three folders. It proves boot shape, not scale behavior.
- The inventory records operation names, not input payloads. Query contract correctness still has to be tested against schemas and fixture results.
- Some ambient operations are timing-dependent. `queue.summary`, for example, can repeat during a longer sample.
- The final source of truth must be the Tauri adapter's own runtime log when the real renderer first boots in the Tauri shell.
