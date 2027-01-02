# Building SubSync for Windows

Windows builds use the same toolchain locally and in GitHub Actions:
`llvm-mingw` UCRT x64 plus Rust's `x86_64-pc-windows-gnu` target. Visual
Studio, MSVC Build Tools, `cl.exe`, and traditional MinGW GCC are not required
or supported.

## Local prerequisites

- Windows 10/11 x64
- Rustup with the `stable-x86_64-pc-windows-gnu` host toolchain, `rustfmt`,
  `clippy`, and the `x86_64-pc-windows-gnu` target
- The pinned `llvm-mingw` release `20261215`
- Inno Setup 6 or 7 only when producing an installer locally
- `ffmpeg` and `ffprobe` on `PATH` for media files and embedded subtitles
  outside the built-in Symphonia decoder

Install the GNU host toolchain and target components (the 2026-12-25 local
audit and GitHub Actions both use this toolchain) so proc-macros and build
scripts stay on the same LLVM-MinGW path instead of using MSVC tools:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu --profile minimal --component clippy,rustfmt
rustup target add --toolchain stable-x86_64-pc-windows-gnu x86_64-pc-windows-gnu
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
```

Download `llvm-mingw-20261215-ucrt-x86_64.zip` from the [official release],
verify its SHA-256 against the release asset digest, and extract it to a path
without needing administrator access, then point the session at the toolchain:

```powershell
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"

# The Windows-GNU target expects libgcc/libgcc_eh, which llvm-mingw does not
# bundle. Let the linker search Rust's bundled Windows-GNU libraries as well.
$sysroot = (rustc --print sysroot)
$env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"
```

The repository `.cargo/config.toml` selects `x86_64-w64-mingw32-clang` and
`llvm-ar` for the `x86_64-pc-windows-gnu` target, and exports the matching
`CC_x86_64_pc_windows_gnu`, `CXX_x86_64_pc_windows_gnu`, and
`AR_x86_64_pc_windows_gnu` variables for C dependencies.

`llvm-mingw` does not ship the GCC runtime archives (`libgcc.a`,
`libgcc_eh.a`) that the `x86_64-pc-windows-gnu` target requests. Pointing
`LIBRARY_PATH` at Rust's bundled Windows-GNU `self-contained` directory lets
the pinned LLVM-MinGW `clang`/`lld` resolve those archives (plus the matching
CRT/import libraries) without installing MSVC or standalone MinGW-w64 GCC.
Setting it in the shell, rather than in the repository config, also covers
proc-macro and build-script host links when the rustup host toolchain is
`x86_64-pc-windows-gnu` itself. CI sets the same variable in
`.github/workflows/ci.yml`.

Confirm that the native tools resolve inside the llvm-mingw directory before
building:

```powershell
Get-Command x86_64-w64-mingw32-clang.exe
Get-Command llvm-ar.exe
Get-Command ld.lld.exe
```

## Quality gates and local build

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnu --locked
cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater
```

The explicit `--target x86_64-pc-windows-gnu` build writes release binaries to
`target\x86_64-pc-windows-gnu\release\`. The updater is `subsync-updater.exe`;
it is bundled with both the portable ZIP and installer.

## Local installer

Install Inno Setup 6 or 7, then run the following from the repository root
after a release build. `THIRD_PARTY_LICENSES` should be regenerated first when
the dependency graph changes:

```powershell
cargo install --locked --features cli cargo-about
cargo about generate about.hbs -o THIRD_PARTY_LICENSES
# Use the ISCC.exe path for your installed Inno Setup version (6 or 7):
& "C:\Program Files\Inno Setup 7\ISCC.exe" `
  "/DMyAppVersion=0.1.5" packaging\windows\installer\subsync.iss
```

The script reads `target\x86_64-pc-windows-gnu\release\` by default. Pass
`"/DMyReleaseDir=<path>"` if the binaries were built into another directory.

The installer is written to `dist\SubSync-0.1.5-windows-x64-setup.exe`.

## Brand icon assets

The flat mark geometry in
`apps\desktop\ui\assets\logo\subsync-mark.svg` is the single source for the
titlebar/sidebar/About logo, the README wordmark, the 256 px PNG, and the
multi-size `.ico` used by the desktop executable and Inno Setup installer.
The raster assets are checked in; there is no Python, Node, or .NET build step.

## GitHub Actions

- `ci.yml` runs formatting, Clippy, tests, a verbose `x86_64-pc-windows-gnu`
  release build, compiler/linker verification, and binary smoke tests on
  pushes, pull requests, tags, and manual runs.
- A `vMAJOR.MINOR.PATCH` tag must match `[workspace.package].version` in
  `Cargo.toml`. A matching tag builds the installer and portable ZIP, creates
  SHA-256 files, generates and self-validates WinGet manifests, smoke-tests a
  silent install/uninstall, and publishes a non-draft GitHub Release with
  release notes.
- `docker.yml` builds both Dockerfiles on GitHub-hosted Linux runners. Docker
  is not required for ordinary Windows development.

The Windows workflow fails if the verbose Cargo build log shows GCC or MSVC
compiler/linker invocation. It also verifies the pinned llvm-mingw archive
before use. A separate non-breaking `security-audit` job runs `cargo-deny`
(`0.22.3`) against `deny.toml` and RustSec advisories. No secret is required
for normal unsigned CI; GitHub's `GITHUB_TOKEN` is used only by the tag-only
publish job with `contents: write` permission.

### Optional Windows Authenticode signing

To eliminate SmartScreen warnings (**S-02**) on tagged releases with zero code
changes, add both repository secrets under **Settings → Secrets and variables
→ Actions**:

| Secret | Value |
| --- | --- |
| `WINDOWS_SIGN_PFX_BASE64` | Base64-encoded `.pfx` code-signing certificate |
| `WINDOWS_SIGN_PFX_PASSWORD` | Password for the `.pfx` certificate |

To encode a local `.pfx` file in PowerShell without printing it to the screen:

```powershell
[Convert]::ToBase64String([IO.File]::ReadAllBytes("codesign.pfx")) | Set-Clipboard
```

When both secrets are set, `ci.yml` signs `subsync-cli.exe`,
`subsync-desktop.exe`, `subsync-updater.exe` (before packing the portable ZIP
and Inno Setup installer), and `SubSync-<version>-windows-x64-setup.exe` with
SHA-256 and RFC 3161 timestamping (`http://timestamp.digicert.com`), verifies
each file with `signtool verify /pa`, scrubs the temporary `.pfx` from
`RUNNER_TEMP`, and only then generates `.sha256` checksums and WinGet
manifests. For **Azure Trusted Signing** (no `.pfx`), replace
`Invoke-SubSyncSign` with `azure/artifact-signing-action`.

Signing is **not** currently configured: the repository has no evidence of
`WINDOWS_SIGN_*` secrets, so releases stay unsigned until the maintainer adds a
valid certificate. See [`SECURITY.md`](SECURITY.md) for the manual steps.

See [`packaging/winget/README.md`](packaging/winget/README.md) for updating
generated manifests in `microsoft/winget-pkgs`. The package
`OsirisLord.SubSync` is published in WinGet; submit the generated manifests
for each new release so `winget install` and `winget upgrade` pick it up
after the WinGet source index refreshes.

### Platform scope

Windows 10/11 x64 is the packaged release target. Debian Bookworm Docker
images (headless CLI and desktop noVNC) are validated in CI. Native Linux and
macOS CLI binaries are a stretch goal, not a release promise.

## Docker verification

Docker is optional. To reproduce the remote validation on a machine that
already has Docker installed:

```powershell
docker build --file Dockerfile --tag subsync-desktop:local .
docker build --file Dockerfile.cli --tag subsync-cli:local .
docker compose up --build -d
```

The desktop image exposes noVNC at `http://localhost:6080`; the CLI image can
be run with `docker compose run --rm subsync-cli --help`. Docker is never
installed by the project or required by the Windows installer.

[official release]: https://github.com/mstorsjo/llvm-mingw/releases/tag/20261215
