# Testing SubSync

Run the Rust gates from a Windows checkout with the pinned llvm-mingw toolchain
configured as described in [BUILDING.md]:

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
cargo build --release --locked --target x86_64-pc-windows-gnullvm -p subsync-cli -p subsync-desktop -p subsync-updater
```

The media cancellation test intentionally succeeds without `ffmpeg`: a
pre-cancelled job returns before optional tool discovery. Tests that exercise
real media extraction still need `ffmpeg` and `ffprobe` on `PATH`.

The Windows GitHub Actions job additionally verifies the pinned llvm-mingw
archive, records a verbose release build log, rejects GCC/MSVC invocations,
smoke-tests the CLI and updater, generates the license bundle, and builds the
Inno installer and portable ZIP for tags. The Docker workflow builds both
Dockerfiles on an Ubuntu runner; Docker is not installed locally by this
project.

The legacy Python tests under `tests/` remain parity/regression tests for the
read-only Python oracle. They are independent of the Rust release pipeline and
may require the optional Python dependencies listed in `pyproject.toml`.

[BUILDING.md]: BUILDING.md
