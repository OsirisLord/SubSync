# ADR-004: Windows Packaging & Notify-Only Updates

- **Status:** Accepted
- **Date:** 2026-12-19

## Decision
1. Ship **portable ZIP** (with `SubSync_data` portable mode, falling back to legacy `AutoSubSync_data`) and **Inno Setup** installer built on GitHub Actions (`x86_64-pc-windows-msvc`). Avoid MSIX package-identity complexity.
2. Ship **notify-only** update checks in v1 (HTTPS check against GitHub Releases metadata). Do **not** rely on a checksum fetched from the same GitHub release as proof of integrity. Add `minisign` signature verification before enabling any automated download/install.
