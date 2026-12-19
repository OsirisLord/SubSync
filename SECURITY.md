# Security Policy

## Reporting a Vulnerability
Please report security issues privately via GitHub Security Advisories on `https://github.com/OsirisLord/AutoSubSyncRust`.

## Engineering Controls
- External tools (`ffmpeg`, `ffprobe`, `alass-cli`) are invoked via `std::process::Command` with explicit argv arrays — never shell string interpolation.
- Windows child processes use `CREATE_NO_WINDOW`.
- Configuration writes use atomic temp-file + rename (`autosubsync-platform::atomic_write`).
- Auto-updates are **notify-only** in v1 (same-release checksums are not treated as cryptographic trust; `minisign` signature verification is required before self-update).
- License & dependency auditing uses `cargo-deny` (CI) and `cargo-about` (`THIRD_PARTY_LICENSES`).
