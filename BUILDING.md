# Building AutoSubSyncRust (Windows)

The workspace is developed locally with the GNU toolchain (MinGW-w64) and released with the MSVC
toolchain in GitHub Actions (`ADR-006`). No local Visual Studio Build Tools are required.

## Local Setup (Windows, GNU)

```powershell
scoop install mingw
rustup-init.exe -y --profile minimal --default-host x86_64-pc-windows-gnu --component clippy,rustfmt
```

Because the repository path can contain spaces, use a separate target directory and put MinGW on
`PATH` before building:

```powershell
$env:Path = "C:\mingw64\bin;$env:Path"
$env:CARGO_TARGET_DIR = "C:\asr-target"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p assy-cli -p autosubsync-desktop
```

Release binaries appear in `C:\asr-target\release\assy-cli.exe` and
`C:\asr-target\release\autosubsync-desktop.exe`.

## Windows MSVC Build (CI)

Push to a feature branch for `.github/workflows/ci.yml`, which runs formatting, Clippy, tests, and
release builds for both `x86_64-pc-windows-gnu` and `x86_64-pc-windows-msvc`.

To reproduce an MSVC build on a machine with Visual Studio Build Tools:

```powershell
cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-msvc --locked
cargo build --release --locked -p assy-cli -p autosubsync-desktop --target x86_64-pc-windows-msvc
```

## Packaging (Release Tags)

`.github/workflows/release-rust.yml` triggers on tags matching the workspace version (`v0.1.0`):

1. Verifies the tag matches the version in `Cargo.toml`.
2. Runs the quality gates and builds MSVC release binaries.
3. Generates `THIRD_PARTY_LICENSES` with `cargo-about`.
4. Packages the portable ZIP (`dist/AutoSubSyncRust-<tag>-windows-x64-portable.zip`) containing
   both executables and license files.
5. Builds the Inno Setup installer (`packaging/windows/installer/autosubsync.iss`) to
   `dist/AutoSubSyncRust-<version>-windows-x64-setup.exe`.
6. Writes `.sha256` checksum files and uploads a draft GitHub release.

## Disk Usage Tips

- `Cargo.toml` sets `debug = "line-tables-only"` under `[profile.dev]` to shrink `target/`.
- Keep `CARGO_TARGET_DIR` on a drive with enough free space.
