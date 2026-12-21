# SubSync Architecture

## Workspace Modules

```text
apps/cli                  -> Headless CLI (subsync-cli, clap v4, --json)
apps/desktop              -> Slint native desktop GUI (default femtovg / software)
crates/synchronization    -> Orchestration (std::thread + std::sync::mpsc, fallback chain, cancel)
crates/engines            -> SyncEngine trait, selector, Stage 1 alass, Stage 2 native rustfft
crates/media              -> ffprobe embedded subtitle inspection & ffmpeg audio PCM fallback
crates/subtitle           -> Encoding (chardetng + encoding_rs + override + BOM), shift, convert
crates/config             -> JSON settings, portable mode (SubSync_data, legacy AutoSubSync_data fallback), NDJSON dedup store
crates/platform           -> Atomic writes, config dirs, Windows CREATE_NO_WINDOW helper
crates/core               -> Domain types, errors, filename pairing, partial SHA-256 hash
```

## Key Decisions (ADRs)
- **ADR-001:** Native Rust GUI Framework (Slint, default `femtovg` / `software`, no Skia).
- **ADR-002:** Staged Native Rust Engines (`alass` → native `ffsubsync`-style `rustfft` → conditional `subsync` → optional `lapse` + Whisper).
- **ADR-003:** Encoding detection with override & configurable UTF-8 BOM.
- **ADR-004:** Windows packaging (portable ZIP + Inno Setup) & notify-only updates.
- **ADR-005:** Licensing, provenance & ownership (`GPL-3.0-or-later`, SPDX headers, `NOTICE`, `THIRD_PARTY_LICENSES`).
- **ADR-006:** GNU-local / MSVC-in-CI toolchain (no local Visual Studio Build Tools).
