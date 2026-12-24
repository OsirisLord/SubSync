# SubSync

<p align="center">
  <img src="apps/desktop/ui/assets/logo/subsync-mark.svg" alt="SubSync logo" width="112">
</p>

<p align="center"><strong>Subtitle synchronization, made simple.</strong><br>
Native Rust tools for matching subtitles to video, audio, or a reference subtitle.</p>

<p align="center">
  <a href="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml"><img src="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml/badge.svg" alt="Windows CI"></a>
  <a href="https://github.com/OsirisLord/SubSync/actions/workflows/docker.yml"><img src="https://github.com/OsirisLord/SubSync/actions/workflows/docker.yml/badge.svg" alt="Docker validation"></a>
  <a href="https://github.com/OsirisLord/SubSync/releases/latest"><img src="https://img.shields.io/github/v/release/OsirisLord/SubSync?display_name=tag&sort=semver" alt="Latest release"></a>
  <a href="https://github.com/OsirisLord/SubSync/blob/main/LICENSE"><img src="https://img.shields.io/github/license/OsirisLord/SubSync" alt="GPL-3.0-or-later"></a>
</p>

SubSync is an independently branded, pure-Rust subtitle synchronization
application. It includes a native Windows desktop app, a headless CLI, and a
checksum-verified updater. The desktop app is built with Slint and shares the
same Rust job, subtitle, media, and engine crates as the CLI.

## Overview

Subtitle files often drift out of sync with their video because of different
release timings, frame rates, intro cuts, or ad breaks. SubSync aligns a
subtitle to a video, an audio track, or another subtitle, shifts timings by a
fixed offset, converts other subtitle formats to SRT, and processes whole
folders in batches. The same Rust engine powers both the desktop app and the
CLI.

## Features

- Synchronize subtitles against video, audio, or another subtitle file.
- Native ffsubsync-style synchronization with confidence and needs-review
  reporting, plus optional bundled `alass` integration.
- Convert SRT, VTT, ASS/SSA, MicroDVD, TTML/DFXP, SBV, STL, SMI, and related
  subtitle formats to SRT.
- Repair common subtitle issues (overlaps, short durations, fast reading speed,
  optional hearing-impaired tag stripping), linearly retime for FPS drift, and
  normalize encodings to clean UTF-8.
- List and extract embedded text subtitle streams via `ffprobe`/`ffmpeg`.
  Image-based subtitles (`.sup`, `.idx`, and VobSub `.sub` paired with `.idx`)
  are honestly rejected because OCR is not supported.
- Shift subtitle timing with human-friendly seconds, quick nudge controls, and
  configurable output naming.
- Pair and process folders recursively (or watch a folder for new files with
  `subsync-cli watch`), skip previously processed references, and emit
  newline-delimited JSON for automation.
- Slint desktop UI with Sync, Shift, Convert, and Batch workflows, silent
  pre-flight scan and **Review & fix** with undo, post-sync verify preview
  (reference frame + synced line + ±0.5 s nudge), problem-triggered **Fix
  drift** (FPS retime), encoding normalization, embedded subtitle extraction,
  recent files, remembered destination folder, **Open folder**, progress,
  cancellation, logs, settings, dark/light themes, and in-app updater release
  notes.
- Windows installer, portable ZIP, SHA-256 files, WinGet manifests, optional
  CI Authenticode signing, and a standalone updater that fails closed on
  invalid release metadata or checksums.

> **Localization:** The desktop UI currently renders in English only. The
> legacy `language` config key is retained for compatibility with older
> configs, and `language_hint` still guides encoding detection.

## Requirements

- **Windows 10/11 x64** for the packaged desktop application, CLI, installer,
  and updater.
- **`ffmpeg` and `ffprobe` on `PATH`** when synchronizing against video/audio
  or extracting embedded subtitles. SubSync does not download them silently.
- **`curl.exe`** on Windows for update checks and downloads. Windows 10 1803+
  and Windows 11 include it; SubSync reports a clear error if it is missing.
- A writable output directory.
- **Rust and `llvm-mingw`** only when building from source. See
  [Development setup](#development-setup).
- **Docker** only if you want to run the container images. Docker is optional
  for Windows users.

`alass` is bundled in Windows packages (`resources/alass-bin/alass-cli.exe`),
so the optional external engine does not need a separate installation.

## Supported environments

| Environment | Status |
| --- | --- |
| Windows 10/11 x64 | Primary packaged release target (desktop GUI, CLI, updater, installer, portable ZIP) |
| Debian Bookworm Docker images | Desktop noVNC and headless CLI images, validated in CI |
| Linux / macOS native CLI binaries | Stretch goal only — not packaged or promised by this release |
| Other native desktop platforms | Not packaged or promised by this release |

## Install on Windows

### Installer (`setup.exe`)

Download the latest `SubSync-<version>-windows-x64-setup.exe` from
[GitHub Releases](https://github.com/OsirisLord/SubSync/releases/latest), then
run it.

- The installer is per-user by default and can install to the default
  `{autopf}\SubSync` location (a per-user Programs directory when not
  elevated). Elevation is available through the installer prompt.
- It installs `subsync-desktop.exe`, `subsync-cli.exe`,
  `subsync-updater.exe`, the bundled `alass` binary, and the license/provenance
  files.
- It registers a stable application ID so upgrades replace the existing
  version in place without duplicate entries or shortcuts.
- The current release binaries are not Authenticode-signed. Windows SmartScreen
  may show an "Unknown publisher" warning for unsigned downloads — this is a
  known release-blocking UX gap for nontechnical users (tracked as **S-02** in
  [`QA_REPORT.md`](QA_REPORT.md)). Optional Authenticode signing is already
  wired in CI via repository secrets; see [`SECURITY.md`](SECURITY.md) and
  [`BUILDING.md`](BUILDING.md) for the exact setup once a certificate is
  obtained, and verify `.sha256` checksums in the meantime.

### WinGet

Release builds generate a three-file WinGet manifest set (`PackageIdentifier:
OsirisLord.SubSync`) as release assets and validate it when `winget` is
available in CI. Installing or upgrading through WinGet requires the generated
manifest to be accepted into the community source:

```powershell
winget install --id OsirisLord.SubSync --source winget
winget upgrade --id OsirisLord.SubSync --source winget
```

Manifest generation and the publication limitation are documented in
[`packaging/winget/README.md`](packaging/winget/README.md).

### Portable ZIP

Extract `SubSync-v<version>-windows-x64-portable.zip` and run
`subsync-desktop.exe` or `subsync-cli.exe`. Keep `subsync-updater.exe` and
`resources/alass-bin/alass-cli.exe` beside the other executables.

Portable settings are stored in a `SubSync_data` directory beside the
executables. Existing legacy `AutoSubSync_data` folders are read for migration
compatibility.

## Shortcuts and taskbar pinning

- **Start Menu:** the installer creates a `SubSync` folder with **SubSync**,
  **SubSync CLI**, and **Uninstall SubSync**.
- **Desktop:** the installer offers an optional **Create a desktop shortcut**
  task; it is not selected automatically.
- **Taskbar:** Windows 10 and Windows 11 do not provide a supported installer
  API to pin an application to the taskbar silently. SubSync does not force a
  taskbar pin. To pin it manually, launch SubSync, right-click its taskbar
  button or Start Menu entry, and choose **Pin to taskbar**.

## Updating and the auto-updater

The desktop app displays the current version and release notes in **About**.
Updates can be checked manually from **About → Check for updates**, and an
automatic startup check can be enabled or disabled with **Check for stable
updates at startup** in Settings (enabled by default).

Update installation is always explicit: choose **Install update** in **About**.
SubSync then starts the adjacent `subsync-updater.exe`, exits so locked binaries
can be replaced, and the updater performs these steps:

1. Reject concurrent updates with a per-installation lock.
2. Fetch the latest release from the fixed stable GitHub Releases source.
   Draft releases, pre-releases, and non-`MAJOR.MINOR.PATCH` tags are rejected.
3. Select only the matching `SubSync-<version>-windows-x64-setup.exe` and its
   exact `.sha256` file from the official GitHub release. Duplicate assets,
   unexpected hosts, non-HTTPS URLs, and redirects to other schemes are
   rejected.
4. Download over HTTPS with bounded redirects and timeouts, verify SHA-256
   against the checksum file, and remove the temporary work directory if
   verification or download fails.
5. Run the verified installer silently into the existing install directory,
   then restart SubSync. A failed or interrupted download is never executed.

If the machine is offline, GitHub is unreachable, the release metadata is
unexpected, or `subsync-updater.exe` is missing, the app reports the error and
leaves the current installation untouched. You can also inspect update status
from the command line:

```powershell
subsync-updater.exe --version
subsync-updater.exe check --current-version 0.1.2
```

## Uninstall

Use any of these supported methods:

- **Windows Settings:** Settings → Apps → Installed apps → **SubSync** →
  **Uninstall**.
- **Start Menu:** open the `SubSync` folder and choose **Uninstall SubSync**.
- **WinGet** (if installed through WinGet):
  `winget uninstall --id OsirisLord.SubSync`.

Uninstall removes the installed executables, bundled resources, Start Menu
entries, and any desktop shortcut created by the installer. User configuration
and processed-history files in your user profile are left in place; remove
them manually from the configuration directory (shown by
`subsync-cli config path`) if you no longer need them. Portable ZIP setups are
removed by deleting the extracted folder.

## Use the desktop app

1. **Sync:** choose a reference (video, audio, or subtitle) and the subtitle to
   synchronize (or pick from recent files on the empty state). SubSync runs a
   silent pre-flight scan and surfaces **Review & fix** (in-place repair and
   encoding normalization with **Undo**). After syncing, inspect the verify
   preview (reference frame + synced line overlay + ±0.5 s nudge), use **Fix
   drift** (FPS retime) if timing drifts linearly, or click **Open folder**.
   Image-based subtitles (`.sup`, `.idx`, and VobSub `.sub` paired with `.idx`)
   are reported honestly as needing OCR and are not supported.
2. **Shift:** choose a subtitle, enter an offset in seconds (for example
   `-1.5` or `0.25`), use the nudge buttons for ±0.5 s adjustments, and review
   the shifted output preview before starting.
3. **Convert:** choose a non-SRT text subtitle to create an SRT copy without
   changing the source.
4. **Batch:** load one mixed folder or a matching video/subtitle pair of
   folders, review the detected pairs, optionally enable post-sync repair and
   hearing-impaired tag stripping (`--repair` / `--strip-hi`), then start the
   batch.
5. **Settings:** use the main page for common options (including remembered
   destination folder) and **Show advanced options** for engine arguments,
   embedded subtitle listing and extraction, and save-location controls.

The footer status area reports the next action, progress, cancellation state,
output path, errors, and needs-review results. The session log can be shown,
cleared, and hidden without restarting the app.

## CLI usage

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync audio.mp3 subs.srt
subsync-cli sync video.mkv subs.srt --embedded-subtitles
subsync-cli sync video.mkv subs.srt --engine alass
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli repair subs.srt --strip-hi -o repaired.srt
subsync-cli retime subs.srt --from-fps 23.976 --to-fps 25 -o retimed.srt
subsync-cli normalize subs.srt -o utf8.srt
subsync-cli extract video.mkv --list --json
subsync-cli extract video.mkv --lang en -o extracted.srt
subsync-cli batch --folder .\episodes --recursive --repair --strip-hi --continue-on-error --json
subsync-cli watch .\episodes --recursive --interval-secs 5 --repair --json
subsync-cli pair --refs video.mkv --subs video.srt --json
subsync-cli engines --json
subsync-cli config path
subsync-cli config list
subsync-cli version
```

For Sonarr, Radarr, Jellyfin, and Plex post-processing scripts and folder-watch
recipes, see [`docs/automation-hooks.md`](docs/automation-hooks.md).

Use `subsync-cli <command> --help` for the complete option set. Global options
include `--json`, `--config-file`, `--quiet`, `--verbose`, and `--no-color`.

Exit codes:

| Code | Meaning |
| --- | --- |
| `0` | Success |
| `1` | Processing failure (invalid/corrupt subtitle, read-only output, failed sync, etc.) |
| `2` | Usage or configuration error (invalid arguments, missing input path, corrupt config) |
| `130` | Interrupted by Ctrl-C |

## Configuration

The GUI writes JSON to the active SubSync configuration directory. The CLI can
show the exact path with `subsync-cli config path` and inspect the merged values
with `subsync-cli config list`. Invalid JSON is reported as a configuration
error by read commands; `config set` recovers by rewriting a valid file.

| Area | Examples |
| --- | --- |
| Engine | `sync_tool`, engine-specific arguments, embedded reference preference |
| Output | `automatic_save_location`, destination folder, `custom_suffix`, tool prefix |
| Encoding | UTF-8/BOM policy, input encoding override, language hint (legacy UI `language` key retained; desktop UI is currently English) |
| Manual shift | Save location, destination folder, `add_ms_prefix_to_filename` |
| Batch | Skip previously processed references, recursive pairing, processed history |
| Desktop | Theme, always-on-top, update-at-startup, recent files, remembered output folder |

Configuration writes are atomic. Batch history is stored as an NDJSON index next
to the active configuration directory.

## Docker (optional)

Docker is optional for Windows users. The desktop image runs the Slint GUI in
Xvfb and exposes it through noVNC; the CLI image contains the headless binary
and `ffmpeg`/`ffprobe`.

Prerequisites: a Git checkout, Docker Engine or Docker Desktop with Compose v2,
and network access for the Debian/Rust base images and Cargo crates.

```powershell
docker build --file Dockerfile --tag subsync-desktop:local .
docker build --file Dockerfile.cli --tag subsync-cli:local .
docker compose up --build -d
```

Open `http://localhost:6080` for the desktop image. `docker-compose.yml` mounts
`./input` and `./output` for the desktop service. For CLI use:

```powershell
docker compose run --rm subsync-cli --help
docker compose run --rm subsync-cli engines --json
```

CI builds both images, runs the CLI version/engine smoke commands, and waits
for the desktop container's noVNC endpoint. See [`DOCKER.md`](DOCKER.md) for
container details.

## Development setup

Windows builds use the pinned official `llvm-mingw` UCRT toolchain and Rust's
`x86_64-pc-windows-gnullvm` target. MSVC, Visual Studio, `cl.exe`, and
traditional MinGW GCC are not supported. Full installation and verification
steps are in [`BUILDING.md`](BUILDING.md).

Prerequisites:

- Windows 10/11 x64.
- Rustup with the `stable-x86_64-pc-windows-gnullvm` toolchain, `rustfmt`, and
  `clippy`.
- Pinned `llvm-mingw` release `20261215` extracted locally, with its `bin`
  directory on `PATH` ahead of any other toolchain.
- `ffmpeg`/`ffprobe` on `PATH` for media-related manual testing.
- Inno Setup 7 only if you want to build the installer locally.

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnullvm --profile minimal --component clippy,rustfmt
rustup target add --toolchain stable-x86_64-pc-windows-gnullvm x86_64-pc-windows-gnullvm
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
$llvm = "C:\rust\llvm-mingw-20261215-ucrt-x86_64"
$env:Path = "$llvm\bin;$env:Path"
$env:CC_x86_64_pc_windows_gnullvm = "x86_64-w64-mingw32-clang"
$env:CXX_x86_64_pc_windows_gnullvm = "x86_64-w64-mingw32-clang++"
$env:AR_x86_64_pc_windows_gnullvm = "llvm-ar"
```

`.cargo/config.toml` selects `x86_64-w64-mingw32-clang` and `llvm-ar` for the
gnullvm target. Verify that `x86_64-w64-mingw32-clang.exe`, `llvm-ar.exe`, and
`ld.lld.exe` resolve inside the pinned llvm-mingw directory before building.

## Build from source

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
cargo build --release --locked --target x86_64-pc-windows-gnullvm -p subsync-cli -p subsync-desktop -p subsync-updater
```

Release binaries are written to `target\x86_64-pc-windows-gnullvm\release\`.
The installer can then be built with Inno Setup as described in
[`BUILDING.md`](BUILDING.md).

## Tests and quality gates

- `cargo fmt --all -- --check` verifies formatting.
- `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings`
  treats all warnings as errors.
- `cargo test --workspace --target x86_64-pc-windows-gnullvm --locked` runs
  unit, property, and CLI integration tests, including real-file format,
  encoding, corruption, read-only, and Unicode-path coverage.
- [`TESTING_PLAN.md`](TESTING_PLAN.md) is the release acceptance checklist and
  [`TESTING.md`](TESTING.md) records test strategy.
- [`QA_REPORT.md`](QA_REPORT.md) records the latest verification evidence,
  performance measurements, findings, and limitations.

## CI/CD

Two GitHub Actions workflows validate the project:

- **`ci.yml` — Windows CI and Release:** runs on pushes to `main`, `feat/**`,
  and `fix/**`, pull requests to `main`, tags `v*`, and manual dispatch.
  - Every run verifies the pinned `llvm-mingw` archive checksum, installs the
    gnullvm toolchain, runs formatting, Clippy with warnings denied, the full
    workspace test suite, and a verbose release build. The build log is checked
    to fail on unexpected GCC/MSVC compiler or linker invocations, and the
    resolved clang/LLD paths must come from the pinned toolchain.
  - It smoke-tests the release CLI (`--version`, `engines --json`) and updater
    (`--version`), then generates the third-party license bundle.
  - Packaging, artifact upload, and release publication run **only** for
    `v*` tags. Packaged steps verify that the tag matches the workspace version
    in `Cargo.toml`, optionally Authenticode-sign `subsync-*.exe` and the Inno
    Setup installer when signing secrets are configured, build the portable ZIP
    and Inno Setup installer, create `.sha256` files, and generate and (when
    available) validate the WinGet manifests.
  - A separate non-breaking `security-audit` job runs `cargo-deny` to check
    licenses against `deny.toml` and RustSec advisories with `contents: read`
    permissions.
  - The `publish` job runs only for tags, only after the Windows job succeeds,
    and is the only job with `contents: write` permission. It publishes the
    installer, portable ZIP, checksums, and WinGet YAML files with generated
    release notes.
- **`docker.yml` — Docker validation:** builds the desktop and CLI images,
  runs CLI version/engine smoke tests, starts the desktop container, and probes
  the noVNC endpoint.

Development pushes and pull requests never publish a release. Workflows use
pinned action commit SHAs and least-privilege `contents: read` permissions by
default.

## Release and versioning

SubSync uses semantic versioning (`MAJOR.MINOR.PATCH`). The version lives in
`[workspace.package].version` in `Cargo.toml`; user-facing default version
strings and packaging examples are kept in sync with it.

To publish a release:

1. Update `version` in `Cargo.toml`, refresh `Cargo.lock` by running a build or
   `cargo check`, and update explicit version examples in docs/packaging
   defaults.
2. Update `CHANGELOG.md` and commit the change on a feature branch.
3. Verify the quality gates locally and push the branch; confirm CI is green.
4. Create and push a matching tag:

   ```powershell
   git tag vMAJOR.MINOR.PATCH
   git push origin vMAJOR.MINOR.PATCH
   ```

Tagged builds publish only after the Windows job validates the build and the
tag matches the workspace version. Tags that do not match `Cargo.toml` fail
the packaging step.

## Architecture

```mermaid
flowchart LR
  GUI[Slint desktop app] --> Jobs[Shared Rust jobs]
  CLI[Headless CLI] --> Jobs
  Jobs --> Subtitle[Subtitle parsing, encoding, shift, conversion]
  Jobs --> Media[ffmpeg/ffprobe media preparation]
  Jobs --> Engines[Native engine + optional alass]
  Jobs --> Config[Atomic JSON config + batch history]
  Updater[Checksum-verified updater] --> Release[GitHub Releases]
```

Workspace boundaries are documented in [`ARCHITECTURE.md`](ARCHITECTURE.md).
Design decisions and licensing provenance live under
[`docs/decisions`](docs/decisions).

## Troubleshooting

**Media synchronization fails.** Ensure `ffmpeg -version` and
`ffprobe -version` work from the same shell or desktop session that launches
SubSync, and that both tools are on `PATH`.

**Why is an update unavailable or failing?** The updater accepts only stable
GitHub Releases with `vMAJOR.MINOR.PATCH` tags, official HTTPS GitHub asset
URLs, and an exact matching SHA-256 file. Check network access to
`api.github.com` and `github.com`, confirm `curl.exe` is available, and make
sure `subsync-updater.exe` is next to `subsync-desktop.exe`. Update errors are
shown in the app and never run an unverified download.

**Why does the installer not pin SubSync to the taskbar?** Windows 10/11 does
not expose a supported API for silent taskbar pinning. Pin the app manually
from the Start Menu or from its running taskbar button.

**Why is `alass` unavailable?** Windows release packages bundle `alass-cli.exe`
under `resources/alass-bin`. Portable installs must keep that directory beside
the executables.

**Why is WinGet not finding a new version?** Release assets include generated
WinGet manifests, but WinGet only serves manifests accepted into the community
source. If the new version is not indexed yet, install from the GitHub Release
installer or portable ZIP.

**Why did a release tag fail?** The tag must be `vMAJOR.MINOR.PATCH` and match
the workspace version in `Cargo.toml`; packaging also requires the pinned
llvm-mingw build, Inno Setup, and the bundled `alass` resource.

**Why does Windows SmartScreen warn about the installer?** Current release
binaries are not Authenticode-signed (**S-02**, release-blocking for layman
UX). Verify the downloaded asset against the published `.sha256` file until
signing secrets (`WINDOWS_SIGN_PFX_BASE64` / `WINDOWS_SIGN_PFX_PASSWORD`) are
configured in CI (see [`SECURITY.md`](SECURITY.md) and
[`BUILDING.md`](BUILDING.md)). WinGet submission to `microsoft/winget-pkgs` is
also recommended alongside signing.

## Contributing

Read [`CONTRIBUTING.md`](CONTRIBUTING.md), preserve SPDX and attribution
headers, keep UI behavior backed by a real Rust callback, and run the quality
gates before opening a pull request. Work on a feature branch and keep changes
focused.

## License and acknowledgements

SubSync is licensed under **GPL-3.0-or-later**. Upstream derivative-work
attribution is recorded in [`NOTICE`](NOTICE), and generated Rust dependency
licenses are included in [`THIRD_PARTY_LICENSES`](THIRD_PARTY_LICENSES).
SubSync uses the Slint toolkit, Rust ecosystem crates, `ffmpeg`/`ffprobe`, and
the optional GPL-licensed `alass` binary.

## Support SubSync

If you find SubSync useful and would like to support its development, consider
buying me a coffee. Your support helps keep the project alive and motivates
further development!

**PayPal:** [paypal.me/AhmedElMekawi](https://paypal.me/AhmedElMekawi)

**Bitcoin (BTC):** `16qzX5qxR7vEy6bb9mF7TybJawY2saBtZq`
