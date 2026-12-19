# Building AutoSubSyncRust

## Local Windows 11 Setup (No Visual Studio Build Tools Required — ADR-006)

1. Install MinGW-w64 (UCRT x86_64):
   ```powershell
   scoop install mingw
   ```
2. Install Rust with the **minimal** profile and GNU target:
   ```powershell
   rustup-init.exe -y --profile minimal --default-host x86_64-pc-windows-gnu --component clippy,rustfmt
   ```
3. Build and test the workspace:
   ```powershell
   cargo test --workspace
   cargo build --release -p assy-cli
   ```

The official `x86_64-pc-windows-msvc` release binaries are built automatically by GitHub Actions (`.github/workflows/ci.yml`), which tests both GNU and MSVC targets.

## Disk Usage Tips
- `Cargo.toml` sets `debug = "line-tables-only"` under `[profile.dev]` to shrink `target/`.
- Set `CARGO_TARGET_DIR` to another drive if space is tight.
