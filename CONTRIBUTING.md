# Contributing to AutoSubSyncRust

1. Work on a feature branch — do not commit directly to `main`.
2. Every new file must include an **SPDX license header** (`GPL-3.0-or-later` by default). Files in `crates/engines/*` must also include a **Provenance:** line (`original` or `ported from <project, license>`).
3. Follow **RED → GREEN → REFACTOR** (TDD).
4. Run quality gates before opening a PR:
   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
5. Preserve upstream attribution in `NOTICE` and `THIRD_PARTY_LICENSES`.
