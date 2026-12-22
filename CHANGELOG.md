# Changelog

## Unreleased — Rust Architecture & Native Engines (feat/rust-architecture-and-gui-modernization)

### Added
- Cargo workspace (`crates/core`, `crates/subtitle`, `crates/config`, `crates/platform`, `crates/media`, `crates/engines`, `crates/synchronization`, `apps/cli`).
- Pure-Rust pairing (`pairing_golden.json` 100% parity), partial SHA-256 deduplication (`DedupStore` NDJSON index), encoding detection (`chardetng` + `encoding_rs`) with explicit override & configurable UTF-8 BOM.
- Pure-Rust millisecond shifting & SRT conversion for SRT, VTT (short & long), MicroDVD `.sub` (fps header), ASS/SSA (skipping Comments & override tags), TTML/DFXP (clock, ms, ticks), and SBV.
- Stage 1 `alass` adapter and Stage 2 original pure-Rust `ffsubsync`-style engine (`rustfft` cross-correlation, framerate ratio search, energy VAD baseline, confidence / needs-review gating).
- Headless `subsync-cli` binary (`sync`, `shift`, `convert`, `pair`, `engines`, `--json`).
- `NOTICE`, SPDX provenance headers across `crates/engines/*` and new crates, ADR-001 through ADR-006, SHA-pinned llvm-mingw CI, the checksum-verified Rust updater, Inno Setup packaging, and generated WinGet manifests.
