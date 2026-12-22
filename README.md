# SubSync for Windows

SubSync is a native Rust subtitle synchronization tool with a headless CLI
(`subsync-cli.exe`) and Slint desktop GUI (`subsync-desktop.exe`). It supports
video, audio, and subtitle references, embedded subtitle extraction, batch
pairing, format conversion, millisecond shifting, and a native ffsubsync-style
engine. The Rust implementation is self-contained; migration parity is retained
through the checked-in fixtures under `tests/fixtures`.

## Features

- Native Rust CLI and Windows desktop GUI.
- `ffsubsync`-style native engine plus optional `alass` integration.
- SRT, VTT, ASS/SSA, MicroDVD, TTML/DFXP, SBV conversion and encoding support.
- Folder pairing, recursive batch jobs, processed-item history, JSON output,
  cancellation, backups, and needs-review reporting.
- Portable ZIP and per-user Inno Setup installer.
- Separate Rust updater that checks stable GitHub Releases, downloads only the
  versioned x64 installer, verifies its exact SHA-256 checksum, and launches
  it only after successful verification.

## Windows installation

### Installer

Download `SubSync-<version>-windows-x64-setup.exe` from the [GitHub Releases]
page and run it. The installer keeps one stable application ID for upgrades,
registers an uninstall entry in Windows Settings, creates Start Menu shortcuts,
and offers an optional desktop shortcut. Windows does not provide a supported
universal API for silently pinning arbitrary applications to the taskbar, so
SubSync does not promise or force taskbar pinning.

### WinGet

The release workflow generates and validates a manifest set with package ID
`OsirisLord.SubSync`. Once that manifest version has been submitted and
accepted in the [WinGet community repository], install and upgrade with:

```powershell
winget install --id OsirisLord.SubSync --source winget
winget upgrade --id OsirisLord.SubSync --source winget
```

An uploaded manifest is not automatically indexed by WinGet; community
publication remains a one-time maintainer submission step. See
`packaging/winget/README.md` for generation and validation details.

### Portable ZIP

Extract `SubSync-<tag>-windows-x64-portable.zip` to a writable directory and
run `subsync-desktop.exe` or `subsync-cli.exe`. Settings are stored in
`SubSync_data` beside the executables; an existing `AutoSubSync_data` folder is
also recognized. Portable packages are updated by downloading and extracting a
new ZIP manually. The automatic installer flow is for installed copies.

## Updating and uninstalling

The desktop checks the stable GitHub Releases API at startup when
`check_updates_startup` is enabled and also has a manual check in About. A
user must explicitly choose **Download and install update**. The updater uses
a per-installation lock, rejects non-HTTPS/non-GitHub asset URLs, downloads the
installer and exact matching `.sha256` file, computes SHA-256 locally, and
never starts an installer whose checksum does not match. After the verified
installer finishes, the updater restarts the installed desktop application.

To uninstall, use Windows Settings > Apps > Installed apps > SubSync, the
Start Menu uninstall shortcut, or the generated uninstaller in the install
directory. User configuration is not removed automatically.

## CLI examples

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync audio.mp3 subs.srt
subsync-cli sync video.mkv subs.srt --embedded-subtitles
subsync-cli sync video.mkv subs.srt -t alass
subsync-cli sync video.mkv subs.srt --suffix "_custom"
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli batch --folder .\episodes --recursive --continue-on-error --json
subsync-cli batch --video-dir .\videos --subtitle-dir .\subs -o .\out --json
subsync-cli pair --folder .\episodes --recursive --json
subsync-cli engines --json
subsync-cli config path
subsync-cli config list
```

`batch` supports folder, paired-folder, and repeated explicit `--pair`
inputs, recursive scanning, output folders, engine/encoding/suffix/prefix
options, processed-item skipping/marking, cancellation, and JSON output.
Exit codes are `0` success, `1` sync failure, `2` usage/config error, and
`130` interruption.

## Workspace

```text
apps/cli                  Headless CLI
apps/desktop              Slint native desktop GUI
apps/updater              Standalone checksum-verified Windows updater
crates/core               Domain types, errors, pairing, partial hash
crates/subtitle           Encoding, conversion, shifting
crates/config             JSON configuration and processed-item store
crates/platform           Config paths, atomic writes, tool discovery
crates/media              ffprobe/ffmpeg inspection and extraction
crates/engines            SyncEngine trait, alass adapter, native engine
crates/synchronization    Reference preparation and embedded extraction
crates/jobs               Output paths and sync/shift/convert jobs
```

## System requirements

- Windows 10/11 x64 for the native release.
- `ffmpeg` and `ffprobe` on `PATH` for video/audio probing and extraction;
  they are not silently downloaded by the application.
- `alass-cli.exe` is optional and can be placed beside the executables or on
  `PATH`. The native engine does not need an external sync engine.

## Development and source builds

Windows source builds use the pinned `llvm-mingw` UCRT toolchain and Rust
target `x86_64-pc-windows-gnullvm`. No Visual Studio or MSVC Build Tools are
needed. The full setup, exact commands, compiler verification, installer
steps, and troubleshooting are in [BUILDING.md].

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
cargo build --release --locked --target x86_64-pc-windows-gnullvm -p subsync-cli -p subsync-desktop -p subsync-updater
```

## Docker (optional)

Docker is not installed or required for Windows users. GitHub Actions builds
both Docker images remotely on every relevant push and pull request. If Docker
is already installed, use:

```powershell
docker build --file Dockerfile --tag subsync-desktop:local .
docker build --file Dockerfile.cli --tag subsync-cli:local .
docker compose up --build -d
```

The desktop noVNC interface is at `http://localhost:6080`; CLI usage is
`docker compose run --rm subsync-cli --help`. See [DOCKER.md] for details.

## CI, releases, and versioning

`.github/workflows/ci.yml` runs formatting, Clippy, tests, a release build,
toolchain verification, and smoke tests. Pushing a `vMAJOR.MINOR.PATCH` tag
that matches the workspace version in `Cargo.toml` builds:

- `SubSync-<tag>-windows-x64-portable.zip`
- `SubSync-<version>-windows-x64-setup.exe`
- `.sha256` files for both artifacts
- three validated WinGet YAML manifests

The tag-only publish job creates a non-draft GitHub Release with generated
release notes and uploads all artifacts. Normal branch pushes and pull
requests never publish a stable release. GitHub Actions uses least-privilege
read access for builds and `contents: write` only for the tag publisher.

## Troubleshooting

- **No audio/reference detected:** install `ffmpeg` and `ffprobe`, then verify
  they work from PowerShell with `ffmpeg -version` and `ffprobe -version`.
- **Update unavailable:** confirm internet access to `api.github.com` and
  `github.com`; the updater fails closed when metadata, host, or checksum is
  invalid.
- **Updater binary missing:** reinstall using the latest installer; portable
  copies must be updated by replacing the complete ZIP contents.
- **Build cannot find clang:** put the pinned llvm-mingw `bin` directory on
  `PATH` and confirm `Get-Command x86_64-w64-mingw32-clang.exe` points there.
- **Release tag rejected:** use exactly `v` followed by the three-part version
  from `[workspace.package].version` in `Cargo.toml`.
- **WinGet not found:** install App Installer/WinGet on the client, or use the
  official installer. A manifest must be accepted by the community source
  before `winget install --id OsirisLord.SubSync` can discover it.

## License

SubSync is licensed under `GPL-3.0-or-later`. Upstream attribution is in
`NOTICE`; third-party Rust license text is in `THIRD_PARTY_LICENSES`.

[GitHub Releases]: https://github.com/OsirisLord/SubSync/releases/latest
[WinGet community repository]: https://github.com/microsoft/winget-pkgs
[BUILDING.md]: BUILDING.md
[DOCKER.md]: DOCKER.md
