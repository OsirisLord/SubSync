# Testing SubSync

Run the Rust gates from a Windows checkout with the pinned `llvm-mingw`
toolchain and `LIBRARY_PATH` configured as described in [BUILDING.md]:

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"
$sysroot = (rustc --print sysroot)
$env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnu --locked
cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater
```

The media cancellation test intentionally succeeds without `ffmpeg`: a
pre-cancelled job returns before optional tool discovery. Tests that exercise
real media extraction through `ffmpeg` still need `ffmpeg` and `ffprobe` on
`PATH`; native decoder tests use synthetic WAV audio and checked-in AAC/M4A/MKV
fixtures under `crates/media/tests/fixtures/` and do not require `ffmpeg`.

The Windows GitHub Actions job additionally verifies the pinned llvm-mingw
archive, records a verbose release build log, rejects GCC/MSVC invocations,
smoke-tests the CLI, desktop (`--version`), and updater, generates the license
bundle, and builds the Inno installer and portable ZIP for tags. The updater
tests include a local controlled HTTP feed that exercises progress reporting,
checksum verification, and rejection of tampered installers without creating a
public test release. The Docker workflow builds both Dockerfiles on an Ubuntu
runner; Docker is not installed locally by this project.

The complete verification matrix, including the recorded legacy baseline and
the post-migration acceptance criteria, is maintained in
[TESTING_PLAN.md](TESTING_PLAN.md).

[BUILDING.md]: BUILDING.md
