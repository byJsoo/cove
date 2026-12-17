> The web is a sea of information. Everyone deserves their own cove.

Cove is an independent, public desktop-architecture experiment for [Pond](https://github.com/raphaelsalaja/pond). It tests whether a Tauri shell plus a Rust data plane can make Pond materially smaller, lighter, and smoother without changing Save semantics or degrading media quality.

Cove is not an official Pond release, not a supported migration, and not yet a usable replacement for Pond.

## Read this first

The working specification is [`docs/tauri-port-spec.md`](docs/tauri-port-spec.md). It records the evidence, null hypothesis, compatibility risks, measurement gates, phased execution plan, and explicit stop conditions. Use [`docs/proof-checklist.md`](docs/proof-checklist.md) for the concise operational map of what must be proven and when review decisions happen. The current focused execution sequence and parallel-lane ownership are in [`docs/execution-plan.md`](docs/execution-plan.md). The end-of-cycle evidence review and current **adapt** decision are in [`docs/vertical-slice-review.md`](docs/vertical-slice-review.md). The measured webview evidence is being collected in [`docs/compatibility-matrix.md`](docs/compatibility-matrix.md), the first read-only-slice API boundary is in [`docs/window-pond-inventory.md`](docs/window-pond-inventory.md), the initial upstream Electron performance baseline is in [`docs/electron-baseline.md`](docs/electron-baseline.md), and the first upstream-renderer Tauri boot verdict is in [`docs/upstream-renderer-shell.md`](docs/upstream-renderer-shell.md).

The important framing is measurement-first:

- Tauri is not assumed to win.
- A shell-only swap is not the proposal.
- The interface remains upstream-shaped React rather than a replacement UI.
- Rust must prove itself on the hot data plane: SQLite reads, filters, scanning, thumbnails, fingerprints, cache discipline, and media metadata.
- Capture, inference, archive replay, writes, and updater behavior are separate gates.
- If the measurements fail, the correct result is to stop and publish why.

## Current state

Cove has been synced forward to upstream Pond [`e86cb6e4`](https://github.com/raphaelsalaja/pond/commit/e86cb6e4d2533198190d7e5c15e20e02654da0cd), current upstream `main` after v2.11.0 on 2026-12-14.

The repository currently contains:

- the complete upstream Pond reference implementation and history;
- the Tauri migration specification;
- a small non-GPUI Rust foundation for Pond `info.json` schema v4, read-only Library scanning, and deterministic synthetic Library generation;
- a self-contained Tauri compatibility probe in [`crates/cove-probe`](crates/cove-probe/README.md), with the first macOS evidence matrix in [`docs/compatibility-matrix.md`](docs/compatibility-matrix.md);
- a measured `window.pond` operation inventory for the first read-only vertical slice in [`docs/window-pond-inventory.md`](docs/window-pond-inventory.md);
- an initial upstream Electron baseline at 100 and 5,000 synthetic image Saves in [`docs/electron-baseline.md`](docs/electron-baseline.md);
- a standalone Tauri upstream-renderer shell in [`crates/cove-shell`](crates/cove-shell/README.md), with Linux x64 smoke evidence that the unchanged upstream renderer can render the measured image-grid/details slice;
- renderer-boundary oracle evidence with 73/73 base-matrix and 92/92 rich-matrix normalized scenario parity, plus mixed Linux x64 process-tree measurements, reviewed in [`docs/vertical-slice-review.md`](docs/vertical-slice-review.md);
- no write-capable Library migration;
- no feature-parity claim.

The first GPUI application slice has been removed from the active workspace. Its exact tree remains available at the `archive/gpui-first-slice` tag.

## Hard rules

- Do not point Cove development or benchmarks at a personal Library.
- Do not write to a Pond Library in the early phases.
- Use deterministic synthetic Libraries and fixture copies.
- Treat upstream Pond screens, tokens, copy, interactions, and motion as the product specification.
- Treat `info.json` schema v4, `organization.json`, SQLite semantics, migrations, transaction recovery, and shutdown behavior as compatibility contracts.
- Publish raw measurements with each performance claim.
- Do not file Cove experiment bugs in the upstream Pond tracker unless the bug reproduces in upstream Pond itself.

## Rust development

Requires Rust 1.100 or newer; CI currently uses Rust 1.100.1. Node.js 24 and pnpm 11 are needed when working with the upstream Electron reference implementation or packaging the probe through the Tauri CLI.

Run the Rust checks:

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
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

These commands are read-only compatibility scaffolding, not a desktop application.

Run the Tauri webview probe:

```bash
cargo run --manifest-path crates/cove-probe/Cargo.toml
```

See [`crates/cove-probe/README.md`](crates/cove-probe/README.md) before interpreting or publishing its results.

Run the upstream-renderer shell only against a synthetic fixture:

```bash
cargo run --manifest-path crates/cove-shell/Cargo.toml -- \
  --library-root '/path/to/My Pond.pond' \
  --index-db '/path/to/app-data/indexes/<library-id>.db' \
  --global-db '/path/to/app-data/global.db' \
  --profile-dir '/tmp/cove-shell-profile'
```

See [`crates/cove-shell/README.md`](crates/cove-shell/README.md) and [`docs/upstream-renderer-shell.md`](docs/upstream-renderer-shell.md) before interpreting its evidence.

## Upstream reference development

The upstream Electron application remains in this repository for compatibility testing and behavioral comparison. Read [`.github/CONTRIBUTING.md`](.github/CONTRIBUTING.md) before changing upstream TypeScript code. The upstream application is the oracle, not the thing Cove is trying to casually reimplement.

Useful upstream references include:

- [`apps/desktop/README.md`](apps/desktop/README.md)
- [`apps/desktop/scripts/benchmark-libraries.mjs`](apps/desktop/scripts/benchmark-libraries.mjs)
- [`apps/desktop/scripts/benchmark-library.cjs`](apps/desktop/scripts/benchmark-library.cjs)
- [`apps/desktop/scripts/spikes/gpui-grid/README.md`](apps/desktop/scripts/spikes/gpui-grid/README.md)

## Upstream attribution

Pond is created and maintained by [Raphaël Salaja](https://github.com/raphaelsalaja). Cove preserves the upstream MIT license and copyright notice in [`LICENSE`](LICENSE). The original project is at <https://github.com/raphaelsalaja/pond>.

Cove is an independent experiment. If it produces useful evidence, the intended path back upstream is a small measured proposal, not a surprise rewrite PR.
