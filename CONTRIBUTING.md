# Contributing to SubSync

1. Work on a feature branch — do not commit directly to `main`.
2. Every new file must include an **SPDX license header** (`GPL-3.0-or-later` by default). Files in `crates/engines/*` must also include a **Provenance:** line (`original` or `ported from <project, license>`).
3. Follow **RED → GREEN → REFACTOR** (TDD).
4. Run quality gates using the pinned `llvm-mingw` / `x86_64-pc-windows-gnullvm` toolchain (see [`BUILDING.md`](BUILDING.md)) before opening a PR:
   ```powershell
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
   cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
   ```
5. Preserve upstream attribution in `NOTICE` and `THIRD_PARTY_LICENSES`, and keep new dependencies compatible with `deny.toml` (checked by the non-breaking `security-audit` CI job).
6. Keep UI controls backed by real Rust callbacks and preserve honest error messages (for example, image-based `.sup`/`.idx`/VobSub subtitles require OCR and are not supported).
