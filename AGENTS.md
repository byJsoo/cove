# Cove repository instructions

Cove is an experimental Tauri and Rust data-plane architecture evaluation for Pond. The Electron/TypeScript application remains the behavioral reference implementation. Rust work lives under `crates/`.

- Keep the first migration slices read-only against Pond Libraries unless the user explicitly approves a write-capable milestone.
- Treat Pond `info.json` schema v4, `organization.json`, SQLite semantics, transaction recovery, and shutdown behavior as compatibility contracts.
- Use `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo fmt --check` for Rust verification.
- Do not point development or benchmark runs at a personal Library. Use `cove-harness` synthetic Libraries.
- Treat upstream Pond screens, tokens, copy, interactions, and motion as the visual and behavioral specification. Do not invent replacement UI in product slices.

# Repository instructions

- Run `pnpm check` before you finish. Lint, types and tests enforce the code, UI and copy rules.
- Never start `pnpm dev` or another watch process. The user runs one shared dev runtime.
- Write PR bodies and capture proof as [pull requests](.github/PULL_REQUESTS.md) describes.
- Before you read or change a Figma file, read [Figma](packages/theme/FIGMA.md).
