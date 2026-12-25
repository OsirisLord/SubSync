# Security Policy

## Reporting a Vulnerability
Please report security issues privately via GitHub Security Advisories on `https://github.com/OsirisLord/SubSync`.

## Engineering Controls
- External tools (`ffmpeg`, `ffprobe`, `alass-cli`) are invoked via `std::process::Command` with explicit argv arrays — never shell string interpolation.
- Windows child processes use `CREATE_NO_WINDOW`.
- Configuration writes use atomic temp-file + rename (`subsync-platform::atomic_write`).
- Updates are fail-closed: the Rust updater accepts only stable GitHub release metadata, allows only official HTTPS GitHub asset URLs, verifies the exact installer filename's SHA-256 checksum, and never launches an unverified download. The desktop downloads with visible progress into a temporary work directory and hands the verified installer to `subsync-updater.exe`, which re-downloads the checksum from the restricted URL allow-list and re-verifies the installer before running it.
- Audio decoding is native (Symphonia) for common codecs; `ffmpeg` is only an optional fallback for unsupported codecs and embedded-stream features. No external media tool is downloaded automatically.
- License and advisory checks run in a non-breaking `security-audit` GitHub Actions job (`cargo-deny` `0.22.3` checking `deny.toml` licenses and RustSec advisories) with least-privilege `contents: read` permissions. License reports are generated with `cargo-about` into `THIRD_PARTY_LICENSES`.
- Image-based subtitles (`.sup`, `.idx`, and VobSub `.sub` paired with `.idx`) are explicitly rejected instead of passed to text parsers.

## Windows Code Signing (S-02 Mitigation)
Current release binaries are unsigned, so Windows SmartScreen may show an "Unknown publisher" warning. **S-02 is release-blocking for layman UX.** No signing secrets or certificate are present in this repository; signing activates automatically only after the maintainer adds `WINDOWS_SIGN_PFX_BASE64` and `WINDOWS_SIGN_PFX_PASSWORD`.

`.github/workflows/ci.yml` already supports optional Authenticode signing with zero code changes. When both secrets below are added under **Settings → Secrets and variables → Actions**, tagged releases automatically sign `subsync-cli.exe`, `subsync-desktop.exe`, `subsync-updater.exe`, and `SubSync-<version>-windows-x64-setup.exe` using `signtool.exe` (SHA-256 + RFC 3161 timestamping) and verify each signature with `signtool verify /pa` **before** building `.sha256` checksums and WinGet manifests:

- `WINDOWS_SIGN_PFX_BASE64`: base64-encoded PKCS#12 (`.pfx`) code-signing certificate (for example, from Certum Open Source Code Signing or another trusted CA).
- `WINDOWS_SIGN_PFX_PASSWORD`: password protecting that `.pfx` file.

If you use **Azure Trusted Signing** (cloud HSM, no `.pfx` file), swap the `Invoke-SubSyncSign` call in `ci.yml` for the `azure/artifact-signing-action` step using your Azure OIDC secrets. If neither secret is set, CI continues to build unsigned artifacts and emits a clear log message.

Recommended mitigation sequence for broad distribution:
1. Configure Authenticode signing secrets in GitHub Actions.
2. Submit `OsirisLord.SubSync` to `microsoft/winget-pkgs` (see [`packaging/winget/README.md`](packaging/winget/README.md)). CI generates and self-validates manifests on tags, but no manifest is merged upstream yet, so `winget install` is not available until that happens.
3. Continue publishing and verifying `.sha256` checksums alongside every release asset.
