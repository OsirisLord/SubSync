# SubSync

<p align="center">
  <img src="apps/desktop/ui/assets/subsync-mark.svg" alt="SubSync logo" width="112">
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

## Highlights

- Synchronize subtitles against video, audio, or another subtitle file.
- Native ffsubsync-style synchronization with confidence and needs-review
  reporting, plus optional bundled `alass` integration.
- Convert SRT, VTT, ASS/SSA, MicroDVD, TTML/DFXP, SBV, and related subtitle
  formats to SRT.
- Shift subtitle timing by milliseconds with configurable output naming.
- Pair and process folders recursively, skip previously processed references,
  and emit JSON for automation.
- Polished Slint desktop UI with Sync, Shift, Convert, and Batch workflows,
  progress, cancellation, logs, settings, dark/light themes, and update tools.
- Windows installer, portable ZIP, SHA-256 files, WinGet manifests, and a
  standalone updater that fails closed on invalid release metadata or checksums.

## Supported environments

| Environment | Status |
| --- | --- |
| Windows 10/11 x64 | Primary packaged release target |
| Debian Bookworm Docker images | Desktop noVNC and headless CLI images, validated in CI |
| Other native desktop platforms | Not packaged or promised by this release |

## Technology

- Rust 2024 workspace with Cargo resolver 3
- Slint 1.x native GUI with femtovg/software renderers
- `clap` CLI, `serde` JSON configuration, `rustfft` signal processing
- `ffmpeg`/`ffprobe` for media probing and extraction
- `alass-cli` as an optional synchronization engine
- GitHub Actions, Docker, Inno Setup, and WinGet packaging

## Install on Windows

### Installer

Download the latest `SubSync-<version>-windows-x64-setup.exe` from
[GitHub Releases](https://github.com/OsirisLord/SubSync/releases/latest). The
per-user installer creates Start Menu shortcuts, supports upgrades through a
stable application ID, and includes the Windows `alass` binary.

### WinGet

After a release manifest has been accepted by the community source:

```powershell
winget install --id OsirisLord.SubSync --source winget
winget upgrade --id OsirisLord.SubSync --source winget
```

Release-time manifest generation and validation are documented in
[`packaging/winget/README.md`](packaging/winget/README.md).

### Portable ZIP

Extract `SubSync-v<version>-windows-x64-portable.zip` and run
`subsync-desktop.exe` or `subsync-cli.exe`. Portable settings are stored in a
`SubSync_data` directory beside the executables. Existing legacy
`AutoSubSync_data` folders are read for migration compatibility.

## Prerequisites

- Windows 10/11 x64 for the packaged application.
- `ffmpeg` and `ffprobe` on `PATH` when synchronizing against media or
  extracting embedded subtitles. SubSync does not silently download them.
- A writable output directory.
- `alass` is bundled in Windows packages; the native engine does not require an
  external synchronization engine.

## Use the desktop app

1. Open **Sync**, choose a reference and subtitle, then click **Sync**.
2. Use **Shift** for a precise millisecond offset.
3. Use **Convert** to create an SRT copy without changing the source.
4. Use **Batch** to load one mixed folder or a matching video/subtitle pair of
   folders, review the pairs, then start the batch.
5. Open **Settings** to choose the engine, output encoding, save location,
   embedded-subtitle behavior, naming, and update preferences.

The status area always reports the next action, progress, cancellation state,
output path, errors, and needs-review results. The session log can be shown or
cleared from the footer.

## CLI usage

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync audio.mp3 subs.srt
subsync-cli sync video.mkv subs.srt --embedded-subtitles
subsync-cli sync video.mkv subs.srt --engine alass
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli batch --folder .\episodes --recursive --continue-on-error --json
subsync-cli pair --folder .\episodes --recursive --json
subsync-cli engines --json
subsync-cli config path
subsync-cli config list
```

Use `subsync-cli <command> --help` for the complete option set. Global options
include `--json`, `--config-file`, `--quiet`, `--verbose`, and `--no-color`.
Exit codes are `0` for success, `1` for a synchronization failure, `2` for a
usage/configuration error, and `130` for interruption.

## Configuration

The GUI writes JSON to the active SubSync configuration directory. The CLI can
show the exact path with `subsync-cli config path` and inspect the merged values
with `subsync-cli config list`. Settings include:

| Area | Examples |
| --- | --- |
| Engine | `sync_tool`, engine-specific arguments, embedded reference preference |
| Output | `automatic_save_location`, destination folder, `custom_suffix`, tool prefix |
| Encoding | UTF-8/BOM policy, input encoding override, language hint |
| Manual shift | Save location, destination folder, `add_ms_prefix_to_filename` |
| Batch | Skip previously processed references, recursive pairing, processed history |
| Desktop | Theme, always-on-top, update-at-startup, remembered settings |

Configuration writes are atomic. Batch history is stored as an NDJSON index next
to the active configuration directory.

## Docker

Docker is optional for Windows users. The desktop image runs the Slint GUI in
Xvfb and exposes it through noVNC; the CLI image contains the headless binary
and `ffmpeg`.

```powershell
docker build --file Dockerfile --tag subsync-desktop:local .
docker build --file Dockerfile.cli --tag subsync-cli:local .
docker compose up --build -d
```

Open `http://localhost:6080` for the desktop image. For CLI use:

```powershell
docker compose run --rm subsync-cli --help
docker compose run --rm subsync-cli engines --json
```

CI also starts the desktop container and waits for the noVNC endpoint, and runs
CLI version/engine smoke tests after both images build.

## Build from source

Windows builds use the pinned llvm-mingw UCRT toolchain and target
`x86_64-pc-windows-gnullvm`. See [`BUILDING.md`](BUILDING.md) for installation,
compiler verification, installer, and troubleshooting details.

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnullvm"
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnullvm --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnullvm --locked
cargo build --release --locked --target x86_64-pc-windows-gnullvm -p subsync-cli -p subsync-desktop -p subsync-updater
```

The release workflow additionally verifies the pinned compiler archive, rejects
GCC/MSVC linker invocations, runs CLI/updater smoke tests, generates license
text, builds the installer and portable ZIP, validates WinGet manifests, and
publishes tag releases.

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
Design decisions and licensing provenance live under [`docs/decisions`](docs/decisions).

## Testing and quality

The release checklist is [`TESTING_PLAN.md`](TESTING_PLAN.md). The core local
gates are formatting, Clippy with warnings denied, the full Rust workspace test
suite, a Windows-targeted release build, CLI/updater smoke tests, installer
install/upgrade/uninstall coverage, portable ZIP inspection, and WinGet
validation. The legacy Python baseline is documented historically and is not a
release gate.

## Troubleshooting and FAQ

**Why does media synchronization fail?** Ensure `ffmpeg -version` and
`ffprobe -version` work from the same shell that launches SubSync.

**Why is an update unavailable?** The updater only accepts stable GitHub
Releases, HTTPS GitHub asset URLs, and an exact matching SHA-256 file. Check
network access to `api.github.com` and `github.com`.

**Why is `alass` unavailable?** Windows release packages include it under
`resources/alass-bin`. Portable installs must keep that directory beside the
executables.

**Why did a release tag fail?** The tag must be `vMAJOR.MINOR.PATCH` and match
the workspace version in `Cargo.toml`.

## Roadmap

- Expand the native synchronization engine toward broader ffsubsync parity.
- Improve media-track selection and needs-review explanations in the GUI.
- Add signed Windows artifacts when a signing certificate is configured.
- Submit validated WinGet manifests to the community repository for indexing.
- Keep Docker desktop and CLI runtime validation part of the release gates.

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

## Delivery report

- **Repository:** [github.com/OsirisLord/SubSync](https://github.com/OsirisLord/SubSync)
- **Original identity issue:** the repository still contained the upstream
  AutoSubSync Python tree, screenshots, legacy changelog, and build metadata,
  so the visible project identity did not match the independent Rust rewrite.
- **Independent identity:** the Rust workspace, SubSync logo, geometric icon
  system, self-contained UI assets, packaging names, updater URLs, and
  documentation now use `OsirisLord/SubSync`; only licensing/provenance
  references retain the upstream name.
- **GitHub Actions:** pinned Rust/llvm-mingw verification, Rust 2024 builds,
  Windows packaging/checksums/WinGet validation, and Docker build plus runtime
  smoke tests are defined in CI.
- **Docker:** both images build in CI; the CLI image runs version/engine smoke
  tests and the desktop image is checked through its noVNC endpoint.
- **Rust modernization:** the workspace now uses edition 2024 and resolver 3,
  with the existing error, ownership, testing, and linting conventions retained.
- **GUI:** completed Sync, Shift, Convert, Batch, settings, theme, status,
  progress, cancellation, logs, update, modal dismissal, and empty-state flows.
- **Branding:** created the original `subsync-mark.svg` and matching SVG
  navigation/action icons under `apps/desktop/ui/assets`, embedded at build time.
- **Documentation:** replaced the legacy README with project-aware install,
  usage, configuration, architecture, Docker, testing, troubleshooting,
  roadmap, contribution, and support information.
- **Verification:** run `cargo fmt --all -- --check`, Clippy with warnings
  denied, the workspace test suite, targeted desktop check, release build,
  CLI/updater smoke tests, package validation, and Docker CI runtime checks.
- **Commit/push:** committed and pushed to
  `feat/rust-architecture-and-gui-modernization`; no history rewrite is
  required.
- **Known limitations:** Windows is the primary packaged target; media jobs
  still require `ffmpeg`/`ffprobe`; Authenticode signing and WinGet community
  indexing remain release-operator steps.

## Support SubSync

If you find SubSync useful and would like to support its development, consider
buying me a coffee. Your support helps keep the project alive and motivates
further development!

**PayPal:** [paypal.me/AhmedElMekawi](https://paypal.me/AhmedElMekawi)

**Bitcoin (BTC):** `16qzX5qxR7vEy6bb9mF7TybJawY2saBtZq`
