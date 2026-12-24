<!-- SPDX-License-Identifier: GPL-3.0-or-later -->

# QA Report — SubSync v0.1.2

**Audit date:** 2026-12-23  
**Repository:** `C:\Users\Ahmed Mekawi\Documents\AutoSubSyncRust`  
**Branch:** `feat/rust-architecture-and-gui-modernization` (based on `d9929b5`)  
**Scope:** Rust workspace, Windows `llvm-mingw` build, CLI, Slint desktop app, updater, installer script, docs, and CI workflows.

> **Post-audit update note:** The baseline audit below recorded **129 tests**
> on `v0.1.2` (2026-12-23). After merging the CLI-first features (`repair`,
> `retime`, `normalize`, `extract`, `watch`, image-subtitle detection) and
> desktop UI wiring, the full workspace suite passes **167 tests** (0 failed)
> under `x86_64-pc-windows-gnullvm`: `subsync-cli` 29 (2 unit + 27 integration),
> `subsync-config` 11, `subsync-core` 8, `subsync-desktop` 16, `subsync-engines`
> 21, `subsync-jobs` 15, `subsync-media` 6, `subsync-platform` 4,
> `subsync-subtitle` 40, `subsync-synchronization` 9, `subsync-updater` 8.
> Release binaries and the Inno Setup 6.7.3 installer
> (`SubSync-0.1.2-windows-x64-setup.exe`, 10,519,454 bytes) compiled cleanly
> locally with `ISCC.exe` after adding `CloseApplicationsFilter` for the
> updater handoff. Optional Authenticode signing and a non-breaking
> `cargo-deny` CI job are now wired in `ci.yml`.

## A. Executive Summary

SubSync v0.1.2 passed all locally executable release gates: formatting,
Clippy with warnings denied, the full workspace test suite (129 tests), a
release build for the three Windows binaries, smoke tests, and a 28-case
real-file matrix run against the release CLI using generated synthetic
fixtures. The desktop binary embedded the icon and version metadata
(`ProductName=SubSync`, `FileVersion=0.1.2`) and remained running during a
startup smoke check. The updater's live metadata check completed successfully
against GitHub Releases.

Four verified defects were fixed during the audit: subtitle-parser panics and
integer overflow on crafted timestamps, insufficient updater metadata/URL/
checksum validation, UTF-16 being silently converted to UTF-8 when
`same-as-input` output encoding was selected, and a stale update lock that
could permanently block future updates after a crash.

Remaining limitations are environment and process related rather than failed
local tests:

- Docker, Inno Setup (`iscc`), `cargo-audit`, `cargo-deny`, `cargo-llvm-cov`,
  and `cargo-fuzz` are not installed on this machine, so container builds,
  installer compilation, interactive install/upgrade/uninstall, dependency
  advisory scans, coverage, and fuzzing were **not** executed locally.
- Release binaries are not Authenticode-signed; checksums cover transport
  integrity but are hosted on the same release origin.
- The desktop GUI was smoke-tested (launch and visual inspection of the
  rendered Sync page) but not driven by automated UI interaction tests.
- GitHub Actions Windows and Docker workflows must be confirmed green after the
  audit changes are pushed.

## B. Test Execution Results

### Environment

| Item | Value |
| --- | --- |
| Host | Windows x64 |
| Rust | `rustc 1.100.1 (20ddd017e 2026-11-25)` |
| Cargo | `cargo 1.100.1 (3acc79c0f 2026-11-05)` |
| Toolchain | `stable-x86_64-pc-windows-gnullvm` |
| Target | `x86_64-pc-windows-gnullvm` |
| C/C++ compiler | llvm-mingw `20261215` (`clang 23.1.8`, UCRT) |
| Linker | `ld.lld` 23.1.8 from the pinned llvm-mingw directory |
| ffmpeg / ffprobe | ffmpeg 8.1.1-full_build (on `PATH`) |
| alass | bundled `resources\alass-bin\alass-cli.exe` |
| Isolated environment | WinLibs/GCC entries removed from `PATH`; `CC/CXX/AR_*` set to llvm-mingw tools; `CARGO_TARGET_DIR` unset |

### Quality gates

| Gate | Command (isolated env, target `x86_64-pc-windows-gnullvm`) | Result |
| --- | --- | --- |
| Formatting | `cargo fmt --all -- --check` | Exit `0` |
| Lint | `cargo clippy --workspace --all-targets --locked -- -D warnings` | Exit `0` |
| Tests | `cargo test --workspace --locked` | Exit `0`; 129 passed, 0 failed, 0 ignored |
| Release build | `cargo build --release --locked -p subsync-cli -p subsync-desktop -p subsync-updater` | Exit `0` |
| Verbose toolchain audit | `cargo build --release --verbose --locked ...` (forbidden regex below) | Exit `0`; **0 forbidden matches**; clang/LLD resolved from `llvm-mingw-20261215` |
| Whitespace check | `git diff --check` | Clean (only Git LF→CRLF notices) |
| Updater live check | `subsync-updater.exe check --current-version 0.1.2` | Exit `0`; `update_available=false current=0.1.2` |
| Updater version | `subsync-updater.exe --version` | `0.1.2`, exit `0` |
| CLI version/engines | `subsync-cli.exe --version`, `subsync-cli.exe engines --json` | `subsync-cli 0.1.2`; exit `0`; JSON reports `alass` and `ffsubsync` available |
| Desktop startup smoke | Launched release exe, waited 5 s, terminated | Process stayed alive; no early exit. Screenshot inspected (dark Sync page, visible output summary, button hierarchy) |

Forbidden compiler/linker regex checked against `build-verbose.log`:

```regex
(?i)(^|[\\/ ])(gcc|g\+\+|cl|link)(\.exe)?([ \"\\/]|$)
```

Incremental gate timings on this machine: Clippy 6.7 s, tests 11.8 s, release
build 103.9 s. A fresh release build with verbose output earlier in the audit
completed in 237.3 s with 0 forbidden toolchain invocations.

### Test suite breakdown

| Target | Tests passed |
| --- | ---: |
| `subsync-cli` integration (`tests/cli.rs`) | 16 |
| `subsync-config` unit | 8 |
| `subsync-desktop` unit (`main.rs`) | 7 |
| `subsync-engines` unit | 21 |
| `subsync-jobs` unit | 15 |
| `subsync-media` unit | 4 |
| `subsync-platform` unit | 4 |
| `subsync-subtitle` unit | 26 |
| `subsync-synchronization` unit | 9 |
| `subsync-updater` library unit | 8 |
| Binary/doc targets | 0 (11 empty test binaries, 0 doc tests) |
| **Total** | **129 passed, 0 failed** |

Covered areas include property tests for arbitrary subtitle text, malformed
timestamps and overflows in SRT/VTT/ASS/MicroDVD/SBV/STL/SMI/TTML parsing,
UTF-16/UTF-8/Windows-1254 encoding and BOM policies, corrupt/duplicate config
handling, CLI exit codes and JSON schema, updater URL/checksum/lock validation,
and job conversion/shift behavior.

### Real-file matrix (release CLI, synthetic isolated fixtures)

Executed by a disposable PowerShell harness under
`%LOCALAPPDATA%\Temp\opencode\subsync-qa-20261223-172737`; no repository files
were modified. All 28 checks passed. Test paths included spaces, Turkish
characters, and CJK text (`Türkçe 字幕 files`).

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
| Convert | MicroDVD | SRT created; 25 fps frame 63 quantizes to `00:00:02,520` and text verified (expected frame rounding, not drift) |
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
| Error | Corrupt config JSON | `config list` exit `2` with error; `config set` exit `0` and rewrote valid JSON |
| Error | Output collision | Existing output backed up to `backup_collision.srt`; new output written |
| Sync | Subtitle reference, native `ffsubsync` | Exit `0`, `Native FFT sync offset +500 ms (conf 6.83)`, output cues shifted correctly |
| Sync | Subtitle reference, bundled `alass` | Exit `0`, `Synchronized with alass`, output exists |
| Sync | Audio reference (synthetic 16 kHz WAV tone bursts via ffmpeg + energy VAD) | Exit `0`, `Native FFT sync offset +1000 ms (conf 14.63)`, output cues aligned to bursts |
| Batch | Two explicit `--pair` entries, JSONL | Exit `0`, summary `total=2 ok=2 failed=0` |
| Pair | Explicit media/subtitle pairing | Exit `0`, 1 pair matched |

### Encoding and BOM checks

| Case | Observed result |
| --- | --- |
| UTF-16LE input, `--output-encoding same-as-input` | Output begins `FF FE`, 110 bytes; shifted timestamp and `Merhaba dünya — 字幕` decode correctly as UTF-16LE |
| Windows-1254 input, `--output-encoding same-as-input` | Output is 42 bytes; `Türkçe` and shifted timestamp decode correctly as CP1254 |
| UTF-8 with BOM input, `--output-encoding utf8` | Output has no BOM and preserves `Café` |
| UTF-8 with BOM input, `--output-encoding utf8-bom` | Output starts with `EF BB BF` |

### Binary, resource, and packaging evidence

| Check | Result |
| --- | --- |
| Release sizes | `subsync-cli.exe` 4.13 MB; `subsync-desktop.exe` 17.02 MB; `subsync-updater.exe` 0.51 MB |
| Desktop PE resources | `llvm-readobj --coff-resources`: 9 resources, including `ICON`, `GROUP_ICON`, and `VERSIONINFO` |
| Desktop version metadata | `ProductName=SubSync`, `FileDescription=SubSync Desktop`, `FileVersion=0.1.2`, `ProductVersion=0.1.2`, `CompanyName=SubSync Contributors`, `OriginalFilename=subsync-desktop.exe` |
| CDN/install metadata | `packaging/windows/installer/subsync.iss` references the checked-in `.ico`, default version `0.1.2`, and `UninstallDisplayIcon`; syntax/compilation not run locally (no ISCC) |
| Workflow policy review | `ci.yml` publishes only for `refs/tags/v*`, verifies tag == `Cargo.toml`, names permissions per job (`contents: read` default, `contents: write` only for publish), and checks toolchain paths/forbidden compiler regex. `docker.yml` builds both images and probes noVNC. Runtime CI results pending after push |

### Tools unavailable locally

| Tool | Status | Impact |
| --- | --- | --- |
| `docker` | Not found | Dockerfiles/Compose/noVNC not built locally; relied on `docker.yml` CI |
| `iscc` (Inno Setup) | Not found | Installer not compiled; install/upgrade/uninstall not exercised locally |
| `cargo-audit` | Not found | No local advisory database scan |
| `cargo-deny` | Not found | `deny.toml` not executed locally or in CI (SECURITY.md corrected to state this) |
| `cargo-llvm-cov` | Not found | No line/branch coverage reported |
| `cargo-fuzz` | Not found | No coverage-guided fuzzing; property tests only |
| `cargo tree --locked -d` | Available | Exit `0`; 706 lines of duplicate transitive crate versions in the Slint/clap ecosystem; informational, not a vulnerability scan |

## C. Performance Report

Measured with the release CLI on the audit host, using generated fixtures.
Wall time includes process startup, argument parsing, file I/O, and JSON
output; internal time is the CLI's reported `elapsed_ms` for the job.

| Operation | Input | Run | Wall time (ms) | Internal elapsed (ms) | Verification |
| --- | --- | ---: | ---: | ---: | --- |
| Shift 5000-cue SRT by +500 ms | 247,786 bytes | 1 | 33.9 | 11 | 5000 cues; 247,786-byte output |
| | | 2 | 30.4 | 13 | 5000 cues |
| | | 3 | 28.2 | 12 | 5000 cues |
| Convert 1-cue ASS to SRT | 71 bytes | 1 | 20.7 | 1 | SRT timestamp/text verified |
| `engines --json` | n/a | 1 | 19.0 | n/a | JSON lists `alass`/`ffsubsync` available |
| Sync subtitle vs subtitle (native FFT) | 3 cues each | 1 (cold) | 95.2 | 3 | Offset `+500 ms` |
| | | 2 | 22.5 | 2 | Offset `+500 ms` |
| | | 3 | 24.0 | 2 | Offset `+500 ms` |
| Sync subtitle vs synthetic audio (ffmpeg + VAD) | 14 s mono 16 kHz WAV, 5 cues | 1 | 184.3 | 76 | Offset `+1000 ms`, output aligned |
| | | 2 | 184.5 | 77 | Output aligned |
| | | 3 | 179.0 | 72 | Output aligned |
| Desktop/CLI/updater binary sizes | Release build | — | — | — | 17.02 / 4.13 / 0.51 MB |

These are single-machine synthetic measurements, not statistically rigorous
benchmarks. No long-duration real movie audio, multi-megabyte 5000-cue files
with per-cue binary search across hours, or 4K media decoding were profiled.
The 5000-cue shift scales linearly and completed in ~30 ms wall time; audio
sync is dominated by ffmpeg decoding and stayed under 200 ms for a 14 s clip.
No memory high-water mark was captured.

## D. Security Findings by Severity

| ID | Severity | Finding | Status / Recommendation |
| --- | --- | --- | --- |
| S-01 | **High** | None identified within audited local scope. | — |
| S-02 | **Medium (release-blocking for layman UX)** | Windows executables and installer are unsigned. SmartScreen warns nontechnical users; checksums are published on the same GitHub release origin, so a compromised release account could replace both installer and checksum. | Open; release-blocking for layman UX. Mitigation path wired: (1) optional Authenticode signing in `ci.yml` via `WINDOWS_SIGN_PFX_BASE64` + `WINDOWS_SIGN_PFX_PASSWORD` (signs `subsync-*.exe` and `setup.exe` with RFC 3161 timestamping before checksums/WinGet), (2) submit `OsirisLord.SubSync` to `microsoft/winget-pkgs`, (3) keep SHA-256 verification documented. See `SECURITY.md` and `BUILDING.md`. |
| S-03 | **Medium** | Previously no dependency advisory or license-policy gate ran in CI. | Mitigated: non-breaking `security-audit` job added to `ci.yml` running `cargo-deny` `0.22.3` (`check licenses` against `deny.toml` and `check advisories`). Review advisories before promoting to required. |
| S-04 | **Medium** (fixed) | Parser arithmetic used unchecked multiplications/additions or unchecked casts/conversions on crafted subtitle timestamps, allowing panic/DoS on untrusted subtitle files. | Fixed with checked/saturating arithmetic and stricter parsing; covered by unit and property tests and malformed-file QA cases. |
| S-05 | **Low** (fixed) | Updater accepted broader release metadata/URLs/checksum formats than intended (e.g., prerelease/non-semver tags, non-official hosts/schemes, ambiguous checksum files, unsafe asset names). | Fixed with allow-listed official HTTPS GitHub asset URLs, strict stable `vMAJOR.MINOR.PATCH` validation, exact filename checksum parsing, duplicate/conflicting entry rejection, bounded downloads, and 8 updater tests. |
| S-06 | **Low** (fixed) | Updater lock used `create_new` without stale recovery; a crash could leave `.subsync-update.lock` forever and block all future updates (availability issue). | Fixed: locks older than 24 hours are recovered; a test backdates a stale lock and verifies reacquisition. Residual risk: up to 24 h wait after a crash. |
| S-07 | **Low** (verified) | Child processes (`ffmpeg`, `ffprobe`, `alass`, installer) are spawned with argv arrays, not shell interpolation, and Windows children use `CREATE_NO_WINDOW`. External executables on `PATH` remain a general binary-planting risk. | Accepted; keep PATH resolution for ffmpeg documented. Consider verifying signatures/known paths where practical. |
| S-08 | **Low** | Update/installer integrity relies on `curl.exe` TLS plus SHA-256 verification; checksum does not provide authenticity if both files are replaced on origin. | Residual of S-02; signing is the mitigation. |
| S-09 | **Informational** | `cargo tree -d` shows duplicate transitive crate versions (Slint/clap ecosystem); no advisory scan was available to correlate CVEs. | Track via `cargo-deny` advisories/duplicates policy; cleanup of duplicates is optional and may require upstream Slint/embedding updates. |
| S-10 | **Informational** | `THIRD_PARTY_LICENSES` and `NOTICE` attribution preserved; new UI assets include SPDX headers where text-based; `winresource` is declared in `Cargo.lock` and covered by CI license regeneration. | Keep `cargo-about` generation in release workflow and review additions. |

## E. Bug Report

### Defects found and fixed during this audit

| ID | Severity | Area | Description | Verification |
| --- | --- | --- | --- | --- |
| B-01 | Medium | Subtitle parsers (`shift.rs`, `convert.rs`) | Crafted or malformed timestamps/frame rates could overflow, panic, or produce nonsensical durations in SRT/VTT/ASS/MicroDVD/SBV/STL/SMI/TTML. | Checked/saturating arithmetic; invalid inputs rejected or skipped; property and malformed-input tests pass; corrupt TTML/binary SMI QA cases return clean exit `1` with JSON `ok=false`; truncated UTF-16 returns structured JSON without panic. |
| B-02 | Medium | Updater | Release validation and download checks were too permissive: needed strict stable tag/draft/prerelease checks, same-origin HTTPS asset allow-list, exact checksum filename matching, malformed/conflicting checksum rejection, temp cleanup on failure, redirect/scheme enforcement, and concurrency lock. | 8 updater unit tests covering URL allow-list/bypass, rejected metadata, checksum mismatch/missing/conflicting/malformed, bad asset cleanup, and lock concurrency all pass. Live `check` against GitHub Releases succeeded. |
| B-03 | Medium | Output encoding | `same-as-input` output for UTF-16LE/BE silently wrote UTF-8 because `encoding_rs` cannot encode UTF-16; data-encoding contract broken. | Fixed by explicit UTF-16LE/BE BOM + UTF-16 encoding path in `encode_text`; unit test `same_as_input_preserves_utf16_endianness_and_bom` passes; release CLI produced `FF FE` BOM and correct UTF-16 content (110 bytes). |
| B-04 | Low | Updater lock | A crash or power loss after lock creation left a permanent lock, blocking future updates forever. | Fixed with 24-hour stale-lock recovery; `stale_update_lock_is_recovered` test passes; fresh locks still reject concurrent updater. |
| B-05 | Low | CLI tests | Bundled-alass fixture check looked for the wrong path, causing a false unavailable/ignored path in CLI integration tests. | Updated helper to `resources/alass-bin/alass-cli.exe` (or `alass-linux64`); all 16 CLI integration tests pass. |
| B-06 | Low | Config / job robustness tests | Corrupt config JSON, wrong-typed values, duplicate/malformed NDJSON history lines, read-only output, and collision backup lacked regression coverage; config recovery semantics needed confirmation. | Added config/jobs tests; QA matrix confirms `config list` exit `2` on corrupt JSON, `config set` rewrites valid JSON, read-only destination stays unchanged, and collision creates `backup_collision.srt`. |
| B-07 | Low | Desktop UI/UX | Earlier UI had stale assets/broken logo path, lower-contrast controls, redundant sidebar version, and less discoverable settings/Shift controls. | Refreshed Slint theme/tokens, button hierarchy, navigation icons, visible output summary, Shift seconds+nudge, advanced-settings disclosure, and README logo path; release GUI smoke screenshot inspected. No automated click-through UI test exists. |
| B-08 | Low | Documentation | `SECURITY.md` overstated CI dependency auditing; README used broken logo path and lacked updater/uninstall/shortcuts/release guidance. | `SECURITY.md` corrected; README rewritten with install, update, uninstall, shortcuts/taskbar limitation, Docker, development, CI/CD, release, troubleshooting, and required Support section; CHANGELOG rewritten with New/Improved/Fixed/Changed/Removed. |

### Known issues and limitations (not failures observed in tests)

| ID | Severity | Description | Mitigation / next step |
| --- | --- | --- | --- |
| L-01 | Medium | Installer compilation and interactive install → upgrade → uninstall were not executed locally (no Inno Setup). Upgrade-in-place duplicate-shortcut behavior and uninstall via Windows Settings are implemented in the `.iss` script but unverified at runtime. | Rely on tagged CI packaging for compile validation; perform a manual Windows VM lifecycle test before publicizing the release. |
| L-02 | Medium | Docker images and noVNC runtime were not run locally (Docker absent, not installed per constraints). | `docker.yml` validates both builds, CLI smoke, and noVNC probe in CI; monitor the run after push. |
| L-03 | Low | GUI file pickers, sync progress, cancellation, settings persistence, update handoff, and log controls lack automated UI interaction coverage. | Add Windows GUI automation/smoke tests in CI; perform manual exploratory test of each tab. |
| L-04 | Low | Latest release (v0.1.1) predates this audit; a live end-to-end download + checksum + installer replacement could not be exercised because no newer release exists yet. | After publishing v0.1.2, test an upgrade from 0.1.1 using a signed-off updater dry run on a disposable VM. |
| L-05 | Low | On the 1536×864 test display the launched window reached the screen bottom (lower sidebar row partially clipped in the screenshot). Preferred height is 640 px with min-height 540 px; layout responsiveness at small/scaled displays was not tested across resolutions. | Validate at 100%/125%/150% scaling and small laptop resolutions; ensure outer layout scrolls or fits work area. |
| L-06 | Low | No Authenticode signing, no cargo-deny/audit run, no coverage/fuzz data. | Add signing, dependency audit CI, coverage reporting, and fuzz targets for subtitle parsers as follow-up hardening. |

## F. Optimization Recommendations

1. **Restore dependency auditing in CI:** add a least-privilege job running
   `cargo audit` and `cargo deny check advisories bans licenses sources` using
   the existing `deny.toml`, and pin the tool version.
2. **Code signing:** sign `subsync-desktop.exe`, `subsync-cli.exe`,
   `subsync-updater.exe`, and the installer, or verify a detached signature
   with an embedded public key in the updater; this closes the medium finding
   S-02/S-08.
3. **Installer/update lifecycle test:** add a disposable Windows VM or
   Windows Sandbox job that installs the previous release, upgrades through the
   updater to the new installer, verifies shortcuts/uninstall entry, runs
   uninstall, and checks user config preservation.
4. **Updater end-to-end test without live releases:** inject a test-only base
   URL or local HTTPS fixture (feature-gated, never exposed in release builds)
   to exercise metadata parsing, checksum rejection, and download cleanup
   through the actual `curl.exe` path.
5. **GUI automation and multi-resolution snapshots:** capture key pages at
   1366×768, 1536×864, and 1920×1080 with 100%/125%/150% scaling; automate
   tab switching, Shift nudge/seconds validation, and settings persistence.
6. **Fuzzing and coverage:** add `cargo-fuzz` targets for `parse_cues`/format
   conversion and `parse_hms_ms`, and run `cargo llvm-cov` in CI to establish a
   baseline.
7. **Binary size and duplicates:** review the 706-line duplicate transitive
   dependency tree; check Slint renderer/features and profile release build
   flags (`lto = "thin"`, `codegen-units = 1`, `strip`) to reduce the 17 MB
   desktop and 4 MB CLI binaries without hurting startup.
8. **Updater lock UX:** expose the stale-lock threshold or let the updater
   report the lock timestamp/PID to help diagnose updates blocked for up to
   24 hours after an abrupt interruption.
9. **Performance benchmarking harness:** keep the synthetic QA script as a
   documented tool and add longer real-media fixtures and memory measurements to
   track regressions.

## G. Production Readiness Checklist

| Area | Status | Evidence / note |
| --- | --- | --- |
| Workspace formatting and lints | ✅ Verified | `cargo fmt --check` exit 0; Clippy `-D warnings` exit 0 |
| Unit/property/CLI integration tests | ✅ Verified | 129 passed, 0 failed on isolated llvm-mingw target |
| Release build on official llvm-mingw | ✅ Verified | Release build exit 0; verbose audit 0 forbidden tools; clang/LLD pinned |
| CLI smoke (`--version`, `engines --json`) | ✅ Verified | Exit 0; both engines reported available |
| Updater smoke and live metadata check | ✅ Verified | `--version` 0.1.2; live check exit 0; checksum/URL/lock tests pass |
| Desktop launch and embedded icon/metadata | ✅ Verified | Process alive 5 s; PE resources include ICON/GROUP_ICON/VERSIONINFO; version 0.1.2 |
| Real-file format and encoding matrix | ✅ Verified | 28/28 synthetic fixture cases; UTF-16/CP1254/UTF-8 BOM verified |
| Corrupt/truncated/read-only/collision/Unicode paths | ✅ Verified | Clean exit codes, no panic, destination preserved, backups created |
| Desktop GUI interaction | ⚠️ Partial | Visual startup smoke only; no automated interaction |
| Inno Setup compile and install/upgrade/uninstall | ⚠️ Pending CI/runtime test | No local ISCC; CI packaging on tag + manual VM test needed |
| Docker images and noVNC | ⚠️ Pending CI | Docker unavailable locally; `docker.yml` will validate after push |
| Dependency advisory / license enforcement | ⚠️ Non-breaking CI | `security-audit` job added to `ci.yml` (`cargo-deny` 0.22.3, `continue-on-error: true`) |
| Code signing (S-02) | ⚠️ Release-blocking for layman UX | Optional Authenticode signing wired in `ci.yml`; awaiting signing certificate secrets |
| WinGet discoverability | ⚠️ Limitation | Manifests generated as release assets; not submitted to winget-pkgs |
| Documentation and attribution | ✅ Verified | README, CHANGELOG, SECURITY, SPDX headers, NOTICE/THIRD_PARTY_LICENSES preserved |
| Git safety | ✅ Verified | Remote is `OsirisLord/SubSync`; work confined to active repo on feature branch; no force-push |

## H. Final Verdict

**Conditionally production-ready.** All locally executable functional,
quality, packaging-input, and security-hardening checks for SubSync v0.1.2
passed (129 tests, 28/28 real-file matrix, clean llvm-mingw release build,
desktop/CLI/updater smoke, live updater metadata check). The four verified
defects found during auditing are fixed with regression coverage.

Public release should proceed only after the pushed branch passes the GitHub
Actions Windows and Docker workflows and the generated v0.1.2 installer
artifact is compiled successfully; installer install/upgrade/uninstall and the
live auto-update handoff should be exercised on a disposable Windows machine,
and code signing plus CI dependency auditing are recommended before broad
distribution. No local test failure or fabricated metric is being reported;
unexecuted items are explicitly listed above as limitations.
