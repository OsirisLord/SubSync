# Changelog

## Unreleased

### Product

- Refined the native Slint desktop experience with a branded SubSync mark,
  consistent navigation icons, actionable empty states, clearer status
  feedback, modal dismissal, session-log controls, and complete update and
  embedded-audio preferences.
- Embedded the SVG brand assets into the desktop binary so installed and
  portable builds do not depend on the source checkout.

### Engineering

- Migrated the workspace to Rust edition 2024 and Cargo resolver 3.
- Removed the retired Python implementation and Python-only test/build files
  after recording the migration baseline; Rust parity fixtures remain under
  `tests/fixtures`.
- Added Docker CLI and noVNC runtime smoke tests to CI and bundled Linux
  `alass` beside container binaries.
- Added a release-oriented testing plan and refreshed project documentation.

## 0.1.0

- Initial Rust SubSync Windows release with the CLI, Slint desktop app,
  checksum-verified updater, Inno Setup installer, portable ZIP, and WinGet
  manifests.
