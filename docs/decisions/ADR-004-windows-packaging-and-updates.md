# ADR-004: Windows Packaging & Verified Updates

- **Status:** Accepted
- **Date:** 2026-12-22

## Decision

1. Ship a **portable ZIP** with `SubSync_data` portable mode (falling back to
   legacy `AutoSubSync_data`) and an **Inno Setup** installer built on GitHub
   Actions using `x86_64-pc-windows-gnullvm`. Avoid MSIX package-identity
   complexity for the first release.
2. The desktop performs an automatic or manual check against the stable GitHub
   Releases API. Installation is explicit: the standalone Rust updater selects
   only the versioned x64 installer asset, downloads its exact `.sha256` asset,
   validates HTTPS GitHub URLs, verifies SHA-256, and only then starts Inno
   Setup. A failed or interrupted download is never executed.
3. The updater uses a per-installation lock to prevent concurrent operations.
   Inno Setup closes/restarts the application and preserves the stable AppId so
   upgrades and uninstall remain registered with Windows.
4. Checksums are transport integrity, not publisher identity. Code signing of
   the installer and binaries remains the next distribution hardening step.
