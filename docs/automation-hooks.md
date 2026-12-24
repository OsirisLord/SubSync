# SubSync CLI Automation & Post-Processing Hooks

`subsync-cli` is designed for headless media automation pipelines. All commands accept `--json` (global flag) for structured JSON or newline-delimited JSON (NDJSON) output and share the same exit-code contract, backup rules, and engine stack as the desktop app.

> **Prerequisite:** Video/audio synchronization and embedded subtitle extraction require `ffmpeg` and `ffprobe` on `PATH`. The bundled `alass` binary works out of the box when kept at `resources/alass-bin/` next to `subsync-cli`.

## Exit codes

| Code | Meaning | Typical action in hooks |
| --- | --- | --- |
| `0` | Success (all requested items succeeded or were skipped) | Continue pipeline normally |
| `1` | Runtime failure (sync/repair/retime/extract error, or aborted batch) | Log failure and alert; do not delete source subtitles |
| `2` | Usage or configuration error (bad flags, missing folder, invalid config JSON, `--interval-secs 0`) | Fix script invocation or config file |
| `130` | Interrupted by `SIGINT` / `Ctrl-C` | Normal shutdown for `watch` daemons |

When `--json` is enabled, stdout contains only valid JSON (one object per line for `batch` and `watch`). Diagnostic warnings go to stderr.

## Safe backup defaults and generated filenames

By default, `subsync-cli` never destroys your original subtitle file:

- Default save mode (`save_next_to_input_subtitle`) writes a sibling copy using non-colliding names (`pick_unique_path`).
- `overwrite_input_subtitle` automatically copies the original file to `backup_<stem>.<ext>` (or `backup_<stem>_2.<ext>`) **before** overwriting.
- Helper commands write non-destructive suffixed copies unless `-o/--output` is specified:
  - `repair` -> `<stem>_repaired.<ext>` (or `.srt` when input format cannot be preserved)
  - `retime` -> `<stem>_retimed.<ext>`
  - `normalize` -> `<stem>_utf8.<ext>`
  - `watch` -> `<stem>.synced.<ext>` (when `custom_suffix` is empty and save mode is not `overwrite_input_subtitle`)
- `batch` and `watch` skip already-processed video fingerprints recorded in `processed_items.ndjson` (stored next to your config file).
- `watch` automatically ignores `*.synced.*`, `*_synced.*`, `*_repaired.*`, `*_retimed.*`, `*_utf8.*`, `backup_*`, and image-based subtitles (`.sup`, `.idx`, VobSub `.sub`+`.idx`) so it never loops endlessly on its own outputs.

Use `--save-mode overwrite_input_subtitle` only when you want media players to pick up the synced track automatically—`subsync-cli` still creates `backup_<stem>.<ext>` first.

## Quick command reference

```text
subsync-cli sync <ref> <sub> [--engine alass|ffsubsync] [--save-mode ...] [--json]
subsync-cli batch --pair <ref> <sub> [--pair ...] [--repair] [--strip-hi] [--skip-processed] [--json]
subsync-cli batch --folder <dir> [--recursive] [--repair] [--strip-hi] [--continue-on-error] [--json]
subsync-cli watch <dir> [--recursive] [--interval-secs 5] [--max-cycles N] [--repair] [--strip-hi] [--continue-on-error] [--json]
subsync-cli repair <sub> [--strip-hi] [--min-duration-ms 700] [--min-gap-ms 80] [--max-cps 21] [--json]
subsync-cli retime <sub> (--factor F | --from-fps A --to-fps B) [--json]
subsync-cli normalize <sub> [--encoding ENC] [--lang LANG] [--bom] [--json]
subsync-cli extract <video> (--list | --stream N | --lang TAG) [-o OUT] [--json]
```

## Sonarr / Radarr post-processing hooks

Configure the script under **Settings -> Connect -> Custom Script** and enable **On Import** and **On Upgrade**. Always return exit code `0` for `Test` events so Sonarr/Radarr can save the connection.

### Windows (PowerShell)

Save as `C:\Scripts\subsync-arr-hook.ps1` and invoke via `pwsh.exe` or `powershell.exe -NoProfile -ExecutionPolicy Bypass -File C:\Scripts\subsync-arr-hook.ps1`:

```powershell
#Requires -Version 5.1
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$SubSync = 'C:\Program Files\SubSync\subsync-cli.exe'
$LogFile = 'C:\Scripts\subsync-arr-hook.log'

$eventType = if ($env:sonarr_eventtype) { $env:sonarr_eventtype } else { $env:radarr_eventtype }
if ($eventType -eq 'Test') {
    Write-Output 'SubSync hook test OK'
    exit 0
}

$videoPath = if ($env:sonarr_episodefile_path) { $env:sonarr_episodefile_path } else { $env:radarr_moviefile_path }
if (-not $videoPath -or -not (Test-Path -LiteralPath $videoPath)) {
    Add-Content -Path $LogFile -Value "$(Get-Date -Format o) skip: no video path for event=$eventType"
    exit 0
}

$dir = Split-Path -Parent $videoPath
$stem = [IO.Path]::GetFileNameWithoutExtension($videoPath)

# Find matching sidecar text subtitles, ignoring SubSync-generated outputs.
$subs = Get-ChildItem -LiteralPath $dir -File | Where-Object {
    $_.Extension -match '^\.(srt|vtt|ass|ssa|sub)$' -and
    $_.BaseName.StartsWith($stem, [StringComparison]::OrdinalIgnoreCase) -and
    $_.Name -notmatch '(\.synced\.|_synced|_repaired|_retimed|_utf8|^backup_)'
}

if (-not $subs) {
    Add-Content -Path $LogFile -Value "$(Get-Date -Format o) skip: no sidecar subtitles for $videoPath"
    exit 0
}

$pairArgs = @('batch', '--skip-processed', '--repair', '--continue-on-error', '--json')
foreach ($sub in $subs) {
    $pairArgs += @('--pair', $videoPath, $sub.FullName)
}

$output = & $SubSync @pairArgs
$code = $LASTEXITCODE
foreach ($line in $output) {
    Add-Content -Path $LogFile -Value "$(Get-Date -Format o) $line"
}

switch ($code) {
    0 { exit 0 }
    1 {
        Add-Content -Path $LogFile -Value "$(Get-Date -Format o) WARN: sync reported failures for $videoPath"
        exit 1
    }
    2 {
        Add-Content -Path $LogFile -Value "$(Get-Date -Format o) ERROR: usage/config error (exit 2)"
        exit 2
    }
    130 { exit 130 }
    default { exit $code }
}
```

### Linux / Docker (Bash)

Save as `/config/scripts/subsync-arr-hook.sh` and run `chmod +x /config/scripts/subsync-arr-hook.sh`:

```bash
#!/usr/bin/env bash
set -euo pipefail

SUBSYNC="${SUBSYNC_BIN:-subsync-cli}"
LOG_FILE="${SUBSYNC_LOG:-/config/logs/subsync-hook.log}"
EVENT_TYPE="${sonarr_eventtype:-${radarr_eventtype:-}}"

if [[ "$EVENT_TYPE" == "Test" ]]; then
  echo "SubSync hook test OK"
  exit 0
fi

VIDEO_PATH="${sonarr_episodefile_path:-${radarr_moviefile_path:-}}"
if [[ -z "$VIDEO_PATH" || ! -f "$VIDEO_PATH" ]]; then
  printf '%s skip: missing video path (event=%s)\n' "$(date -Iseconds)" "$EVENT_TYPE" >> "$LOG_FILE"
  exit 0
fi

DIR="$(dirname "$VIDEO_PATH")"
BASE="$(basename "$VIDEO_PATH")"
STEM="${BASE%.*}"

PAIR_ARGS=()
shopt -s nullglob nocaseglob
for sub in "$DIR/${STEM}"*.{srt,vtt,ass,ssa}; do
  name="$(basename "$sub")"
  if [[ "$name" =~ (\.synced\.|_synced|_repaired|_retimed|_utf8|^backup_) ]]; then
    continue
  fi
  PAIR_ARGS+=(--pair "$VIDEO_PATH" "$sub")
done
shopt -u nullglob nocaseglob

if (( ${#PAIR_ARGS[@]} == 0 )); then
  printf '%s skip: no sidecar subtitles for %s\n' "$(date -Iseconds)" "$VIDEO_PATH" >> "$LOG_FILE"
  exit 0
fi

set +e
"$SUBSYNC" batch "${PAIR_ARGS[@]}" --skip-processed --repair --continue-on-error --json >> "$LOG_FILE"
RC=$?
set -e

if [[ $RC -eq 130 ]]; then
  exit 130
fi
exit "$RC"
```

## Jellyfin / Plex library automation

### Option 1: Continuous folder watch (`subsync-cli watch`)

Run `watch` against a media drop folder or library directory. It scans recursively on an interval, pairs new media + subtitle files, skips generated outputs and already-processed media fingerprints, and exits cleanly with code `130` on `Ctrl-C`.

```powershell
# PowerShell (interactive or service wrapper like NSSM)
subsync-cli watch "D:\Media\TV" `
  --recursive `
  --interval-secs 15 `
  --repair `
  --strip-hi `
  --continue-on-error `
  --json | ForEach-Object {
    Add-Content -Path "C:\Logs\subsync-watch.ndjson" -Value $_
  }
```

```bash
# Linux / Docker / systemd
subsync-cli watch /media/tv \
  --recursive \
  --interval-secs 15 \
  --repair \
  --strip-hi \
  --continue-on-error \
  --json >> /var/log/subsync-watch.ndjson
```

If you want Jellyfin or Plex to replace the existing sidecar filename automatically (still keeping `backup_<stem>.<ext>` next to it), pass `--save-mode overwrite_input_subtitle`:

```bash
subsync-cli watch /media/movies --recursive --save-mode overwrite_input_subtitle --repair --json
```

For deterministic one-shot smoke tests in CI or scripts, use `--max-cycles 1`:

```bash
subsync-cli watch /media/incoming --max-cycles 1 --interval-secs 1 --json
```

### Option 2: Scheduled batch scan (Task Scheduler / cron)

Prefer `batch` when you only want to scan libraries during off-peak hours instead of keeping a background process running.

**Windows Task Scheduler action:**

```text
Program:   C:\Program Files\SubSync\subsync-cli.exe
Arguments: batch --folder "D:\Media" --recursive --skip-processed --repair --continue-on-error --json
```

**Linux cron (daily at 03:30):**

```cron
30 3 * * * /usr/local/bin/subsync-cli batch --folder /media --recursive --skip-processed --repair --continue-on-error --json >> /var/log/subsync-batch.ndjson 2>&1
```

## Companion subtitle prep recipes

Use the standalone subcommands before or after syncing when a release needs extra cleanup:

```bash
# 1. Inspect embedded text subtitle tracks (image-based PGS/VobSub are flagged as needing OCR)
subsync-cli extract movie.mkv --list --json

# 2. Extract the first Turkish text track
subsync-cli extract movie.mkv --lang tr -o movie.tr.srt --json

# 3. Fix legacy Windows-1254 mojibake and write clean UTF-8 with BOM (broad player compatibility)
subsync-cli normalize movie.tr.srt --encoding windows-1254 --bom --json

# 4. Correct PAL/NTSC frame-rate drift (23.976 fps subtitle -> 25 fps video)
subsync-cli retime movie.tr_utf8.srt --from-fps 23.976 --to-fps 25 --json

# 5. Clean overlaps, short cues, fast reading speeds, and hearing-impaired tags
subsync-cli repair movie.tr_utf8_retimed.srt --strip-hi --json
```

Tip: pipe any `--json` output through `jq` (for example `subsync-cli batch ... --json | jq 'select(.ok == false)'`) to alert only on failures or review items (`needs_review == true`).
