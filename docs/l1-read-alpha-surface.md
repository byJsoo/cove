# Cove L1 read-alpha operation surface

**Status:** proposed exact scope for the measurement-valid read alpha  
**Date:** 2026-12-17  
**Source inventory:** [`inventory/operations-inventory.json`](inventory/operations-inventory.json)  
**Machine-readable artifact:** [`inventory/l1-read-alpha.json`](inventory/l1-read-alpha.json)

This document defines the first production-shaped read surface. It is deliberately narrower than Pond product parity: browsing, search, details, media reading, shell boot state, and ambient read-only indicators. It is the implementation checklist for L1 in [`production-adaptation-scope.md`](production-adaptation-scope.md), not a claim that these operations already work.

## Disposition rules

- **Exact reads** must be fixture-backed and oracle-covered before correctness is claimed.
- **Ambient static reads** may return explicit empty, idle, disconnected, or unavailable values only because their owning subsystem is outside L1. The response must make that state visible rather than pretending capture/sync/conversion/update work happened.
- **Writes** fail loudly. The sole current exception is `settings.setPrefs`, which may remain a labelled memory-only adaptation for recents and cosmetic preference writes required by the unchanged renderer.
- **Deferred reads** are outside L1 unless runtime evidence proves the scoped renderer path needs them. Unsupported operations must fail explicitly.

## Exact reads required for L1

There are 35 exact-read operations. Current status comes from the generated inventory and will change as implementation lands.

| Operation | Upstream access | Cove status now | Why it is in L1 |
| --- | --- | --- | --- |
| `settings.getPrefs` | read | implemented | boot preferences and viewer/grid behavior |
| `settings.get` | read | implemented | application settings state used across shell surfaces |
| `library.info` | read | implemented | active Library identity, path, and boot gate |
| `library.recent` | read | implemented | recent Library list used by workspace and menu state |
| `saves.listPage` | read | implemented | full Save-pool paging fallback and boot hydration |
| `saves.list` | read | implemented | bounded full-list fallback used by maintenance and navigation paths |
| `saves.queryPage` | read | implemented | hot grid query page path |
| `saves.queryIds` | read | implemented | ordered full-result ID navigation path |
| `saves.queryCount` | read | implemented | count-only query validation and smart-folder UI |
| `saves.query` | read | implemented | legacy/generalized ordered-ID query path still used by renderer features |
| `saves.searchFts` | read | implemented | keyword/FTS search correctness |
| `saves.get` | read | implemented | single-Save hydration and verification |
| `saves.getMany` | read | implemented | visible-card and detail hydration |
| `saves.sidebarCounts` | read | implemented | sidebar Library/Inbox/Trash/tag/folder counts |
| `saves.rawJson` | read | implemented | detail-view raw capture payload fidelity |
| `saves.splitPosts` | read | implemented | split-post read behavior used by browsing and details |
| `saves.mentionedBy` | read | implemented | Notes that mention an open Save |
| `saves.listBlankDocuments` | read | implemented | blank-document/menu read state |
| `saves.readNote` | read | implemented | text/note detail rendering |
| `saves.readNoteVersion` | read | implemented | note-version detail rendering |
| `saves.listNoteVersions` | read | implemented | note-version list rendering |
| `saves.mediaTiming` | read | implemented | video frame-rate/timing behavior in the media viewer |
| `saves.filePath` | read | implemented | read-only file-location resolution for detail/menu behavior |
| `excerpts.list` | read | implemented | excerpt associations in detail surfaces |
| `excerpts.get` | read | implemented | single excerpt hydration |
| `excerpts.getMany` | read | implemented | batch excerpt hydration |
| `folders.list` | read | implemented | folder tree and sidebar correctness |
| `folders.memberships` | read | implemented | save/folder membership correctness |
| `folders.metadata.get` | read | implemented | folder description/metadata presentation |
| `folders.previews` | read | implemented | folder preview presentation |
| `folders.summaries` | read | implemented | folder summary presentation |
| `savedViews.list` | read | implemented | saved-view sidebar correctness |
| `tags.list` | read | implemented | tag sidebar/filter correctness |
| `tagGroups.list` | read | implemented | tag-group sidebar correctness |
| `queue.summary` | read | implemented | ambient queue/pipeline indicator read shape |

`saves.loadSubtitles` is deliberately not an L1 read despite its name: upstream opens a file picker, imports `.vtt`/`.srt` bytes, converts SRT to VTT, and persists a replacement subtitle file through `persistSave`. It is classified as a review/write-capable operation and remains outside the read-only alpha.

## Ambient static reads required for shell compatibility

There are 30 ambient operations. They are part of the adapter contract because the unchanged renderer asks for shell state even when the owning subsystem is disabled in the alpha.

| Operation | Upstream access | Cove status now | Static-state rationale |
| --- | --- | --- | --- |
| `accounts.list` | read | stubbed | empty source-account state while capture/sync is out of scope |
| `canvases.list` | read | stubbed | empty Canvas rail state while Canvas is out of scope |
| `fish.list` | read | stubbed | empty Fish rail state while Fish/Agent are out of scope |
| `fish.sections` | hidden | stubbed | empty Fish section ordering while Fish/Agent are out of scope |
| `notifications.list` | hidden | stubbed | empty notification-center state |
| `updates.currentNotice` | hidden | stubbed | no updater notice in the read-only alpha |
| `updates.lastInstall` | hidden | stubbed | no update-install outcome in the read-only alpha |
| `libraryHealth.overview` | read | stubbed | healthy/static Library overview until repair workflows exist |
| `librarySync.status` | read | missing | disabled/disconnected sync status while sync is out of scope |
| `librarySync.iCloud` | read | missing | disabled iCloud sync status while sync is out of scope |
| `sources.overview` | read | missing | empty source overview while capture/sync is out of scope |
| `sources.recent` | read | missing | empty recent-source state while capture/sync is out of scope |
| `downloads.activity` | read | missing | empty download activity while ingest is out of scope |
| `downloads.history` | read | missing | empty download history while ingest is out of scope |
| `downloads.ingestingOrFailed` | read | missing | empty ingest/failure state while ingest is out of scope |
| `transferJobs.list` | read | missing | empty transfer-job state while import/export is out of scope |
| `conversion.capabilities` | read | missing | explicit unavailable/empty conversion capability shape |
| `conversion.presets` | read | missing | empty conversion preset list while conversion is out of scope |
| `conversion.status` | read | missing | idle conversion status while conversion is out of scope |
| `watches.list` | read | missing | empty watch-folder state while auto-import is out of scope |
| `watches.resolve` | read | missing | empty watch-resolution state while auto-import is out of scope |
| `shareLinks.list` | read | missing | empty share-link list while sharing is out of scope |
| `settings.getOnboarded` | read | missing | fixture/application onboarding state |
| `settings.globalShortcutStatus` | read | missing | unavailable/disabled global-shortcut status until native integration exists |
| `pipeline.status` | read | missing | idle pipeline status while ingest is out of scope |
| `pipeline.inflight` | read | missing | empty in-flight pipeline state while ingest is out of scope |
| `queue.attempts` | read | missing | empty queue attempt history while ingest is out of scope |
| `queue.generations` | read | missing | empty generation list while ingest is out of scope |
| `queue.sourceGates` | read | missing | empty source-gate state while capture/sync is out of scope |
| `autoImport.status` | read | missing | disabled auto-import status while auto-import is out of scope |

## Deferred read operations

The inventory contains 110 upstream-classified read operations. 48 are not part of L1. They remain visible in the inventory and must fail loudly if reached.

| Operation | Cove status now | Deferred because |
| --- | --- | --- |
| `accounts.importOptions` | missing | source-account import subsystem |
| `agent.chats` | missing | Agent/LLM subsystem |
| `agent.exportChat` | missing | Agent/LLM subsystem |
| `agent.keys` | missing | Agent/LLM subsystem |
| `agent.listAvailableModels` | missing | Agent/LLM subsystem |
| `agent.listModels` | missing | Agent/LLM subsystem |
| `agent.mcpSnippet` | missing | Agent/LLM subsystem |
| `agent.messages` | missing | Agent/LLM subsystem |
| `autoImport.pickFolder` | missing | capture/import/download subsystem |
| `canvases.get` | missing | Canvas subsystem |
| `downloader.probe` | missing | capture/import/download subsystem |
| `folders.downloading` | missing | capture/import/download subsystem |
| `folders.rules.get` | missing | folder rules/templates subsystem |
| `folders.templates.list` | missing | folder rules/templates subsystem |
| `library.openInFinder` | missing | platform/shell integration or Library management |
| `library.pickExisting` | missing | platform/shell integration or Library management |
| `library.pickFolder` | missing | platform/shell integration or Library management |
| `library.verifyIntegrity` | missing | platform/shell integration or Library management |
| `rules.activity` | missing | rules automation subsystem |
| `rules.applyState` | missing | rules automation subsystem |
| `rules.list` | missing | rules automation subsystem |
| `rules.preview` | missing | rules automation subsystem |
| `rules.test` | missing | rules automation subsystem |
| `saves.classifyUrl` | missing | capture/import/download subsystem |
| `saves.duplicateIndexStatus` | missing | duplicate detection subsystem |
| `saves.extractPageAssets` | missing | capture/import/download subsystem |
| `saves.findDuplicates` | missing | duplicate detection subsystem |
| `saves.fontStatus` | missing | type-specific or network-dependent detail surface |
| `saves.listOpenWith` | missing | platform/shell integration or Library management |
| `saves.missingVideoCount` | missing | type-specific or network-dependent detail surface |
| `saves.pickEagleLibrary` | missing | capture/import/download subsystem |
| `saves.pickImportPaths` | missing | capture/import/download subsystem |
| `saves.pickZoteroLibrary` | missing | capture/import/download subsystem |
| `saves.publicImageUrl` | missing | type-specific or network-dependent detail surface |
| `saves.retrieve` | missing | semantic retrieval/AI subsystem |
| `saves.reviewImportDuplicates` | missing | capture/import/download subsystem |
| `storage.attribution` | missing | storage management subsystem |
| `storage.duplicates` | missing | storage management subsystem |
| `storage.guardState` | missing | storage management subsystem |
| `storage.largestFiles` | missing | storage management subsystem |
| `storage.largestSaves` | missing | storage management subsystem |
| `storage.snapshot` | missing | storage management subsystem |
| `storage.webCache` | missing | storage management subsystem |
| `sync.history` | missing | sync history and control plane |
| `sync.recent` | missing | sync history and control plane |
| `sync.runs` | missing | sync history and control plane |
| `sync.stats` | missing | sync history and control plane |
| `updates.checkNow` | missing | updater subsystem |

## Non-query read plane

Media bytes are not query operations. L1 also requires the `pond://` media plane to preserve path confinement, MIME behavior, byte ranges, cache semantics, thumbnail behavior, and explicit unsupported-route behavior. Real video/audio playback, subtitles, PDF/EPUB/canvas behavior, blank-thumbnail measurement, and cold/warm cache measurement remain evidence gates rather than assumptions.

## Acceptance gate

L1 is not complete when these operations merely return something. It completes only when:

1. every exact read has oracle coverage with zero unexplained normalized differences;
2. every ambient static read has an explicit fixture-backed empty/idle/disconnected contract;
3. writes and deferred operations fail loudly;
4. startup, input, frame, memory, query, media, and platform evidence meet the measurement gates in the production adaptation scope;
5. the readiness matrix is updated rather than relabeling the alpha as production parity.
