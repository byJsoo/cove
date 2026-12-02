> The web is a sea of information. Everyone deserves their own cove.

Cove is an experimental, performance-focused native desktop architecture for [Pond](https://github.com/raphaelsalaja/pond), exploring issue [#363](https://github.com/raphaelsalaja/pond/issues/363). It is not an official Pond release.

This repository intentionally contains the complete upstream Pond implementation and history. The Electron/TypeScript application is the executable reference implementation while the Rust application is built beside it in vertical slices.

## Status

Cove is in its first architecture milestone. The current Rust slice is read-only and macOS-led:

- Pond `info.json` schema v4 domain types
- read-only scanning of `items/*.info` and `trash/*.info`
- read-only parsing of `organization.json`
- a rebuildable SQLite read-model foundation
- deterministic synthetic Library generation and scan benchmarks
- an initial GPUI Library window with a sidebar, searchable virtualized card grid, and system appearance support

It does not yet mutate Libraries, ingest URLs, connect Sources, render the complete Pond interface, or reach feature parity. Do not point it at a personal Library except through the read-only `COVE_LIBRARY` path.

## Native development

Requires Rust 1.100.1 or newer. Node.js 24 and pnpm 11 remain necessary only for the upstream Electron reference implementation.

Run the Rust tests:

```bash
cargo test --workspace
```

Generate a deterministic synthetic Library:

```bash
cargo run -p cove-harness -- generate /tmp/cove-library --count 1000
```

Scan or benchmark it:

```bash
cargo run -p cove-harness -- scan /tmp/cove-library
cargo run -p cove-harness -- bench /tmp/cove-library --iterations 20
```

Open the native shell against that Library:

```bash
COVE_LIBRARY=/tmp/cove-library cargo run -p cove-app
```

Without `COVE_LIBRARY`, the shell uses deterministic in-memory synthetic Saves and does not touch the filesystem.

## GPUI dependency policy

Cove pins `gpui-kit` exactly while the GPUI ecosystem is pre-1.0. The current slice uses `gpui-kit` 0.12.0 and Rust 1.100.1. Upgrade both deliberately and validate the native shell before taking newer snapshots.

## Reference implementation development

The upstream Pond application remains in this repository for compatibility testing and behavioral comparison. See [`apps/desktop/ARCHITECTURE.md`](apps/desktop/ARCHITECTURE.md), [`apps/desktop/PERFORMANCE.md`](apps/desktop/PERFORMANCE.md), and [`.github/CONTRIBUTING.md`](.github/CONTRIBUTING.md).

## Upstream attribution

Pond is created and maintained by [Raphael Salaja](https://github.com/raphaelsalaja). Cove preserves the upstream MIT license and copyright notice in [`LICENSE`](LICENSE). The original project is at <https://github.com/raphaelsalaja/pond>.

Cove is an independent experimental fork. Please do not file Cove experiment bugs in the upstream Pond tracker unless the bug has been reproduced in upstream Pond itself.
