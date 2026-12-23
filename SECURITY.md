# Security Policy

## Reporting a Vulnerability
Please report security issues privately via GitHub Security Advisories on `https://github.com/OsirisLord/SubSync`.

## Engineering Controls
- External tools (`ffmpeg`, `ffprobe`, `alass-cli`) are invoked via `std::process::Command` with explicit argv arrays — never shell string interpolation.
- Windows child processes use `CREATE_NO_WINDOW`.
- Configuration writes use atomic temp-file + rename (`subsync-platform::atomic_write`).
- Updates are fail-closed: the Rust updater accepts only stable GitHub release metadata, allows only official HTTPS GitHub asset URLs, verifies the exact installer filename's SHA-256 checksum, and never launches an unverified download. Checksums provide transport integrity; signed Windows binaries and installer metadata remain a future hardening step.
- License reports are generated with `cargo-about` into `THIRD_PARTY_LICENSES`. Dependency and license policy rules are kept in `deny.toml` for `cargo-deny` checks; `cargo-deny` is not currently invoked by the CI workflows.
