# Changelog

All notable changes to SubSync are listed here. Versions follow
`MAJOR.MINOR.PATCH` and releases are published from matching `v`-prefixed tags.

## Unreleased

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
- **CI security & signing readiness:** added a non-breaking `security-audit`
  job running `cargo-deny` (licenses against `deny.toml` and RustSec
  advisories) and optional Authenticode signing in `ci.yml` gated on
  `WINDOWS_SIGN_PFX_BASE64` / `WINDOWS_SIGN_PFX_PASSWORD`.

### Improved

- **Installer & updater handoff:** added `CloseApplicationsFilter` in
  `subsync.iss` so Restart Manager avoids closing `subsync-updater.exe` mid-
  install, marked `subsync-updater.exe` with `restartreplace`, added installer
  PE version metadata and URLs, and added `[UninstallDelete]` cleanup for
  `.subsync-update.lock`.
- **WinGet packaging:** added `/CLOSEAPPLICATIONS`, `UpgradeBehavior`, and
  `AppsAndFeaturesEntries` to `New-Manifest.ps1`, switched manifest writes to
  BOM-free UTF-8, and documented exact `wingetcreate submit` / `update`
  commands in `packaging/winget/README.md`.

### Notes

- Full post-merge workspace suite verified at **167 passed, 0 failed** on
  `x86_64-pc-windows-gnullvm` (`cargo fmt`, `cargo clippy -D warnings`, and
  `cargo test --workspace --locked` all exit `0`).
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
