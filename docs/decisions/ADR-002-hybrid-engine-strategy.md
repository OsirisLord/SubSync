# ADR-002: Staged Native Rust Engines

- **Status:** Accepted (Rev 3)
- **Date:** 2026-12-19

## Decision
Replace the Python sidecar hybrid model with a **staged native Rust engine** roadmap:
1. **Stage 1 — `alass`:** GPLv3 Rust engine (currently wraps bundled `alass-cli.exe`, `alass-core` library linkage evaluated next).
2. **Stage 2 — Native `ffsubsync`-style engine:** Original pure-Rust implementation (`crates/engines/src/ffsubsync_native.rs`) using `rustfft` cross-correlation, framerate ratio search, energy VAD baseline (Silero via `tract`/`ort` benchmarked next), and `ffmpeg` subprocess fallback for AC3/DTS/unsupported containers.
3. **Stage 3 — `autosubsync` (conditional):** Reverse-engineer `trained-model.bin` (2.5 KB) and include **only if** the real-world parity corpus shows added value over Stage 1 + Stage 2.
4. **Stage 4 — `lapse` + Whisper (optional download):** Compare pure-Rust `candle` vs `whisper-rs` (requires C++/CMake); never bundle hundreds-of-MB Whisper models inside the default installer.

## Parity Thresholds
- Manual shift: `±0 ms` (`±1 ms` MicroDVD frame rounding)
- Format conversion → SRT: exact cue count, timestamps `±1 ms`
- File pairing: `100%` match on `tests/fixtures/pairing_golden.json`
- Sync engines: offset within `±50 ms` of Python baseline on ≥95% of real corpus items
