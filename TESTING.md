# Testing AutoSubSyncRust

## Quality Gates

Run from the workspace root (Windows PowerShell, MinGW on `PATH`):

```powershell
$env:Path = "C:\mingw64\bin;$env:Path"
$env:CARGO_TARGET_DIR = "C:\asr-target"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

CI runs the same gates plus release builds for `x86_64-pc-windows-gnu` and
`x86_64-pc-windows-msvc`; the MSVC release workflow also runs them for tags.

## Parity Fixtures and Thresholds

The legacy Python implementation in `main/` is the behavioural parity oracle (read-only, not built).

- `tests/fixtures/pairing_golden.json` — captured from legacy `main/pairing.py`.
- `tests/fixtures/sample.srt`, `sample.vtt`, `sample.ass`, `sample_microdvd.sub` — format fixtures.
- Golden hash vectors live in `crates/core/src/hash.rs` and cover the legacy partial SHA-256
  formula for file sizes `0`, `1`, `65535`, `65536`, `65537`, `131072`, `131073`, `139387`.
- CLI integration tests live in `apps/cli/tests/cli.rs` and cover config persistence, sync/batch
  JSON output, shift/convert, embedded-subtitle flows, and exit codes.

Parity thresholds:

- Manual shift: exact milliseconds (±1 ms frame rounding for MicroDVD).
- Format conversion to SRT: exact cue count, timestamps within ±1 ms.
- File pairing: 100% exact match against `pairing_golden.json`.
- Legacy partial hash: exact digest match on golden vectors.

## Legacy Python Baseline

`docs/migration/phase-0-triage.md` records the original legacy test-suite triage. The Rust suite
uses native unit/integration tests and does not invoke Python.
