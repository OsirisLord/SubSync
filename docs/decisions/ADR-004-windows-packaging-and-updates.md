# ADR-004: Windows Packaging & Verified Updates

- **Status:** Accepted
- **Date:** 2026-12-22
- **Updated:** 2026-12-25

## Decision

1. Ship a **portable ZIP** with `SubSync_data` portable mode (falling back to
   legacy `AutoSubSync_data`) and an **Inno Setup** installer built on GitHub
   Actions using `x86_64-pc-windows-gnu` with pinned LLVM-MinGW. Avoid MSIX
   package-identity complexity for the first release.
2. The desktop performs an automatic or manual check against the stable GitHub
   Releases API and shows the available version and release notes. Installation
   is explicit: the desktop downloads the versioned x64 installer asset in-app
   with visible byte progress and verifies its exact `.sha256` asset. It then
   hands the already-verified installer to the standalone Rust updater, which
   re-verifies the filename and SHA-256 against the release checksum, validates
   HTTPS GitHub URLs, downloads the checksum over the restricted allow-list, and
   only then starts Inno Setup. A failed or interrupted download is never
   executed, and the updater also retains a direct download path when run from
   the command line.
3. The updater uses a per-installation lock to prevent concurrent operations.
   Inno Setup closes/restarts the application and preserves the stable AppId so
   upgrades and uninstall remain registered with Windows.
4. Checksums are transport integrity, not publisher identity. Code signing of
   the installer and binaries remains the next distribution hardening step;
   signed releases require `WINDOWS_SIGN_PFX_BASE64` and
   `WINDOWS_SIGN_PFX_PASSWORD` repository secrets (currently not configured, so
   published artifacts are unsigned).
5. WinGet manifests are generated and self-validated in the tag packaging job,
   and `OsirisLord.SubSync` is published in `microsoft/winget-pkgs`. Each new
   release requires submitting an updated manifest set upstream; `winget
   install` discoverability follows the WinGet source index refresh.
