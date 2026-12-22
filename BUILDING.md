# Building SubSync (Windows)

The workspace is developed locally with the `x86_64-pc-windows-gnullvm` target and llvm-mingw, and
released with the MSVC toolchain in GitHub Actions (`ADR-006`). No local Visual Studio Build Tools
are required.

## Local Setup (Windows, gnullvm target + llvm-mingw)

Local builds use the `x86_64-pc-windows-gnullvm` target, which links with LLVM/compiler-rt via
llvm-mingw instead of MinGW's `libgcc`/`ld` and handles repository paths containing spaces.

```powershell
rustup-init.exe -y --profile minimal --default-host x86_64-pc-windows-gnu --component clippy,rustfmt
rustup target add x86_64-pc-windows-gnullvm
```

Unpack llvm-mingw (for example to `C:\rust\llvm-mingw-20261215-ucrt-x86_64`) and pin the target
and tools in the **user-level** `%USERPROFILE%\.cargo\config.toml` so it never leaks into CI:

```toml
[build]
target = "x86_64-pc-windows-gnullvm"

[target.x86_64-pc-windows-gnullvm]
linker = "x86_64-w64-mingw32-clang"
ar = "llvm-ar"
```

Put `llvm-mingw\bin` on `PATH` so the configured linker/archiver resolve. The active Rust host is
GNU, so proc-macros and build scripts still link with MinGW GCC; keep `C:\mingw64\bin` ahead of
llvm-mingw on `PATH` (otherwise host links fail with `unable to find library -lgcc_eh`). Then:

```powershell
$env:Path = "C:\mingw64\bin;C:\rust\llvm-mingw-20261215-ucrt-x86_64\bin;$env:Path"
cargo clean
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --release --locked -p subsync-cli -p subsync-desktop
```

Because `build.target` is pinned, release binaries appear in
`target\x86_64-pc-windows-gnullvm\release\subsync-cli.exe` and
`target\x86_64-pc-windows-gnullvm\release\subsync-desktop.exe`.

## Windows MSVC Build (CI)

Push to a feature branch for `.github/workflows/ci.yml`, which runs formatting, Clippy, tests, and
release builds for both `x86_64-pc-windows-gnu` and `x86_64-pc-windows-msvc`.

To reproduce an MSVC build on a machine with Visual Studio Build Tools:

```powershell
cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-msvc --locked
cargo build --release --locked -p subsync-cli -p subsync-desktop --target x86_64-pc-windows-msvc
```

## Packaging (Release Tags)

`.github/workflows/release-rust.yml` triggers on tags matching the workspace version (`v0.1.0`):

1. Verifies the tag matches the version in `Cargo.toml`.
2. Runs the quality gates and builds MSVC release binaries.
3. Generates `THIRD_PARTY_LICENSES` with `cargo-about`.
4. Packages the portable ZIP (`dist/SubSync-<tag>-windows-x64-portable.zip`) containing
   both executables and license files.
5. Builds the Inno Setup installer (`packaging/windows/installer/subsync.iss`) to
   `dist/SubSync-<version>-windows-x64-setup.exe`.
6. Writes `.sha256` checksum files and uploads a draft GitHub release.

## Disk Usage Tips

- `Cargo.toml` sets `debug = "line-tables-only"` under `[profile.dev]` to shrink `target/`.
- Keep `CARGO_TARGET_DIR` on a drive with enough free space.
