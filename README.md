# SubSync (Windows)

Pure-Rust rewrite of [AutoSubSync](https://github.com/denizsafak/AutoSubSync): a native Windows
subtitle synchronization tool with a headless CLI (`subsync-cli.exe`) and a Slint desktop GUI
(`subsync-desktop.exe`). No Python, Qt/PyQt, WebView, or `tokio` runtime is required.

> The original Python sources remain in `main/` as a read-only parity oracle and are not part of
> the Rust build. Windows is the primary target of this branch.

## Download / Run

Release artifacts are produced by `.github/workflows/release-rust.yml` on `v*` tags:

- `SubSync-<tag>-windows-x64-portable.zip` — extract and run `subsync-desktop.exe`
  or `subsync-cli.exe`; includes `LICENSE`, `NOTICE`, and `THIRD_PARTY_LICENSES`.
  Portable settings live in `SubSync_data` next to the executables (the legacy `AutoSubSync_data`
  folder is still recognized).
- `SubSync-<version>-windows-x64-setup.exe` — Inno Setup installer.
- `*.sha256` — SHA-256 checksum files for every artifact.

`ffmpeg`/`ffprobe` are discovered next to the executables (`resources/ffmpeg-bin`) or on `PATH`.
An `alass-cli.exe` binary can be placed next to the executables or on `PATH` to enable the `alass`
engine; the built-in native `ffsubsync` engine needs no external engine binary.

## CLI (`subsync-cli.exe`)

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync audio.mp3 subs.srt
subsync-cli sync video.mkv subs.srt --embedded-subtitles
subsync-cli sync video.mkv subs.srt -t alass
subsync-cli sync video.mkv subs.srt --suffix "_custom"
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli batch --folder .\episodes --recursive --continue-on-error --json
subsync-cli batch --video-dir .\videos --subtitle-dir .\subs -o .\out --json
subsync-cli batch --pair video1.mkv subs1.srt --pair video2.mkv subs2.srt --json
subsync-cli engines --json
subsync-cli config path
subsync-cli config list
subsync-cli config get sync_tool
subsync-cli config set sync_tool alass
subsync-cli config unset custom_suffix
```

| Subcommand | Purpose |
|---|---|
| `sync` | Synchronize one subtitle against a video, audio file, or reference subtitle |
| `shift` | Shift subtitle timestamps by milliseconds |
| `convert` | Convert subtitle formats to SRT |
| `pair` | Pair media and subtitle paths by filename similarity |
| `batch` | Sync many pairs from folders or explicit `--pair` arguments |
| `config` | `path`, `list`, `get`, `set`, `unset` for the persisted JSON config |
| `engines` | Show compiled engines and availability |
| `version` | Print the version |

`batch` supports `--folder`, `--video-dir`+`--subtitle-dir`, repeated `--pair`, `-r/--recursive`,
`-o/--output-dir`, `-t/--tool`, encoding/suffix/prefix flags, `--skip-processed`/`--no-skip-processed`,
`--mark-processed`/`--no-mark-processed`, `--continue-on-error`,
`--embedded-subtitles`/`--no-embedded-subtitles`, and `--json`. It emits one compact JSON object per
pair and a final `{"summary": ...}` line.

**Exit codes:** `0` success, `1` sync failed, `2` usage/config error, `130` interrupted (Ctrl+C).

**JSON schema:** `{"ok", "input", "reference", "output", "tool", "message", "elapsed_ms",
"needs_review", ...}`.

Default config keys match the legacy defaults (`sync_tool = "ffsubsync"`,
`automatic_save_location = "save_next_to_input_subtitle"`,
`output_subtitle_encoding = "utf_8_sig"`, `add_tool_prefix = false`, `custom_suffix = ""`,
`skip_previously_processed_videos = true`, ...).

## Desktop GUI

`apps/desktop` hosts the Slint GUI (default `femtovg` renderer with software fallback). See
`apps/desktop/ui/main.slint` for the current UI and `BUILDING.md` for local build instructions.

![SubSync desktop GUI (dark theme)](images/desktop-main.png)

UI design conventions live in `docs/desktop/ui-design-principles.md`.

## Workspace

```text
apps/cli                  Headless CLI (clap, JSON output)
apps/desktop              Slint native desktop GUI
crates/core               Domain types, errors, pairing, legacy-compatible partial hash
crates/subtitle           Encoding detection/conversion, shifting, format conversion
crates/config             JSON config, legacy-compatible keys, processed-items store
crates/platform           Config dirs, atomic writes, tool discovery, portable data dir
crates/media              ffprobe inspection and ffmpeg extraction helpers
crates/engines            SyncEngine trait, selector, alass adapter, native ffsubsync engine
crates/synchronization    Orchestration, reference preparation, matrix/embedded extraction
crates/jobs               Output-path, backup, sync/shift/convert job execution
```

Architecture decisions are recorded in `docs/decisions/ADR-001` through `ADR-006`.

## Building and Testing

See [BUILDING.md](BUILDING.md) and [TESTING.md](TESTING.md). Quality gates:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

## Licensing

SubSync is licensed under `GPL-3.0-or-later`. Upstream attribution is preserved in `NOTICE`;
generated Rust dependency licenses are written to `THIRD_PARTY_LICENSES` by CI. New source files
must carry an SPDX header; files under `crates/engines/*` also require a `Provenance:` line.
