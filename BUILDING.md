# Building SubSync for Windows

Windows builds use the same toolchain locally and in GitHub Actions:
`llvm-mingw` UCRT x64 plus Rust's `x86_64-pc-windows-gnullvm` target. Visual
Studio, MSVC Build Tools, `cl.exe`, and traditional MinGW GCC are not required
or supported.

## Local prerequisites

- Windows 10/11 x64
- Rustup with the `stable-x86_64-pc-windows-gnullvm` host toolchain, `rustfmt`,
  and `clippy`
- The pinned `llvm-mingw` release `20261215`
- Inno Setup 7 only when producing an installer locally
- `ffmpeg` and `ffprobe` on `PATH` for media files and embedded subtitles

Install the Rust target:

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnullvm --profile minimal --component clippy,rustfmt
rustup target add --toolchain stable-x86_64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
```

Download `llvm-mingw-20261215-ucrt-x86_64.zip` from the [official release],
verify its SHA-256 against the release asset digest, and extract it to a path
without needing administrator access, for example:

```powershell
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"
```

The repository `.cargo/config.toml` selects `x86_64-w64-mingw32-clang` and
`llvm-ar` for the gnullvm target. The gnullvm Rust host toolchain also keeps
proc-macros and build scripts on the LLVM/clang path instead of falling back to
a GNU or MSVC host linker. Confirm that the native tools resolve inside the
llvm-mingw directory before building:

```powershell
Get-Command x86_64-w64-mingw32-clang.exe
Get-Command llvm-ar.exe
Get-Command ld.lld.exe
```

## Quality gates and local build

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
cargo build --release --locked --target x86_64-pc-windows-gnullvm -p subsync-cli -p subsync-desktop -p subsync-updater
```

Release binaries are written to
`target\x86_64-pc-windows-gnullvm\release\`. The updater is
`subsync-updater.exe`; it is bundled with both the portable ZIP and installer.

## Local installer

Install Inno Setup 7, then run the following from the repository root after a
release build. `THIRD_PARTY_LICENSES` should be regenerated first when the
dependency graph changes:

```powershell
cargo install --locked --features cli cargo-about
cargo about generate about.hbs -o THIRD_PARTY_LICENSES
& "C:\Program Files\Inno Setup 7\ISCC.exe" `
  "/DMyAppVersion=0.1.2" packaging\windows\installer\subsync.iss
```

The installer is written to `dist\SubSync-0.1.2-windows-x64-setup.exe`.

## GitHub Actions

- `ci.yml` runs formatting, Clippy, tests, a verbose gnullvm release build,
  compiler/linker verification, and binary smoke tests on pushes, pull
  requests, tags, and manual runs.
- A `vMAJOR.MINOR.PATCH` tag must match `[workspace.package].version` in
  `Cargo.toml`. A matching tag builds the installer and portable ZIP, creates
  SHA-256 files, generates WinGet manifests, and publishes a non-draft GitHub
  Release with release notes.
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

See [`packaging/winget/README.md`](packaging/winget/README.md) for submitting
generated manifests to `microsoft/winget-pkgs`.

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
