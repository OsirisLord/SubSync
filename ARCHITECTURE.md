# SubSync Architecture

## Workspace Modules

```text
apps/cli                  -> Headless CLI (subsync-cli, clap v4, --json)
apps/desktop              -> Slint native desktop GUI (default femtovg / software)
crates/synchronization    -> Orchestration (std::thread + std::sync::mpsc, fallback chain, cancel)
crates/engines            -> SyncEngine trait, selector, Stage 1 alass, Stage 2 native rustfft
crates/media              -> Native Symphonia audio decoding (mono 16 kHz PCM) with optional ffmpeg/ffprobe helpers
crates/subtitle           -> Encoding (chardetng + encoding_rs + override + BOM), shift, convert
crates/config             -> JSON settings, portable mode (SubSync_data, legacy AutoSubSync_data fallback), NDJSON dedup store
crates/platform           -> Atomic writes, config dirs, Windows CREATE_NO_WINDOW helper
crates/core               -> Domain types, errors, filename pairing, partial SHA-256 hash
```

## Key Decisions (ADRs)
- **ADR-001:** Native Rust GUI Framework (Slint, default `femtovg` / `software`, no Skia).
- **ADR-002:** Staged Native Rust Engines (`alass` → native `ffsubsync`-style `rustfft` → conditional `subsync` → optional `lapse` + Whisper).
- **ADR-003:** Encoding detection with override & configurable UTF-8 BOM.
- **ADR-004:** Windows packaging (portable ZIP + Inno Setup) & checksum-verified updates.
- **ADR-005:** Licensing, provenance & ownership (`GPL-3.0-or-later`, SPDX headers, `NOTICE`, `THIRD_PARTY_LICENSES`).
- **ADR-006:** One llvm-mingw UCRT toolchain (`x86_64-pc-windows-gnu` target, `LIBRARY_PATH` pointing at Rust's bundled GNU runtime) for local and CI Windows builds.
