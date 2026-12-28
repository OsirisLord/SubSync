# Changelog

All notable changes to SubSync are listed here. Versions follow
`MAJOR.MINOR.PATCH` and releases are published from matching `v`-prefixed tags.

## 0.1.5 - 2026-12-28

### What's new

- **Simpler Sync screen:** the drop zone collapses once a video and subtitle are loaded, leaving plain **Movie or audio** and **Subtitle file** slots and the **Fix subtitles** button above the fold.
- **Plain-language syncing:** **Fix subtitles** shows short stage messages (**Extracting audio…**, **Aligning speech…**) with a progress bar; percentages stay tucked inside **Details**.
- **Optional cleanup before syncing:** the pre-flight card now explains issues in plain language (**Optional cleanup**), offers one **Clean up** button that repairs text and fixes text encoding together, keeps **Details** collapsed by default, and shows **Undo** as a quiet text action after cleanup runs.
- **Guided recovery when timing still looks off:** the completion screen clearly labels its **Sample timing preview** and groups fixes under **Still out of sync?**, explaining when to nudge everything by ±0.5 s versus correcting film-speed drift over time with readable presets and **Fix timing**. Low-confidence matches only show guidance such as **Low audio match—try a different track.** inside that section.
- **Focused navigation and aligned layout:** the sidebar is simplified to Sync, Shift, Convert, Batch, Settings, and About; cards, primary buttons, icons, status pills, cleanup actions, and completion actions now share one consistent grid with reserved scrollbar space, verified at 100% and 125% DPI. **Open folder** is emphasized over the quieter **Fix another file** action, and **Advanced options** collapses after completion to keep the result card clean.
- **Updated showcase:** README screenshots and feature copy now match the simplified labels and dark theme.

### Fixes

- **Cleanup and drift timing polish:** combined text repair and encoding normalization into the single **Clean up** action; the result stays visible with **Undo** even when a re-scan finds nothing left to fix, and friendly **Film speed (...)** preset labels are parsed correctly.

## 0.1.4 - 2026-12-28

### What's new

- **Safer, clearer in-app updates:** SubSync now walks through every update step visibly (checking, downloading with live progress, verifying, and **Restart to finish updating**), with retry and manual download options if anything gets in the way.
- **Plain-language release notes:** The **About** page now groups updates under **What's new**, **Fixes**, and **Improvements** so everyday users can see what changed at a glance, with a collapsed **Technical details** toggle for power users.
- **Windows 11 Fluent polish:** Updated typography, surfaces, focus rings, caption buttons, a proper chevron toggle for **Advanced options**, and unmistakable **Video** and **Subtitle** status cards.
- **Crisper app icon everywhere:** Replaced the raster title bar, sidebar, and About logo with the flat high-contrast vector mark and rebuilt the multi-size Windows `.ico` (16 px through 256 px) so icons stay sharp from 100% to 200% DPI scaling.

### Fixes

- **Fixed in-app updates closing without installing:** Removed the abrupt force-exit after starting the updater and fixed the Windows `\\?\` path bug that caused the silent installer to abort immediately. Failed silent updates now reopen SubSync with a clear error message and log path.
- **Safer handling for portable, read-only, and developer copies:** Instead of silently attempting an in-place overwrite, SubSync opens the verified setup wizard so your files stay safe.
- **Prevented stale icons on rebuilds:** Added explicit build-script tracking for icons and brand assets so updated artwork is always embedded in the executable.

### Improvements

- **Cleaner project layout:** Moved internal developer docs into `docs/`, removed unused icons and stale migration notes, and added a story-driven `README.md` with clear Windows download links.
- **Stronger automated subtitle-sync checks:** Added deterministic end-to-end sync tests using synthetic audio and video paired with intentionally shifted `.srt` files.
- **Release pipeline checks:** CI now verifies icon and UI asset paths, checks updater manifest compatibility, and attaches plain-language release notes straight from `CHANGELOG.md`.

## 0.1.3 - 2026-12-26

### New

- **CLI subtitle tools & automation:** added `repair`, `retime`, `normalize`,
  `extract`, and `watch` subcommands, plus `--repair` and `--strip-hi` on
  `batch`. Added [`docs/automation-hooks.md`](docs/automation-hooks.md) with
  Sonarr, Radarr, Jellyfin, and Plex post-processing examples.
- **Image-subtitle detection:** `.sup`, `.idx`, and VobSub `.sub` paired with
  `.idx` are now honestly reported as image-based (requiring OCR, not
  supported) instead of failing obscurely or being misread as MicroDVD text.
- **Desktop workflows:** added silent pre-flight scan and **Review & fix**
  (in-place repair and encoding normalization with **Undo**), post-sync verify
  preview (reference frame + synced line + ±0.5 s nudge), problem-triggered
  **Fix drift** (FPS retime), embedded subtitle listing/extraction under
  Advanced, recent files on the empty state, remembered destination folder,
  **Open folder** after sync, Batch `--repair` / `--strip-hi` checkboxes, and
  release notes in the **About** updater view.
- **Native audio decoding:** added Symphonia-based PCM decoding (MP3,
  AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, ALAC, and MKV with those codecs) with
  streaming mono 16 kHz resampling and cancellation. Common audio references
  now sync without `ffmpeg`; unsupported codecs still fall back to `ffmpeg`
  with a clear error when it is missing.
- **Reference-aware engines:** engine availability is evaluated for the
  selected reference kind, so subtitle-to-subtitle sync works without `ffmpeg`
  while audio/embedded workflows report their exact requirements.
- **In-app update download progress:** **Install update** now downloads the
  stable installer inside the desktop app with byte progress, verifies the
  SHA-256 before hand-off, and passes the verified installer to the updater.
- **Controlled updater feed tests:** updater tests now run a local HTTP feed to
  verify progress reporting, checksum verification, and tampered-installer
  rejection without publishing a public test release.
- **Brand refresh and funding:** flattened the SubSync mark and added a
  matching wordmark; the checked-in PNG and `.ico` share the same geometry.
  Added `.github/FUNDING.yml` for the verified GitHub Sponsors listing.

### Improved

- **Installer & updater handoff:** added `CloseApplicationsFilter` in
  `subsync.iss` so Restart Manager avoids closing `subsync-updater.exe` mid-
  install, marked `subsync-updater.exe` with `restartreplace`, added installer
  PE version metadata and URLs, and added `[UninstallDelete]` cleanup for
  `.subsync-update.lock`.
- **Windows toolchain:** standardized on Rust's `x86_64-pc-windows-gnu` target
  with the pinned LLVM-MinGW `20261215` toolchain, documenting the
  `LIBRARY_PATH` setting needed for the Windows-GNU runtime archives that
  LLVM-MinGW does not bundle. The Inno Setup script defaults to
  `target\x86_64-pc-windows-gnu\release` and still accepts `MyReleaseDir`.
- **WinGet packaging:** added `/CLOSEAPPLICATIONS`, `UpgradeBehavior`, and
  `AppsAndFeaturesEntries` to `New-Manifest.ps1`, switched manifest writes to
  BOM-free UTF-8, and documented exact `wingetcreate submit` / `update`
  commands in `packaging/winget/README.md`.
- **Release workflow:** tag builds verify `Cargo.toml`, package and optionally
  sign artifacts, generate SHA-256 files, self-validate WinGet manifests
  (including identity, version, URL, architecture, hash, and silent switches),
  and smoke-test the installed application and uninstaller.

### Fixed

- **Windows CI without `ffmpeg`:** subtitle-reference sync no longer reports
  the native `ffsubsync` engine as unavailable on runners that lack `ffmpeg`,
  fixing the `batch_repair_flag_cleans_synced_output` failure.
- **Audio-reference MP4 conversion:** MP4/AAC audio references that decode
  natively skip the unnecessary `ffmpeg` pre-conversion step.
- **Native AAC track selection:** symphonia reports AAC channel metadata in
  `extra_data` for MP4/M4A and in `channel_layout` for MKV instead of
  `channels`; the native decoder now accepts those tracks, with checked-in
  AAC-LC M4A/MKV fixtures and regression tests.
- **Release WinGet validation:** generated manifests use schema `1.12.0`
  (accepted by `winget-pkgs` and older winget clients), and CI accepts
  warnings-only exits from preinstalled runner `winget` while still failing on
  manifest errors.

### Changed

- The updater CLI accepts `--installer <path>` so the desktop app and updater
  share one verified installer hand-off. The desktop reports download/verify
  state through dedicated update progress properties.
- README, BUILDING, CONTRIBUTING, TESTING, TESTING_PLAN, SECURITY, QA_REPORT,
  and ADR-004/ADR-006 now document the `x86_64-pc-windows-gnu` workflow,
  LLVM-MinGW runtime-library requirement, updater flow, signing status, and
  WinGet limitation consistently.
- Bumped the workspace version to `0.1.3` and synchronized packaging defaults
  and documentation examples.

### Removed

- Active `x86_64-pc-windows-gnullvm` build configuration and documentation
  references (Rust crates named `windows_*_gnullvm` in `Cargo.lock` remain
  transitive third-party packages).

### Notes

- Workspace gates are run with `x86_64-pc-windows-gnu`; see `QA_REPORT.md` for
  the dated command results and known external limitations (unsigned releases,
  WinGet not yet merged into `microsoft/winget-pkgs`, and manual installer/VM
  checks).
- Linux/macOS native CLI binaries remain a stretch goal, not a release promise
  (Debian Bookworm Docker CLI images are validated in CI).

## 0.1.2 - 2026-12-23

### New

- **Desktop update flow:** **About** now shows the current version, reports
  available stable releases, and provides an **Install update** action that hands
  off to the checksum-verified updater. The startup update preference can be
  toggled in Settings, and error/status messages explain what happened without
  starting an unverified download.
- **Desktop usability:** added a Shift input in seconds (accepting decimals and
  comma decimals), ±0.5 s nudge buttons, shifted/convert output-path previews, a
  visible Sync save-location/engine/encoding summary, and a **Clear log**
  action beside the session log.
- **Settings discoverability:** common options stay on the main Settings page,
  while engine arguments and other less common options live behind **Show
  advanced options**. The embedded-subtitle preference also exposes the option
  to sync extracted subtitle tracks against the video's audio.
- **Windows application identity:** the desktop executable now embeds the
  SubSync icon and product/version metadata; the installer and uninstall entry
  use the same icon.
- **Hardening tests:** added real-file format/encoding/corruption/Unicode-path
  coverage for jobs and the CLI, malformed configuration tests, and property
  tests asserting subtitle parsers never panic on arbitrary text.

### Improved

- **Desktop visual system:** refreshed the Slint UI with shared light/dark
  color tokens, clearer primary/secondary/ghost button hierarchy, accessible
  button labels and keyboard activation, consistent navigation icons, improved
  logo contrast and spacing, and clearer empty/error/success guidance across
  Sync, Shift, Convert, and Batch.
- **Updater security:** release metadata must be a stable
  `vMAJOR.MINOR.PATCH` release (drafts, pre-releases, build metadata, and
  leading-zero versions are rejected). Download URLs are restricted to the
  official GitHub release assets over HTTPS; redirects, duplicate assets,
  malformed or conflicting checksum entries, and checksum mismatches are
  rejected. Temporary update work directories are cleaned up on success and
  failure, and a per-installation lock prevents concurrent updates while
  automatically recovering a lock left behind by an interrupted update after
  24 hours instead of blocking updates forever.
- **Subtitle robustness:** timestamp parsing uses checked/saturating arithmetic
  across SRT, VTT, ASS/SSA, MicroDVD, SBV, STL, SMI, and TTML/DFXP, rejects
  malformed fractional fields, ignores non-finite or implausible frame rates,
  and saturates durations instead of overflowing.
- **Encoding robustness:** added coverage for UTF-16 BOM handling, truncated or
  invalid byte sequences, and Windows-1254 round-trips with BOM stripping.
- **Documentation:** rewrote the README with Windows install, shortcuts and
  taskbar-pinning limitations, updating/auto-updater behavior, uninstall,
  optional Docker usage, development setup, build/test commands, CI/CD, release
  versioning, and troubleshooting. Removed the historical delivery report.

### Fixed

- **CLI integration test fixture path:** the bundled-`alass` test now checks the
  `resources/alass-bin` layout used by release packages.
- **Subtitle parser panics:** crafted timestamps, overflowing STL hours,
  non-finite MicroDVD frame rates, malformed TTML values, and SMI timestamps
  near the integer limit no longer panic or wrap.
- **Config error handling:** corrupt JSON, blank values, wrong-typed values, and
  duplicate/malformed processed-history lines are covered and handled cleanly;
  recovery through `config set` is verified.
- **Read-only and corrupt inputs:** CLI shift/convert tests verify clean
  failures, unchanged read-only destinations, and structured JSON error output.

### Changed

- Bumped the workspace version to `0.1.2` and synchronized packaging defaults
  and documentation examples.
- Desktop UI assets now live under `apps/desktop/ui/assets/icons` and
  `apps/desktop/ui/assets/logo` and are embedded into the desktop binary at
  build time.
- Added the `winresource` build dependency for embedding the Windows icon and
  version metadata.

### Removed

- Removed the earlier placeholder desktop SVG asset files that were replaced
  by the consolidated icon/logo asset set.

## 0.1.1 - 2026-12-23

### New

- Added the cleared desktop project identity: original SubSync logo mark,
  matching navigation/action icons, embedded UI assets, and updated package and
  repository references to `OsirisLord/SubSync`.
- Added desktop build and update status polish, including auto-update
  preferences, embedded-audio preferences, modal dismissal, session-log
  controls, and clearer empty/error/success states.
- Added Docker CLI and noVNC desktop runtime smoke checks to CI and bundled the
  Linux `alass` binary beside container binaries.

### Improved

- Refreshed the README, Docker documentation, and testing plan for the
  independent SubSync project.

### Changed

- Migrated the workspace to Rust edition 2024 with Cargo resolver 3.
- Published the Windows installer, portable ZIP, SHA-256 files, and generated
  WinGet manifests for the release tag.

### Removed

- Removed the retired Python implementation, Python-only build/test files, and
  legacy screenshot clutter after recording the migration baseline; Rust parity
  fixtures remain under `tests/fixtures`.

## 0.1.0 - 2026-12-23

### New

- Initial pure-Rust SubSync Windows release with the Slint desktop app,
  headless CLI, shared core/subtitle/media/engine/jobs crates, native
  ffsubsync-style engine, optional bundled `alass` support, checksum-verified
  updater, Inno Setup installer, portable ZIP, WinGet manifest generation, and
  Windows CI release pipeline.
