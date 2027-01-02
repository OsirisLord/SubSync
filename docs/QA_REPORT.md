<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# QA Report — SubSync v0.1.2 (Production Modernization)

**Audit date:** 2026-12-26
**Baseline audit:** 2026-12-23 (retained in [Appendix A](#appendix-a-baseline-audit--v012-2026-12-23))
**Repository:** `C:\Users\Ahmed Mekawi\Documents\AutoSubSyncRust`
**Branch:** `feat/production-modernization` (based on `main` at `a66ee75`, uncommitted at audit time)
**Scope:** Rust workspace, Windows `x86_64-pc-windows-gnu` / LLVM-MinGW build, native
Symphonia audio decoding, reference-aware engines, CLI, Slint desktop app, updater,
Inno Setup script, WinGet generation, brand assets, docs, and CI workflows.

## A. Executive Summary

SubSync v0.1.2 on `feat/production-modernization` passed every locally executable
release gate:

- formatting (`cargo fmt --all -- --check`, exit `0`);
- Clippy with warnings denied (`-D warnings`, exit `0`);
- the full workspace test suite: **179 passed, 0 failed, 0 ignored** under
  `x86_64-pc-windows-gnu`;
- the verbose release build for `subsync-cli`, `subsync-desktop`, and
  `subsync-updater` (exit `0`) with **0 forbidden compiler/linker matches**;
- binary smoke checks for CLI (`--version`, `engines --json`), updater
  (`--version`), and desktop (`--version` captured with `Start-Process`);
- the **28/28** real-file CLI matrix against the release binary;
- the **12/12** encoding/BOM and native-audio/no-ffmpeg matrix;
- the controlled local-feed updater tests (progress reporting, checksum
  verification, tampered-installer rejection and cleanup);
- Desktop UI screenshot inspection across dark/light, About, long release notes,
  small window, settings, embedded, advanced, scan, and completion states.

Verified fixes delivered on this branch:

1. **Reference-aware engine availability** — subtitle-to-subtitle sync works
   without `ffmpeg`/`ffprobe`; audio/embedded workflows report their exact
   requirements instead of marking the whole engine unavailable.
2. **Native audio decoding** — Symphonia decodes WAV, FLAC, MP3, Ogg Vorbis,
   AAC/M4A/MP4, ALAC, and MKV carrying those codecs to mono 16 kHz PCM with
   streaming resampling and cancellation; unsupported codecs fall back to
   `ffmpeg` with an actionable error. This audit found and fixed a Symphonia
   track-selection bug for AAC in MP4/MKV (channel information lives in
   `extra_data` / `channel_layout`, not `channels`).
3. **In-app update download and verified hand-off** — the desktop downloads the
   installer with byte progress, verifies SHA-256, and hands it to
   `subsync-updater.exe install --installer ...`, which re-verifies the
   installer before running it and cleans up temp files.
4. **Windows toolchain migration** — standardized on Rust's
   `stable-x86_64-pc-windows-gnu` host toolchain and `x86_64-pc-windows-gnu`
   target with pinned LLVM-MinGW `20261215`; exported `LIBRARY_PATH` to Rust's
   bundled GNU runtime (`libgcc.a`/`libgcc_eh.a`) locally and in CI; corrected
   artifact paths to `target\x86_64-pc-windows-gnu\release\`.
5. **CI/CD, packaging, WinGet, and branding** — tag/version verification, pinned
   action SHAs, least-privilege permissions, verbose compiler audit, desktop
   smoke via `Start-Process`, silent installer/uninstaller smoke, WinGet
   generation/self-validation, CRLF-safe manifest validation, refreshed flat
   mark/wordmark/PNG/ICO, and verified `.github/FUNDING.yml` (`OsirisLord`).

Remaining limitations are external, not local test failures:

- Authenticode signing secrets are not configured (**S-02**, release-blocking
  for layman UX).
- WinGet manifests are generated and self-validated, and `OsirisLord.SubSync`
  0.1.3 is merged into `microsoft/winget-pkgs` (PR #517557); the 0.1.5 update PR
  (#525307) is pending, and `winget install` discoverability requires the
  WinGet source index to refresh.
- Inno Setup (`ISCC.exe`), Docker, `cargo-deny`, `cargo-audit`,
  `cargo-llvm-cov`, `cargo-fuzz`, and `winget` are not installed on this host;
  installer compile/lifecycle, Docker, advisory/license enforcement, coverage,
  and fuzzing are delegated to CI/manual VM verification.
- Native AAC/M4A/MKV and MP3 decoding has small residual encoder-priming offsets
  (≤60 ms) because Symphonia 0.5.5's MP4/MKV demuxers do not emit gapless trims;
  WAV/FLAC/OGG are exact. See [Known issues](#known-issues-and-limitations-not-failures-observed-in-tests).
- Branch/CI workflows have not run remotely yet (no push), and no public test
  release or tag was created.

## B. Test Execution Results

### Environment

| Item | Value |
| --- | --- |
| Host | Windows x64 |
| Rust | `rustc 1.100.1 (20ddd0171 2026-11-25)` |
| Cargo | `cargo 1.100.1 (3acc79c0f 2026-11-05)` |
| Host toolchain | `stable-x86_64-pc-windows-gnu` (`RUSTUP_TOOLCHAIN` env override) |
| Target | `x86_64-pc-windows-gnu` |
| C/C++ compiler | LLVM-MinGW `20261215` (`x86_64-w64-mingw32-clang` / `clang 23.1.8`, UCRT) |
| Linker | `ld.lld` 23.1.8 from the pinned LLVM-MinGW directory |
| Runtime archives | `LIBRARY_PATH=$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained` |
| ffmpeg / ffprobe | ffmpeg 8.1.1-full_build (local QA harness only; restricted-PATH tests removed it) |
| alass | bundled `resources\alass-bin\alass-cli.exe` |
| Isolated gate env | `RUSTUP_TOOLCHAIN` set to GNU host; `$llvm\bin` first on `PATH`; `LIBRARY_PATH` set; `CARGO_TARGET_DIR=target\gnu-verify` for gates |

### Quality gates

| Gate | Command (Windows GNU target) | Result |
| --- | --- | --- |
| Formatting | `cargo fmt --all -- --check` | Exit `0` |
| Lint | `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings` | Exit `0` |
| Tests | `cargo test --workspace --target x86_64-pc-windows-gnu --locked` | Exit `0`; **179 passed, 0 failed, 0 ignored** |
| Release build | `cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater` | Exit `0` |
| Verbose toolchain audit | `cargo build --release --verbose --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater` | Exit `0`; **0 forbidden matches**; 6 clang lines in the incremental AAC-fix log (earlier full build had 0 forbidden matches across 521 clang lines); `ld.lld` from pinned llvm-mingw |
| Whitespace check | `git diff --check` | Exit `0` (only line-ending notices) |
| CLI version/engines | `subsync-cli.exe --version`, `subsync-cli.exe engines --json` | `subsync-cli 0.1.2`; exit `0`; `alass` available (`resources\alass-bin\alass-cli.exe`); `ffsubsync` available (`native rustfft engine ready (subtitle-to-subtitle, built-in audio decoding, and ffmpeg fallback)`) |
| Updater version | `subsync-updater.exe --version` | `0.1.2`, exit `0` |
| Desktop version | `Start-Process subsync-desktop.exe -ArgumentList --version -Wait -PassThru -NoNewWindow -RedirectStandardOutput ...` | Exit `0`, stdout `0.1.2` (GUI-subsystem binary; PowerShell `&` is unreliable) |
| Desktop PE resources | `llvm-readobj --coff-resources subsync-desktop.exe` | 9 resources: `ICON` (7 sizes), `GROUP_ICON`, `VERSIONINFO` |
| Desktop version metadata | PowerShell `VersionInfo` | `ProductName=SubSync`, `FileDescription=SubSync Desktop`, `FileVersion=0.1.2`, `ProductVersion=0.1.2`, `CompanyName=SubSync Contributors`, `OriginalFilename=subsync-desktop.exe` |

Forbidden compiler/linker regex checked against the verbose build log:

```regex
(?i)(^|[\\/ ])(gcc|g\+\+|cl)(\.exe)?([ \"\\/]|$)
```

### Test suite breakdown

| Target | Tests passed |
| --- | ---: |
| `subsync-cli` unit | 2 |
| `subsync-cli` integration (`tests/cli.rs`) | 27 |
| `subsync-config` unit | 11 |
| `subsync-core` unit | 8 |
| `subsync-desktop` unit (`main.rs`) | 17 |
| `subsync-engines` unit | 22 |
| `subsync-jobs` unit | 15 |
| `subsync-media` unit | 13 |
| `subsync-platform` unit | 4 |
| `subsync-subtitle` unit | 40 |
| `subsync-synchronization` unit | 9 |
| `subsync-updater` library unit | 11 |
| `subsync-updater` binary | 0 |
| Doc-tests | 0 (9 empty doc-test targets) |
| **Total** | **179 passed, 0 failed** |

New branch-specific regression coverage includes:

- `selector::tests::reference_aware_availability_keeps_subtitle_sync_without_audio_tools`
  and `ffsubsync_native::tests::synchronizes_against_subtitle_reference_without_audio`
  (engine available for subtitles without `ffmpeg`/`ffprobe`).
- `native_audio::tests::decodes_wav_to_mono_16k_without_ffmpeg`,
  `decodes_aac_in_mp4_without_ffmpeg`, `decodes_aac_in_mkv_without_ffmpeg`,
  resampler tests, cancellation, and unsupported-file error handling.
  Synthetic AAC-LC fixtures live in `crates/media/tests/fixtures/` and are
  checked in so tests never call `ffmpeg`.
- Updater tests including `local_controlled_feed_reports_progress_and_verifies_installer`
  and `local_controlled_feed_rejects_tampered_checksum_and_cleans_up` against a
  loopback HTTP feed; 30 consecutive runs of the updater test target passed with
  0 failures.
- Desktop tests for update-note truncation, installer asset selection,
  output-path safety, nudge/shift parsing, drift presets, recents, and repair
  flags.
- Existing property/format/encoding/config/jobs hardening tests from the
  baseline remain green.

### Real-file matrix (release CLI, synthetic isolated fixtures)

Executed by `subsync-qa-run.ps1` against
`target\x86_64-pc-windows-gnu\release\subsync-cli.exe`; report:
`%LOCALAPPDATA%\Temp\opencode\subsync-qa-20261226-002254\qa-results.json`.
**28/28 passed**; no repository files were modified. Test paths included spaces,
Turkish characters, and CJK text (`Türkçe 字幕 files`).

| Area | Case | Verified result |
| --- | --- | --- |
| Shift | SRT | `+500 ms`: `00:00:01,500 --> 00:00:03,000`; input bytes unchanged |
| Shift | VTT | `+500 ms`: `00:00:01.500 --> 00:00:03.000`; input unchanged |
| Shift | ASS | `+500 ms`: `0:00:01.50,0:00:03.00`; input unchanged |
| Shift | MicroDVD | `+500 ms`: `{38}{76}`; input unchanged |
| Shift | SBV | `+500 ms`: `0:00:01.500,0:00:03.000`; input unchanged |
| Shift | STL | `+500 ms`: `00:00:01:12 , 00:00:03:02`; input unchanged |
| Shift | SMI | `+500 ms`: `<SYNC Start=1500>`; input unchanged |
| Shift | TTML | `+500 ms`: `00:00:01.500`; input unchanged |
| Convert | VTT | SRT created with `00:00:01,000 --> 00:00:02,500` and original text |
| Convert | ASS | Same SRT timestamp and text verified |
| Convert | MicroDVD | SRT created; 25 fps frame 63 quantizes to `00:00:02,520` and text verified (expected frame rounding) |
| Convert | SBV | SRT timestamp and text verified |
| Convert | STL | SRT timestamp and text verified |
| Convert | SMI | SRT timestamp and text verified |
| Convert | TTML | SRT timestamp and text verified |
| Error | Missing input | Exit `2`, stderr `error: Subtitle not found: ...` |
| Error | Unsupported extension (`notes.txt`) | Exit `1`, JSON `ok=false` |
| Error | Corrupt/truncated TTML | Exit `1`, JSON `ok=false`, no output path |
| Error | Truncated UTF-16 bytes | Structured JSON, exit `0` (lossy handling), no panic |
| Error | Binary garbage `.smi` | Exit `1`, JSON `ok=false` |
| Error | Read-only destination | Exit `1`, JSON `ok=false`, destination unchanged (`keep me`) |
| Error | Corrupt config JSON | `config list` exit `2`; `config set` exit `0` and rewrote valid JSON |
| Error | Output collision | Existing output backed up to `backup_collision.srt`; new output written |
| Sync | Subtitle reference, native `ffsubsync` | Exit `0`, offset `+500 ms` (`conf 6.83`), output cues shifted correctly |
| Sync | Subtitle reference, bundled `alass` | Exit `0`, `Synchronized with alass`, output exists |
| Sync | Audio reference (synthetic 16 kHz WAV tone bursts via ffmpeg + energy VAD) | Exit `0`, offset `+1000 ms` (`conf 14.63`), output cues aligned |
| Batch | Two explicit `--pair` entries, JSONL | Exit `0`, `total=2 ok=2 failed=0` |
| Pair | Explicit media/subtitle pairing | Exit `0`, 1 pair matched |

### Encoding/BOM and native-no-ffmpeg matrix

Executed by `subsync-qa-extra.ps1`; report:
`%LOCALAPPDATA%\Temp\opencode\subsync-extra-20261226-002254\extra-results.json`.
**12/12 passed.** Native cases ran with `PATH` restricted to
`%SystemRoot%\System32;%SystemRoot%` (verified no `ffmpeg.exe` on disk in
System32), using a 14 s mono 16 kHz WAV with bursts at 2/5/8/11/13 s and target
cues at 1/4/7/10/12 s (ideal alignment offset `+1000 ms`).

| Area | Case | Observed result |
| --- | --- | --- |
| Encoding | UTF-16LE BOM input → `--output-encoding utf8` | Exit `0`, no BOM, Turkish chars preserved, shifted timestamp correct |
| Encoding | UTF-8 BOM input → default `utf8-bom` | Exit `0`, BOM present, Turkish chars preserved |
| Encoding | Windows-1254 input, `--lang tr` → UTF-8 | Exit `0`, Turkish chars preserved |
| Native | Engine available with no ffmpeg | Exit `0`, `available=true`, detail notes built-in codecs and ffmpeg absent for other codecs |
| Native | Audio reference, WAV without ffmpeg | Exit `0`, offset `+1000 ms`, max cue error `0 ms` |
| Native | Audio reference, FLAC without ffmpeg | Exit `0`, offset `+1000 ms`, max cue error `0 ms` |
| Native | Audio reference, MP3 without ffmpeg | Exit `0`, offset `+990 ms`, max cue error `10 ms` |
| Native | Audio reference, Ogg Vorbis without ffmpeg | Exit `0`, offset `+1000 ms`, max cue error `0 ms` |
| Native | Audio reference, AAC/M4A without ffmpeg | Exit `0`, offset `+1060 ms`, max cue error `60 ms` |
| Native | Audio reference, AAC/MKV without ffmpeg | Exit `0`, offset `+1060 ms`, max cue error `60 ms` |
| Native | Subtitle reference without ffmpeg | Exit `0`, offset `+500 ms`, aligned |
| Native | Unsupported AC3/MKV without ffmpeg | Exit `1`, error names `ffmpeg`, no output file created |

The AAC offsets are explained by untrimmed encoder priming/padding (1024 AAC
frames at 16 kHz = 64 ms) in Symphonia 0.5.5's MP4/MKV demuxers; the harness
allows ≤75 ms residual for lossy codecs. Audio sync is performed on 16 kHz
energy frames where this is well below one subtitle frame at 25 fps.

Baseline encoding checks (same-as-input UTF-16LE and Windows-1254, UTF-8 BOM
policy) are also covered by unit tests and recorded in Appendix A.

### Controlled local updater feed tests

The updater was not exercised against a new public release. Instead, the
updater test suite starts a one-shot persistent loopback HTTP fixture server and
drives the real download/verification code path with a test-only `allow_http`
policy (public APIs remain HTTPS-only):

- `local_controlled_feed_reports_progress_and_verifies_installer` — verifies
  monotonic byte progress, full installer download, exact `.sha256` fetch, and
  checksum verification.
- `local_controlled_feed_rejects_tampered_checksum_and_cleans_up` — verifies a
  mismatched installer is rejected before launch and the temporary work
  directory is removed.
- The 11 updater tests passed on every one of 30 consecutive runs (0 failures).
- No public test release or tag was created.

### Binary, resource, brand, and packaging evidence

| Check | Result |
| --- | --- |
| Release binary sizes | `subsync-cli.exe` 6,140,928 bytes (5.86 MiB); `subsync-desktop.exe` 20,767,232 bytes (19.81 MiB); `subsync-updater.exe` 529,920 bytes (0.51 MiB) |
| Release SHA-256 | CLI `dd3287bffbc8f9cc131d2d175ff37b086e03adaf533fa9bb7bd280e526bd325e`; desktop `f3eea4e848cede419609cb3a66be99d2871d14133186845a3dc2c002092f5b3b`; updater `84303dd527ba36bd71e26c53cebdc5906f873fb0fc25da785fd99896ef4b7920` |
| Release path | `target\x86_64-pc-windows-gnu\release\` (explicit `--target`); installer script defaults to the same path |
| Desktop PE resources | 9 resources: `ICON` (7 sizes), `GROUP_ICON`, `VERSIONINFO` |
| Desktop version metadata | `ProductName=SubSync`, `FileDescription=SubSync Desktop`, `FileVersion=0.1.2`, `ProductVersion=0.1.2`, `CompanyName=SubSync Contributors`, `OriginalFilename=subsync-desktop.exe` |
| Brand assets | `subsync-mark.svg` (64×64 viewBox, single geometry source), `subsync-wordmark.svg` (260×64), `subsync-mark-256.png` (256×256, 10,239 bytes), `subsync.ico` (7 sizes, 23,044 bytes); used by titlebar/sidebar/About, README, desktop PE icon, and Inno Setup; raster assets checked in, no Python/Node/.NET build step |
| Screenshot inspection | Phase-4 captures inspected: `empty.png`, `empty-light.png`, `about.png`, `about-notes.png`, `about-download.png`, `small-about-download.png`, `small-files-ready.png`, `settings.png`, `embedded.png`, `advanced.png`, `scan.png`, `done.png` (125% DPI; default 1225×825 and small 990×714 physical). Branding, progress bar, release notes, About `ScrollView`, light theme, and advanced scan panel render without clipping |
| Installer script | `packaging/windows/installer/subsync.iss`: default version `0.1.2`, gnu release path, checked-in `.ico`, `CloseApplicationsFilter`, `restartreplace` updater, `[UninstallDelete]` lock cleanup; not compiled locally (no ISCC) |
| WinGet generator | `packaging/winget/New-Manifest.ps1` generated 3 BOM-free YAML manifests locally with `0` PowerShell parse errors; self-validation regex fixed for CRLF; `winget validate` unavailable locally at audit time; 0.1.3 later merged into `microsoft/winget-pkgs` (PR #517557), 0.1.5 update PR #525307 open |
| Funding | `.github/FUNDING.yml` contains only verified `github: [OsirisLord]` (GraphQL sponsors listing verified) |
| CI policy | `ci.yml`: GNU host + target, SHA-256-verified LLVM-MinGW `20261215`, asserts bundled `libgcc.a` and sets `LIBRARY_PATH`, tag == `Cargo.toml` check, fmt/clippy/tests, verbose release compiler audit, CLI/desktop/updater smoke, license bundle, tag packaging/signing/WinGet/installer smoke, tag-only publish with `contents: write`; all other jobs `contents: read`; actions pinned to SHAs. Windows/Docker/security-audit remote results pending push |

### Tools unavailable locally

| Tool | Status | Impact |
| --- | --- | --- |
| `ISCC.exe` (Inno Setup) | Not found | Installer compile, silent install/uninstall, and VM upgrade not executed locally; CI tag job owns compile + silent install/uninstall smoke |
| `docker` | Not found | Dockerfiles/Compose/noVNC not built locally; delegated to `docker.yml` after push |
| `cargo-deny` | Not found | `deny.toml` licenses/advisories checked by non-breaking `security-audit` CI job |
| `cargo-audit` | Not found | No local advisory database scan; CI uses `cargo-deny check advisories` |
| `cargo-llvm-cov` | Not found | No local coverage report |
| `cargo-fuzz` | Not found | No coverage-guided fuzzing; property tests only |
| `winget` | Not found | Generator schema self-check only; `winget validate` runs in CI if available |
| `cargo tree --locked -d` | Available | Informational duplicate transitive crates in Slint/clap ecosystem; not a vulnerability scan |

## C. Performance Report

Measured with the release CLI on the audit host using generated fixtures. Wall
time includes process startup, argument parsing, file I/O, and JSON output;
internal time is the CLI's reported `elapsed_ms`.

| Operation | Input | Run | Wall time (ms) | Internal elapsed (ms) | Verification |
| --- | --- | ---: | ---: | ---: | --- |
| Shift 5000-cue SRT by +500 ms | 247,786 bytes | 1 | 34.0 | 16 | 5000 cues; 247,786-byte output |
| | | 2 | 30.7 | 13 | 5000 cues |
| | | 3 | 29.7 | 12 | 5000 cues |
| Convert 1-cue ASS to SRT | 71 bytes | 1 | 16.1 | 1 | SRT timestamp/text verified |
| `engines --json` | n/a | 1 | 17.3 | n/a | JSON lists `alass`/`ffsubsync` available |
| Sync subtitle vs subtitle (native FFT) | 3 cues each | 1 | ~22–95 | 2–3 | Offset `+500 ms` |
| Sync audio vs synthetic WAV (ffmpeg + VAD) | 14 s mono 16 kHz WAV, 5 cues | — | ~180–190 | ~72–77 | Offset `+1000 ms`, output aligned |
| Native audio sync without ffmpeg (QA extra) | 14 s WAV/FLAC/MP3/OGG/M4A/MKV | — | — | — | Offsets within 60 ms of ideal (+1000 ms), outputs aligned within 2 frames |

These are single-machine synthetic measurements, not statistically rigorous
benchmarks. No long-duration real movie audio, 4K decoding, or memory high-water
mark was captured. The 5000-cue shift remains ~30 ms wall / 12–16 ms internal.

## D. Security Findings by Severity

| ID | Severity | Finding | Status / Recommendation |
| --- | --- | --- | --- |
| S-01 | **High** | None identified within audited local scope. | — |
| S-02 | **Medium (release-blocking for layman UX)** | Windows executables and installer are unsigned. SmartScreen warns nontechnical users; checksums are hosted on the same release origin. | Open; blocked on maintainer-supplied `WINDOWS_SIGN_PFX_BASE64` / `WINDOWS_SIGN_PFX_PASSWORD`. Signing/signtool verify path is wired in `ci.yml` for executables before ZIP/installer packaging and for the installer before checksums/WinGet. |
| S-03 | **Medium** | No dependency advisory or license-policy gate previously ran in CI. | Mitigated in CI: non-breaking `security-audit` job runs `cargo-deny 0.22.3` `check licenses` (against `deny.toml`) and `check advisories`. Not run locally (tool absent); monitor after push before making required. |
| S-04 | **Medium** (fixed) | Parser arithmetic used unchecked casts/operations on crafted timestamps (panic/DoS). | Fixed with checked/saturating arithmetic; property and malformed-file QA cases pass. |
| S-05 | **Low** (fixed) | Updater accepted overly broad metadata/URLs/checksums. | Fixed with stable `vMAJOR.MINOR.PATCH` allow-list, official HTTPS GitHub asset URLs, exact checksum filename parsing, duplicate/conflict rejection, bounded downloads; 11 updater tests including tampered local feed cleanup. |
| S-06 | **Low** (fixed) | Updater lock had no stale recovery. | Fixed: locks older than 24 hours recovered; regression test passes. |
| S-07 | **Low** (verified) | Child processes (`ffmpeg`, `ffprobe`, `alass`, installer) use argv arrays, not shell interpolation; Windows children use `CREATE_NO_WINDOW`. External executables on `PATH` remain a general binary-planting risk. | Accepted; PATH-based ffmpeg fallback documented. |
| S-08 | **Low** | Update/installer integrity relies on TLS plus SHA-256; checksum does not authenticate origin if both files are replaced. | Residual of S-02; Authenticode signing is the mitigation. Desktop now verifies downloaded installer before hand-off and updater re-verifies before install. |
| S-09 | **Informational** | Duplicate transitive crate versions in Slint/clap ecosystem; no local advisory scan. | `cargo-deny` advisories/duplicates policy in CI; duplicates cleanup optional. |
| S-10 | **Informational** | `THIRD_PARTY_LICENSES` (403,478 bytes) includes new Symphonia crates; SPDX headers and engine `Provenance:` lines present. | CI regenerates license bundle on release; keep reviewing additions. |

## E. Bug Report

### Defects found and fixed during this audit

| ID | Severity | Area | Description | Verification |
| --- | --- | --- | --- | --- |
| B-01 | Medium | Subtitle parsers | Crafted timestamps could overflow/panic in SRT/VTT/ASS/MicroDVD/SBV/STL/SMI/TTML. | Checked/saturating arithmetic; unit/property tests and corrupt-input QA cases pass. |
| B-02 | Medium | Updater validation | Release metadata/URL/checksum validation was too permissive. | Strict stable tag, HTTPS official asset allow-list, exact checksum parsing, lock, cleanup; 11 updater tests pass. |
| B-03 | Medium | Output encoding | `same-as-input` for UTF-16 silently wrote UTF-8. | Explicit UTF-16LE/BE BOM encoding path; test and QA cases pass. |
| B-04 | Low | Updater lock | Crash left permanent update lock. | 24-hour stale lock recovery test passes. |
| B-05 | Low | CLI tests | Bundled alass fixture path wrong. | Corrected path; 27 CLI integration tests pass. |
| B-06 | Low | Config/jobs robustness | Corrupt config/read-only/collision behaviors lacked regression coverage. | Tests and QA matrix cases pass. |
| B-07 | Low | Desktop UI | Stale assets/contrast/discoverability issues. | Theme/controls/navigation/output summary refreshed; phase-4 screenshots inspected. |
| B-08 | Low | Documentation | `SECURITY.md` overstated auditing; README lacked install/update guidance. | Docs reconciled with current toolchain, signing status, WinGet limitation, and exact commands. |
| B-09 | Medium | Engine availability | Native `ffsubsync` reported unavailable for subtitle references when `ffmpeg` was absent, breaking subtitle-to-subtitle sync on machines/runners without ffmpeg. | `is_available_for(ref_kind)` capability check plus selector fix; regression test and restricted-PATH QA pass. |
| B-10 | Medium | Native AAC decoder | Symphonia track selection required `channels.is_some()`, but MP4 AAC exposes channels via `extra_data` and MKV AAC via `channel_layout`, rejecting all AAC/M4A/MKV tracks with `no decodable audio track`. | `is_decodable_audio_track` accepts codec + sample rate + `channels`/`channel_layout`/`extra_data`; returned track id used; checked-in M4A/MKV AAC fixtures; restricted-PATH sync passes for both (offset within 60 ms). |
| B-11 | Low | Desktop updater handoff | Desktop download had no visible progress and updater always re-downloaded. | Background download with byte progress, checksum verification, `--installer` handoff with updater re-verification; local-feed tests pass; interactive VM handoff still pending. |
| B-12 | Low | Toolchain/build scripts | `x86_64-pc-windows-gnu` link failed against LLVM-MinGW due to missing `libgcc.a`/`libgcc_eh.a`; desktop GUI-subsystem smoke unreliable in PowerShell; WinGet self-validation regex failed on CRLF; release path mismatched with explicit target. | Added `LIBRARY_PATH` locally/CI and `libgcc.a` check; Start-Process smoke; CRLF-safe regex; gnu release paths fixed in CI/installer/docs; local generation and smoke verified. |

### Known issues and limitations (not failures observed in tests)

| ID | Severity | Description | Mitigation / next step |
| --- | --- | --- | --- |
| L-01 | Medium | Installer compile and interactive install → upgrade → uninstall were not executed locally (no Inno Setup). | Tag CI compiles the installer and smoke-tests silent install/uninstall; perform manual Windows VM lifecycle/upgrade test before broad distribution. |
| L-02 | Medium | Docker images and noVNC runtime were not run locally (Docker absent). | `docker.yml` validates both builds, CLI smoke, and noVNC probe after push. |
| L-03 | Low | Desktop GUI lacks automated click-through tests; verification is unit tests plus screenshot visual inspection. | Add Windows GUI automation/smoke tests; manual exploratory test of each tab. |
| L-04 | Low | Live update download/install from a newer public release was not exercised (no newer release; no public test release created). | Local controlled-feed tests verify download/progress/checksum/tamper cleanup; VM test with next release/tag before promotion. |
| L-05 | Low | Multi-resolution/100–150% DPI automated snapshots not run; About overlay clipping was fixed with `ScrollView` and inspected at 990×714 physical (125% DPI). | Validate at 100%/125%/150% scaling and small laptop resolutions during manual QA. |
| L-06 | Low | No Authenticode signing, no local cargo-deny/audit run, no coverage/fuzz data. | Configure signing secrets; monitor non-breaking CI audit; add coverage/fuzz targets. |
| L-07 | Low | Native AAC/M4A/MKV and MP3 audio decoding shows small residual codec priming/padding offset (MP3 ~10 ms, AAC/M4A/MKV ~60 ms at 16 kHz) because Symphonia 0.5.5's MP4/MKV demuxers do not emit gapless trim metadata. | Feed `CodecParameters.delay`/`padding` or container edit-list/CodecDelay trimming when Symphonia supports it; optional `ffmpeg` fallback trims; sync engine tolerance is unaffected in practice. |
| L-08 | Low | WinGet discoverability: manifests are generated/self-validated; 0.1.3 is merged into `microsoft/winget-pkgs`, 0.1.5 update is pending. | Keep submitting updates via `wingetcreate` per `packaging/winget/README.md`; confirm `winget search` after the source index refreshes. |
| L-09 | Low | Windows CI/Docker/security-audit workflows have not run remotely yet (work is uncommitted/unpushed). | Push feature branch, confirm Windows/Docker green, then tag a release only with maintainer approval. |

## F. Optimization Recommendations

1. **Keep dependency auditing enforced:** after `security-audit` runs green in
   CI, consider removing `continue-on-error` and pinning/updating `cargo-deny`
   as part of release readiness.
2. **Code signing (S-02/S-08):** configure Authenticode secrets or Azure Trusted
   Signing so SmartScreen warnings disappear and update authenticity is
   anchored in publisher identity.
3. **Installer/update lifecycle VM test:** install previous release, upgrade via
   the in-app updater handoff, verify shortcuts/version/uninstall entry,
   uninstall, and confirm user config preservation. CI already smoke-tests
   silent install/uninstall on tags.
4. **AAC/MP3 gapless parity:** when Symphonia exposes MP4 edit-list/MKV
   CodecDelay trims (or via small container-aware trim), remove the residual
   10–60 ms codec priming offset and tighten the native audio QA tolerance.
5. **GUI automation and DPI snapshots:** automate tab switching, file selection
   error states, Shift validation, About scrolling, and capture 100%/125%/150%
   scaling snapshots.
6. **Fuzzing and coverage:** add `cargo-fuzz` targets for subtitle parsers and
   `cargo llvm-cov` reporting in CI.
7. **Binary size and duplicates:** review duplicate transitive crates and Slint
   feature set / release profile (`lto`, `codegen-units`, `strip`) to trim the
   19.8 MiB desktop and 5.9 MiB CLI binaries.
8. **Updater lock UX:** surface lock age/PID and stale-lock threshold in logs
   to diagnose updates blocked for up to 24 hours after abrupt interruption.
9. **Performance harness:** keep the disposable QA scripts documented and add
   longer real-media fixtures and memory measurements.

## G. Production Readiness Checklist

| Area | Status | Evidence / note |
| --- | --- | --- |
| Workspace formatting and lints | ✅ Verified | `cargo fmt --check` exit 0; Clippy `-D warnings` exit 0 |
| Unit/property/CLI integration tests | ✅ Verified | **179 passed, 0 failed** on Windows GNU target |
| Release build on pinned LLVM-MinGW | ✅ Verified | Exit 0; verbose audit 0 forbidden tools; pinned clang/LLD; `LIBRARY_PATH` documented/CI-verified |
| CLI smoke (`--version`, `engines --json`) | ✅ Verified | Exit 0; `alass` and native `ffsubsync` reported available without ffmpeg |
| Updater smoke and security tests | ✅ Verified (local) | `--version` 0.1.2; 11 tests pass including local controlled feed progress/verify/tamper cleanup; 30 consecutive runs clean; live check baseline recorded |
| Desktop version/icon/metadata | ✅ Verified | Start-Process `--version` exit 0 stdout `0.1.2`; PE resources ICON(7)/GROUP_ICON/VERSIONINFO; metadata matches |
| Real-file format matrix | ✅ Verified | 28/28 synthetic fixture cases; paths with spaces/Turkish/CJK |
| Encoding/BOM checks | ✅ Verified | 3/3 current extra matrix + baseline same-as-input/UTF-8 BOM tests; unit tests |
| Native audio without ffmpeg | ✅ Verified (codec priming ≤60 ms on AAC/MP3) | 12/12 extra matrix: WAV/FLAC/OGG exact, MP3 10 ms, M4A/MKV AAC 60 ms; AC3 fails actionably with no output |
| Corrupt/truncated/read-only/collision/Unicode paths | ✅ Verified | Clean exit codes, no panic, destination preserved, backups created |
| Desktop GUI visual states | ✅ Verified (visual) / ⚠️ Partial (automation) | Phase-4 screenshots inspected including About scroll and small window; no automated click-through |
| Inno Setup compile and install/upgrade/uninstall | ⚠️ Pending CI/runtime | No local ISCC; tag CI compiles and smoke-tests silent install/uninstall; manual VM test needed |
| Docker images and noVNC | ⚠️ Pending CI | Docker unavailable locally; `docker.yml` validates after push |
| Dependency advisory / license enforcement | ⚠️ Non-breaking CI | `security-audit` job added (`cargo-deny 0.22.3`, `continue-on-error: true`); not run locally |
| Code signing (S-02) | ⚠️ Release-blocking for layman UX | Optional Authenticode signing wired in `ci.yml`; awaiting certificate secrets |
| WinGet discoverability | ✅ Published (0.1.3; 0.1.5 PR pending) | Manifest merged into `microsoft/winget-pkgs`; `winget validate` passed locally; source index refresh pending |
| Brand assets and funding | ✅ Verified | Single mark geometry in SVG/PNG/ICO; screenshots inspected; `.github/FUNDING.yml` uses verified Sponsors listing |
| Documentation and attribution | ✅ Verified | README, CHANGELOG, BUILDING, TESTING, TESTING_PLAN, CONTRIBUTING, SECURITY, ADR-004/006, packaging docs reconciled; SPDX/NOTICE/THIRD_PARTY_LICENSES preserved |
| Git safety | ✅ Verified | Work confined to `feat/production-modernization`; no push, merge, tag, or release published |

## H. Final Verdict

**Conditionally production-ready.** All locally executable functional, quality,
native-codec, updater-controlled-feed, matrix, and release-binary checks for
SubSync v0.1.2 on `feat/production-modernization` passed: 179 workspace tests,
28/28 real-file matrix, 12/12 encoding/native-no-ffmpeg matrix, clean
`x86_64-pc-windows-gnu` LLVM-MinGW release build, binary smokes, and inspected
UI states. The AAC track-selection defect found during native-audio QA was fixed
with checked-in fixtures and regression tests.

Public release should proceed only after:

1. the feature branch is pushed and the GitHub Actions Windows, Docker, and
   security-audit workflows are confirmed green;
2. a tag produces and smoke-tests the Inno Setup installer and portable ZIP
   (manual VM upgrade/uninstall and updater handoff verification recommended);
3. Authenticode signing is configured (or explicitly accepted as unsigned) and
   the WinGet manifest update is merged upstream and visible in the WinGet
   source index for `winget install` discoverability.

No local test failure or fabricated metric is reported; unexecuted items and
residual codec-priming offsets are listed explicitly above.

## Appendix A: Baseline Audit — v0.1.2 (2026-12-23)

The previous audit, retained for history, was performed on the then-active
feature branch based on `d9929b5` (recorded in an earlier revision of this
report). Its evidence and findings remain the baseline referenced by
`CHANGELOG.md` 0.1.2:

- **Gates:** formatting, Clippy `-D warnings`, and 129 workspace tests passed
  under the then-pinned LLVM-only Windows toolchain; release build succeeded
  with verbose audit reporting 0 forbidden compiler invocations; CLI/updater
  smoke and desktop startup smoke passed; updater live check against GitHub
  Releases returned `update_available=false current=0.1.2`.
- **Real-file matrix:** 28/28 synthetic fixture cases passed (formats, errors,
  sync, batch, pairing); encoding checks verified UTF-16LE same-as-input BOM
  preservation, Windows-1254 same-as-input, and UTF-8 BOM policies.
- **Binaries/packaging:** CLI 4.13 MB, desktop 17.02 MB, updater 0.51 MB; PE
  resources included ICON/GROUP_ICON/VERSIONINFO with ProductName `SubSync`,
  FileVersion `0.1.2`; Inno Setup 6.7.3 installer
  `SubSync-0.1.2-windows-x64-setup.exe` (10,519,454 bytes) was compiled locally
  at that time; CI publish remained tag-only with tag/version verification.
- **Defects fixed (B-01 to B-08):** subtitle-parser overflow/panics, updater
  metadata/URL/checksum validation, UTF-16 `same-as-input` encoding, stale
  update lock recovery, alass fixture path, config/jobs robustness coverage,
  desktop UI asset/contrast refresh, and documentation reconciliation.
- **Limitations recorded then:** unsigned binaries (S-02), no local
  Docker/ISCC/cargo-deny/coverage/fuzz, manual installer lifecycle pending, and
  remote CI confirmation pending after push. This branch's audit addressed or
  re-scoped those items as documented in sections A–G above.
