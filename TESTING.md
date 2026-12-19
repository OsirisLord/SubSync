# Testing AutoSubSyncRust

## Rust Workspace Tests
```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Golden Fixtures & Parity Thresholds
- `tests/fixtures/pairing_golden.json` — captured directly from legacy `main/pairing.py`.
- `tests/fixtures/sample.srt`, `sample.vtt`, `sample_microdvd.sub`, `sample.ass`.
- Parity thresholds:
  - Manual shift: **±0 ms** (±1 ms frame rounding for MicroDVD).
  - Format conversion → SRT: exact cue count, timestamps **±1 ms**.
  - File pairing: **100%** exact match against `pairing_golden.json`.
  - Sync engines: offset within **±50 ms** of legacy baseline on ≥95% of real corpus items.

## Legacy Python Baseline Triage
See [docs/migration/phase-0-triage.md](docs/migration/phase-0-triage.md) for the breakdown of the 44 environment/dependency mismatches in the legacy Python suite.
