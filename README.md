<p align="center">
  <img src="apps/desktop/ui/assets/logo/subsync-wordmark.svg" alt="SubSync" width="300">
</p>

<p align="center"><strong>Subtitle synchronization, made simple.</strong><br>
Native Rust tools for matching subtitles to video, audio, or a reference subtitle.</p>

<p align="center">
  <a href="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml"><img src="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml/badge.svg" alt="Windows CI"></a>
  <a href="https://github.com/OsirisLord/SubSync/actions/workflows/docker.yml"><img src="https://github.com/OsirisLord/SubSync/actions/workflows/docker.yml/badge.svg" alt="Docker validation"></a>
  <a href="https://github.com/OsirisLord/SubSync/releases/latest"><img src="https://img.shields.io/github/v/release/OsirisLord/SubSync?display_name=tag&sort=semver" alt="Latest release"></a>
  <a href="https://github.com/OsirisLord/SubSync/blob/main/LICENSE"><img src="https://img.shields.io/github/license/OsirisLord/SubSync" alt="GPL-3.0-or-later"></a>
  <a href="https://github.com/sponsors/OsirisLord"><img src="https://img.shields.io/badge/sponsor-GitHub-EA4AAA?logo=github-sponsors&logoColor=white" alt="Sponsor on GitHub"></a>
</p>

SubSync is an independently branded, pure-Rust subtitle synchronization
application for Windows. It pairs a Slint desktop app and a headless CLI with a
checksum-verified built-in updater. Both front ends share the same subtitle,
media, engine, job, and configuration crates.

## Why SubSync?

Subtitles drift for ordinary reasons: a different release group, a missing
intro, an ad break, or a 23.976/25 fps mismatch. SubSync gives you one focused
tool to:

- align a subtitle to a video, an audio track, or another subtitle;
- scan and repair the subtitle before you trust it;
- inspect a synced line against the reference frame, nudge it by half a second,
  or fix linear frame-rate drift;
- run the same workflow over a folder or from an automation script.

It is built Rust-first. The ffsubsync-style engine and its FFT correlation are
pure Rust, and common audio formats are decoded by the built-in Rust decoder.
`ffmpeg`/`ffprobe` stay optional helpers for codecs or embedded-stream features
the built-in stack does not cover. SubSync never silently downloads them.

## Features

- **Native sync engine:** pure-Rust `rustfft` cross-correlation with confidence
  scoring and needs-review results, plus optional bundled `alass` for fast
  subtitle-to-subtitle matching.
- **Works without FFmpeg for subtitles:** subtitle-to-subtitle sync needs
  neither `ffmpeg` nor `ffprobe`. Common audio (MP3, AAC/M4A/MP4, FLAC, WAV,
  Ogg Vorbis, and MKV with those codecs) is decoded natively; other codecs such
  as AC3/DTS fall back to `ffmpeg` when it is on `PATH`, with a clear error when
  it is missing.
- **Desktop workflows:** Sync, Shift, Convert, and Batch tabs with drag-and-drop,
  auto-detected sidecar subtitles, silent pre-flight scan, **Review & fix** with
  **Undo**, post-sync verify preview, drift repair presets, recent files, and
  remembered destination folder.
- **Readable diagnostics:** stage-by-stage logs, progress, cancellation,
  needs-review gating, and honest errors. Image-based subtitles (`.sup`, `.idx`,
  VobSub `.sub` with `.idx`) are reported as needing OCR and are not supported.
- **Embedded subtitle tools:** list embedded text streams and extract a chosen
  track when `ffprobe`/`ffmpeg` are available.
- **CLI automation:** `sync`, `shift`, `convert`, `repair`, `retime`,
  `normalize`, `extract`, `batch`, `watch`, `pair`, `engines`, and `config`,
  with JSON/NDJSON output and stable exit codes. See
  [`docs/automation-hooks.md`](docs/automation-hooks.md).
- **Built-in updater:** checks stable GitHub Releases, shows version and release
  notes, downloads in-app with progress, verifies the installer's SHA-256,
  installs it, and restarts SubSync. Every update is an explicit user action.
- **Windows packaging:** Inno Setup installer, portable ZIP, SHA-256 files,
  generated WinGet manifests, and optional Authenticode signing in CI.

> **Localization:** the desktop UI is English-only today. The legacy `language`
> config key remains for compatibility, and `language_hint` still guides
> encoding detection.

## Requirements

- **Windows 10/11 x64** for the packaged desktop app, CLI, updater, and
  installer.
- **Optional `ffmpeg` / `ffprobe` on `PATH`** for:
  - audio codecs outside the built-in decoder (for example AC3/DTS);
  - probing and extracting embedded subtitles;
  - reference-frame preview images in the desktop app.
- **`curl.exe`** on Windows for update checks and downloads (included with
  Windows 10 1803+ and Windows 11).
- **Rust and the pinned LLVM-MinGW toolchain** only when building from source.

The Windows packages bundle `alass-cli.exe` under
`resources/alass-bin/`, so `alass` needs no separate install.

## Install

### Installer (recommended)

Download `SubSync-<version>-windows-x64-setup.exe` from
[GitHub Releases](https://github.com/OsirisLord/SubSync/releases/latest) and run
it.

- Installs per-user by default; elevation is optional through the installer
  prompt.
- Installs `subsync-desktop.exe`, `subsync-cli.exe`, `subsync-updater.exe`, the
  bundled `alass` binary, and the license/provenance files.
- Uses a stable application ID so upgrades replace the previous version in
  place.
- Creates Start Menu entries (`SubSync`, `SubSync CLI`, uninstaller) and offers
  an optional desktop shortcut (off by default). Windows does not support silent
  taskbar pinning; pin SubSync manually from the Start Menu if you want it
  there.
- **Signing status:** release artifacts are unsigned unless repository signing
  secrets are configured (`WINDOWS_SIGN_PFX_BASE64` /
  `WINDOWS_SIGN_PFX_PASSWORD`). Verify the published `.sha256` file if
  SmartScreen warns about an unknown publisher. Setup is documented in
  [`SECURITY.md`](SECURITY.md) and [`BUILDING.md`](BUILDING.md).

### Portable ZIP

Extract `SubSync-<tag>-windows-x64-portable.zip` and run `subsync-desktop.exe`
or `subsync-cli.exe`. Keep `subsync-updater.exe` and
`resources/alass-bin/alass-cli.exe` beside them. Portable settings live in
`SubSync_data` beside the executables; legacy `AutoSubSync_data` folders are
read for compatibility.

### WinGet

Release builds generate and validate a three-file manifest set for
`OsirisLord.SubSync` and attach it to the GitHub Release. The package is **not
yet merged into `microsoft/winget-pkgs`**, so `winget install` is not available
until the manifest is accepted there. Submission or update steps are documented
in [`packaging/winget/README.md`](packaging/winget/README.md).

## Use the desktop app

1. **Sync** — pick a reference (video, audio, or subtitle) and a subtitle, or
   drop files onto the window. A silent pre-flight scan opens **Review & fix**
   for in-place repair or encoding normalization with **Undo**. After syncing,
   review the verify preview, use **±0.5 s** nudge or **Fix drift** if needed,
   and open the output folder.
2. **Shift** — move a subtitle by seconds (fractions and comma decimals are
   accepted) with quick nudge buttons and an output-path preview.
3. **Convert** — create an SRT copy from SRT, VTT, ASS/SSA, MicroDVD,
   TTML/DFXP, SBV, STL, SMI, and related text formats without touching the
   source.
4. **Batch** — pair one mixed folder, or a video folder with a subtitle folder,
   review detected pairs, optionally enable post-sync repair and
   hearing-impaired tag stripping, then run the batch.
5. **Settings / Advanced** — save location, destination folder, encoding policy,
   engine choice and arguments, embedded subtitle extraction, and update-at-
   startup preference.

## CLI quick reference

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync reference.srt subs.srt          # no FFmpeg required
subsync-cli sync audio.mp3 subs.srt
subsync-cli sync video.mkv subs.srt --embedded-subtitles
subsync-cli sync video.mkv subs.srt --engine alass
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli repair subs.srt --strip-hi -o repaired.srt
subsync-cli retime subs.srt --from-fps 23.976 --to-fps 25 -o retimed.srt
subsync-cli normalize subs.srt -o utf8.srt
subsync-cli extract video.mkv --list --json
subsync-cli batch --folder .\episodes --recursive --repair --strip-hi --continue-on-error --json
subsync-cli watch .\episodes --recursive --interval-secs 5 --repair --json
subsync-cli engines --json
subsync-cli config path
```

Global flags: `--json`, `--config-file`, `--quiet`, `--verbose`, `--no-color`.
Exit codes: `0` success, `1` processing failure, `2` usage/config error, `130`
interrupted. See `subsync-cli <command> --help`,
[`docs/automation-hooks.md`](docs/automation-hooks.md), and
[`ARCHITECTURE.md`](ARCHITECTURE.md).

## Updating

The desktop **About** panel shows the current version and release notes. Check
manually with **Check for updates**, or leave **Check for stable updates at
startup** enabled in Settings.

Choosing **Install update** runs this flow:

1. SubSync fetches the latest stable GitHub Release (drafts, pre-releases, and
   non-`MAJOR.MINOR.PATCH` tags are rejected).
2. It selects only the matching `SubSync-<version>-windows-x64-setup.exe` and
   its exact `.sha256` asset from the official HTTPS GitHub release URL.
3. It downloads the installer in-app with visible progress and verifies the
   SHA-256. Failures clean up the temporary download and never run it.
4. It starts `subsync-updater.exe`, which locks the installation, re-verifies
   the downloaded installer against the release checksum, runs the installer
   silently into the existing directory, and restarts SubSync.

Status can also be checked from a terminal:

```powershell
subsync-updater.exe --version
subsync-updater.exe check --current-version 0.1.2
```

## Troubleshooting

- **Video/audio sync says `ffmpeg` is needed.** The built-in decoder handles
  MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, and MKV carrying those codecs.
  Install `ffmpeg` and make sure it is on `PATH` in the same session that
  launches SubSync for other codecs (such as AC3/DTS).
- **Embedded subtitle listing/extraction fails.** Install `ffprobe` and
  `ffmpeg` on `PATH`. Image-based streams still require OCR and are rejected
  honestly.
- **Subtitle-to-subtitle sync fails with "No executable found for alass".**
  The bundled `resources/alass-bin/alass-cli.exe` is missing; restore it beside
  the executable, or let SubSync fall back to the native `ffsubsync` engine.
- **Updates fail.** The updater needs `curl.exe`, network access to
  `api.github.com` and `github.com`, and `subsync-updater.exe` beside
  `subsync-desktop.exe`. It only accepts stable-release metadata from the
  official GitHub release URLs and exact checksums.
- **SmartScreen warns about the installer.** Release assets are unsigned until
  signing secrets are configured. Verify the `.sha256` file from the release.
- **WinGet cannot find SubSync.** The generated manifest set must first be
  accepted into `microsoft/winget-pkgs`; until then use the installer or
  portable ZIP.
- **A release tag failed to package.** Release tags must be
  `vMAJOR.MINOR.PATCH` and match `[workspace.package].version` in `Cargo.toml`;
  packaging also expects the pinned LLVM-MinGW toolchain, Inno Setup, and the
  bundled `alass` binary.

## Build from source

Windows builds use Rust's `x86_64-pc-windows-gnu` target with the pinned
`llvm-mingw` UCRT toolchain (`20261215`). MSVC build tools, `cl.exe`, and
traditional MinGW GCC are not used. Full steps, checksums, installer, signing,
and verification details are in [`BUILDING.md`](BUILDING.md).

```powershell
# Use the GNU host toolchain and target (see BUILDING.md for rustup install)
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
# Put the pinned llvm-mingw bin directory first on PATH
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"

# Supply libgcc/libgcc_eh from Rust's bundled Windows-GNU runtime
$sysroot = (rustc --print sysroot)
$env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnu --locked
cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater
```

The explicit `--target x86_64-pc-windows-gnu` build (local and CI) writes
release binaries to `target\x86_64-pc-windows-gnu\release\`. The repository
`.cargo/config.toml` configures the linker, archiver, and C compiler variables
for that target; see [`BUILDING.md`](BUILDING.md) for the `LIBRARY_PATH`
requirement and local installer instructions.

## Release process and CI/CD

- **`ci.yml` (Windows CI and Release)** runs on pushes to `main`, `feat/**`,
  `fix/**`, pull requests to `main`, `v*` tags, and manual dispatch. It
  installs stable Rust with the `x86_64-pc-windows-gnu` target, verifies the
  pinned `llvm-mingw` archive SHA-256, runs formatting, Clippy (warnings
  denied), tests, a verbose release build checked for unexpected compilers,
  and binary smoke checks for CLI, desktop (`--version`), and updater.
- On `v*` tags it also verifies the tag against `Cargo.toml`, packages the
  portable ZIP and Inno Setup installer, optionally signs executables and
  installer, writes `.sha256` files, generates/validates and attaches WinGet
  manifests, smoke-tests a silent install/uninstall, and publishes the GitHub
  Release with generated notes.
- **`docker.yml`** builds the optional desktop (noVNC) and headless CLI images
  and runs smoke checks. Docker is optional for Windows users; see
  [`DOCKER.md`](DOCKER.md).
- A separate non-breaking `security-audit` job runs `cargo-deny` against
  `deny.toml` and RustSec advisories.

SubSync uses semantic versioning. Update `version` in `Cargo.toml` (and
`Cargo.lock`), update `CHANGELOG.md`, confirm CI is green on the feature
branch, then tag `vMAJOR.MINOR.PATCH` and push the tag. Only the tag-only
publish job has `contents: write`; workflows use pinned action SHAs and
least-privilege permissions.

## Support SubSync

If SubSync saves you time, you can support development through:

- **GitHub Sponsors:** [github.com/sponsors/OsirisLord](https://github.com/sponsors/OsirisLord)
- **PayPal:** [paypal.me/AhmedElMekawi](https://paypal.me/AhmedElMekawi)
- **Bitcoin (BTC):** `16qzX5qxR7vEy6bb9mF7TybJawY2saBtZq`

Sponsorship is optional and never required to use SubSync.

## License and acknowledgements

SubSync is licensed under **GPL-3.0-or-later**. Derivative-work attribution is
recorded in [`NOTICE`](NOTICE); generated dependency licenses are in
[`THIRD_PARTY_LICENSES`](THIRD_PARTY_LICENSES). SubSync uses the Slint toolkit,
Symphonia audio decoding, Rust ecosystem crates, optional `ffmpeg`/`ffprobe`,
and the bundled GPL-licensed `alass` binary. Architecture decisions live in
[`docs/decisions`](docs/decisions) and [`ARCHITECTURE.md`](ARCHITECTURE.md).
