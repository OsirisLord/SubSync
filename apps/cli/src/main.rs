// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/cli.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Headless CLI (`subsync-cli`) reusing the pure-Rust core crates with `--json` output support.

use anyhow::{Result, bail};
use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};
use subsync_config::{
    AppConfig, ConfigError, DedupStore, effective_raw_config, load_raw_config, parse_config_value,
    save_raw_config,
};
use subsync_core::{
    EngineId, OutputEncoding, PartialFileHash, SaveMode, SyncOutcome, SyncStatus,
    compute_partial_hash, is_image_subtitle_file, is_reference_media_file, is_subtitle_file,
    pair_folder, pair_folders, pair_paths, pick_unique_path,
};
use subsync_jobs::{
    SyncJobOptions, TextJobOptions, configured_engine, convert_file, execute_sync,
    normalize_encoding_file, repair_file, repair_subtitle_in_place, retime_file, shift_file,
};
use subsync_media::{
    extract_subtitle_stream, is_image_subtitle_codec, probe_subtitles, select_subtitle_stream,
};
use subsync_subtitle::repair::{RepairOptions, RepairReport, repair_preserves_format};
use subsync_subtitle::retime::fps_factor;
use subsync_synchronization::default_engines;

#[derive(Parser)]
#[command(
    name = "subsync-cli",
    version,
    about = "SubSync headless subtitle synchronization CLI"
)]
struct Cli {
    /// Emit structured JSON on stdout.
    #[arg(long, global = true)]
    json: bool,

    /// Override the user config JSON path.
    #[arg(long, global = true)]
    config_file: Option<PathBuf>,

    /// Logging verbosity (accepted for legacy CLI compatibility).
    #[arg(long, global = true, default_value = "info", value_parser = ["debug", "info", "warning", "error"])]
    log_level: String,

    /// Suppress informational output (legacy compatibility flag).
    #[arg(short = 'q', long, global = true)]
    quiet: bool,

    /// Enable verbose output (legacy compatibility flag).
    #[arg(short = 'v', long, global = true)]
    verbose: bool,

    /// Disable colored output (legacy compatibility flag).
    #[arg(long, global = true)]
    no_color: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum EngineArg {
    Alass,
    Ffsubsync,
    Lapse,
    #[value(name = "autosubsync", alias = "subsync")]
    Autosubsync,
}

impl From<EngineArg> for EngineId {
    fn from(v: EngineArg) -> Self {
        match v {
            EngineArg::Alass => Self::Alass,
            EngineArg::Ffsubsync => Self::Ffsubsync,
            EngineArg::Lapse => Self::Lapse,
            EngineArg::Autosubsync => Self::Autosubsync,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputEncodingArg {
    Utf8Bom,
    Utf8,
    SameAsInput,
    Disabled,
}

impl From<OutputEncodingArg> for OutputEncoding {
    fn from(v: OutputEncodingArg) -> Self {
        match v {
            OutputEncodingArg::Utf8Bom => Self::Utf8Bom,
            OutputEncodingArg::Utf8 => Self::Utf8,
            OutputEncodingArg::SameAsInput => Self::SameAsInput,
            OutputEncodingArg::Disabled => Self::Disabled,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum SaveModeArg {
    #[value(name = "save_next_to_input_subtitle", alias = "same-folder")]
    SameFolder,
    #[value(name = "overwrite_input_subtitle", alias = "overwrite-input")]
    OverwriteInput,
    #[value(name = "save_next_to_video", alias = "next-to-video")]
    NextToVideo,
    #[value(
        name = "save_next_to_video_with_same_filename",
        alias = "next-to-video-same-name"
    )]
    NextToVideoSameName,
    #[value(name = "save_to_desktop", alias = "desktop")]
    Desktop,
    #[value(name = "select_destination_folder", alias = "destination-folder")]
    DestinationFolder,
}

impl From<SaveModeArg> for SaveMode {
    fn from(v: SaveModeArg) -> Self {
        match v {
            SaveModeArg::SameFolder => Self::SameFolder,
            SaveModeArg::OverwriteInput => Self::OverwriteInput,
            SaveModeArg::NextToVideo => Self::NextToVideo,
            SaveModeArg::NextToVideoSameName => Self::NextToVideoSameName,
            SaveModeArg::Desktop => Self::Desktop,
            SaveModeArg::DestinationFolder => Self::DestinationFolder,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Automatically synchronize a subtitle file against a video, audio, or reference subtitle.
    Sync {
        reference: PathBuf,
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(short = 't', long = "engine", alias = "tool")]
        engine: Option<EngineArg>,
        /// Input encoding override (e.g. windows-1254); blank = auto-detect.
        #[arg(long)]
        encoding: Option<String>,
        /// Language hint for encoding detection (e.g. tr, en).
        #[arg(long)]
        lang: Option<String>,
        /// Output encoding policy.
        #[arg(long, value_enum)]
        output_encoding: Option<OutputEncodingArg>,
        /// Add a custom suffix to the output filename.
        #[arg(long)]
        suffix: Option<String>,
        /// Prefix the output filename with the tool name.
        #[arg(long, conflicts_with = "no_prefix")]
        prefix: bool,
        /// Do not prefix the output filename with the tool name.
        #[arg(long, conflicts_with = "prefix")]
        no_prefix: bool,
        /// Output save location mode (overrides config).
        #[arg(long, value_enum)]
        save_mode: Option<SaveModeArg>,
        /// Destination folder for `select_destination_folder` save mode.
        #[arg(long)]
        save_folder: Option<PathBuf>,
        /// Use a matching embedded subtitle stream as the sync reference.
        #[arg(long, conflicts_with = "no_embedded_subtitles")]
        embedded_subtitles: bool,
        /// Do not use embedded subtitle streams.
        #[arg(long, conflicts_with = "embedded_subtitles")]
        no_embedded_subtitles: bool,
        /// Additional arguments forwarded to the selected engine.
        #[arg(long, allow_hyphen_values = true)]
        arg: Vec<String>,
    },
    /// Shift subtitle timestamps by a fixed number of milliseconds.
    Shift {
        subtitle: PathBuf,
        #[arg(allow_hyphen_values = true)]
        offset_ms: i64,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
    },
    /// Convert a subtitle file (VTT, ASS/SSA, SUB, TTML/DFXP) to SRT.
    Convert {
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
    },
    /// Repair common subtitle issues (overlaps, short durations, fast reading,
    /// optional hearing-impaired tag stripping) without touching timestamps
    /// beyond the repairs themselves.
    Repair {
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
        /// Minimum cue duration in milliseconds (0 disables).
        #[arg(long, default_value_t = 700)]
        min_duration_ms: i64,
        /// Minimum gap between cues in milliseconds.
        #[arg(long, default_value_t = 80)]
        min_gap_ms: i64,
        /// Maximum reading speed in characters per second (0 disables).
        #[arg(long, default_value_t = 21.0)]
        max_cps: f64,
        /// Do not trim overlapping cues.
        #[arg(long)]
        no_fix_overlaps: bool,
        /// Strip hearing-impaired annotations such as `[music]`.
        #[arg(long)]
        strip_hi: bool,
    },
    /// Linearly retime a subtitle for wrong-FPS drift, by factor or FPS pair.
    Retime {
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Multiply every timestamp by this factor (e.g. 0.959).
        #[arg(long)]
        factor: Option<f64>,
        /// Source frame rate (use with --to-fps), e.g. 23.976.
        #[arg(long)]
        from_fps: Option<f64>,
        /// Target frame rate (use with --from-fps), e.g. 25.
        #[arg(long)]
        to_fps: Option<f64>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
    },
    /// Normalize a subtitle to clean UTF-8, fixing wrong-encoding mojibake.
    Normalize {
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        /// Write a UTF-8 BOM at the start of the output.
        #[arg(long)]
        bom: bool,
    },
    /// List or extract embedded text subtitle streams from a video container
    /// using `ffprobe`/`ffmpeg`. Image-based streams (PGS/VobSub) are reported
    /// as needing OCR and are not extracted.
    Extract {
        video: PathBuf,
        /// Only list embedded subtitle streams; do not extract.
        #[arg(long)]
        list: bool,
        /// Extract this container stream index (see --list).
        #[arg(long)]
        stream: Option<usize>,
        /// Pick the first extractable stream with this language tag (e.g. tr).
        #[arg(long)]
        lang: Option<String>,
        /// Output subtitle path (defaults to next to the video).
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Pair reference media files and subtitle files by filename similarity.
    Pair {
        #[arg(long, required = true)]
        refs: Vec<String>,
        #[arg(long, required = true)]
        subs: Vec<String>,
    },
    /// Batch sync many reference + subtitle pairs.
    Batch {
        /// One folder containing both reference media and subtitle files.
        #[arg(long)]
        folder: Option<PathBuf>,
        /// Directory of reference media files (requires --subtitle-dir).
        #[arg(long)]
        video_dir: Option<PathBuf>,
        /// Directory of subtitle files (requires --video-dir).
        #[arg(long)]
        subtitle_dir: Option<PathBuf>,
        /// Explicit pair (may be repeated).
        #[arg(
            long = "pair",
            num_args = 2,
            value_names = ["REFERENCE", "SUBTITLE"],
            action = ArgAction::Append
        )]
        pair: Vec<PathBuf>,
        /// Recurse into subdirectories when scanning folders.
        #[arg(short, long)]
        recursive: bool,
        /// Write all synced subtitles to this directory.
        #[arg(short, long)]
        output_dir: Option<PathBuf>,
        #[arg(short = 't', long = "engine", alias = "tool")]
        engine: Option<EngineArg>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum)]
        output_encoding: Option<OutputEncodingArg>,
        #[arg(long)]
        suffix: Option<String>,
        #[arg(long, conflicts_with = "no_prefix")]
        prefix: bool,
        #[arg(long, conflicts_with = "prefix")]
        no_prefix: bool,
        #[arg(long, conflicts_with = "no_embedded_subtitles")]
        embedded_subtitles: bool,
        #[arg(long, conflicts_with = "embedded_subtitles")]
        no_embedded_subtitles: bool,
        /// Skip reference media already recorded in the processed-items store.
        #[arg(long, conflicts_with = "no_skip_processed")]
        skip_processed: bool,
        /// Output save location mode per pair (overrides config).
        #[arg(long, value_enum)]
        save_mode: Option<SaveModeArg>,
        /// Destination folder when `--save-mode select_destination_folder` is used.
        #[arg(long)]
        save_folder: Option<PathBuf>,
        /// Process every pair regardless of processed-items history.
        #[arg(long, conflicts_with = "skip_processed")]
        no_skip_processed: bool,
        /// Record successfully synced reference media in the processed-items store.
        #[arg(long, conflicts_with = "no_mark_processed")]
        mark_processed: bool,
        /// Do not record successful syncs in the processed-items store.
        #[arg(long, conflicts_with = "mark_processed")]
        no_mark_processed: bool,
        /// Keep processing after an individual sync failure.
        #[arg(long)]
        continue_on_error: bool,
        /// Repair each synced subtitle in place after a successful sync.
        #[arg(long)]
        repair: bool,
        /// When used with --repair, strip hearing-impaired annotations.
        #[arg(long)]
        strip_hi: bool,
        /// Additional arguments forwarded to the selected engine.
        #[arg(long, allow_hyphen_values = true)]
        arg: Vec<String>,
    },
    /// Watch a folder and automatically synchronize newly paired media + subtitle files.
    Watch {
        /// Folder containing reference media and subtitle files to watch.
        folder: PathBuf,
        /// Recurse into subdirectories when scanning the watched folder.
        #[arg(short, long)]
        recursive: bool,
        /// Polling interval in seconds between scan cycles.
        #[arg(long, default_value_t = 5)]
        interval_secs: u64,
        /// Stop after this many scan cycles (0 = run until Ctrl-C).
        #[arg(long, default_value_t = 0)]
        max_cycles: u64,
        /// Repair each synced subtitle in place after a successful sync.
        #[arg(long)]
        repair: bool,
        /// When used with --repair, strip hearing-impaired annotations.
        #[arg(long)]
        strip_hi: bool,
        #[arg(short = 't', long = "engine", alias = "tool")]
        engine: Option<EngineArg>,
        /// Output save location mode per pair (overrides config).
        #[arg(long, value_enum)]
        save_mode: Option<SaveModeArg>,
        /// Destination folder when `--save-mode select_destination_folder` is used.
        #[arg(long)]
        save_folder: Option<PathBuf>,
        /// Keep processing after an individual sync failure.
        #[arg(long)]
        continue_on_error: bool,
        /// Additional arguments forwarded to the selected engine.
        #[arg(long, allow_hyphen_values = true)]
        arg: Vec<String>,
    },
    /// Inspect or modify the persistent user config.
    Config {
        #[command(subcommand)]
        operation: ConfigOperation,
    },
    /// Inspect compiled synchronization engines and their availability.
    Engines,
    /// Print the version.
    Version,
}

#[derive(Subcommand, Clone)]
enum ConfigOperation {
    /// Print the resolved config file path.
    Path,
    /// Print all effective config keys and values.
    List,
    /// Print one effective config value.
    Get { key: String },
    /// Persist one key/value pair.
    Set {
        key: String,
        value: String,
        /// Allow setting keys not present in the default config.
        #[arg(long)]
        force: bool,
    },
    /// Remove a key from the persisted config file.
    Unset { key: String },
}

fn resolved_config_path(explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.to_path_buf());
    }
    Ok(AppConfig::config_path()?)
}

fn load_config(explicit: Option<&Path>) -> Result<(PathBuf, AppConfig)> {
    let path = resolved_config_path(explicit)?;
    let cfg = AppConfig::load_from(&path)?;
    Ok((path, cfg))
}

fn resolve_engine(cli_engine: Option<EngineArg>, cfg: &AppConfig) -> Result<Option<EngineId>> {
    if let Some(engine) = cli_engine {
        return Ok(Some(engine.into()));
    }
    configured_engine(cfg).map_err(anyhow::Error::new)
}

fn default_out_path(input: &Path, suffix: &str, new_ext: Option<&str>) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = new_ext
        .or_else(|| input.extension().and_then(|e| e.to_str()))
        .unwrap_or("srt");
    parent.join(format!("{stem}{suffix}.{ext}"))
}

/// Render a config value the way legacy `print(v)` does for `config get`.
fn json_value_to_plain(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

/// Render a config value the way Python `repr(v)` does for `config list`/`set`.
fn python_repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::String(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'")),
        other => other.to_string(),
    }
}

/// Legacy `cmd_sync` validates save-mode compatibility before running.
fn validate_save_mode(
    cfg: &AppConfig,
    save_mode: Option<SaveMode>,
    save_folder: Option<&Path>,
    output_dir: Option<&Path>,
) -> Result<()> {
    if output_dir.is_some() {
        return Ok(());
    }
    let mode = save_mode.unwrap_or(cfg.save_mode);
    if mode == SaveMode::DestinationFolder {
        let folder = save_folder
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| cfg.destination_folder.clone());
        if folder.as_deref().is_none_or(str::is_empty) {
            bail!(
                "--save-folder (or config key automatic_save_folder) is required when save-mode is select_destination_folder"
            );
        }
    }
    Ok(())
}

/// Legacy JSON schema exposes the tool return code (0 on success, None on cancellation).
fn outcome_returncode(outcome: &SyncOutcome) -> Option<i32> {
    match outcome.status {
        SyncStatus::Success | SyncStatus::NeedsReview => Some(0),
        SyncStatus::Failed => Some(1),
        SyncStatus::Cancelled => None,
    }
}

/// Load the raw config for `set`/`unset`, tolerating invalid JSON like legacy CLI
/// (which logs a warning and starts from an empty object).
fn load_raw_config_lenient(path: &Path) -> Result<serde_json::Map<String, Value>> {
    match load_raw_config(path) {
        Ok(map) => Ok(map),
        Err(ConfigError::Json(_)) => {
            eprintln!("warning: Config file is invalid JSON; starting fresh");
            Ok(serde_json::Map::new())
        }
        Err(err) => Err(err.into()),
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_sync(
    cli: &Cli,
    cfg: &AppConfig,
    reference: &Path,
    subtitle: &Path,
    output: Option<PathBuf>,
    engine: Option<EngineArg>,
    encoding: Option<String>,
    lang: Option<String>,
    output_encoding: Option<OutputEncodingArg>,
    suffix: Option<String>,
    prefix: Option<bool>,
    save_mode: Option<SaveModeArg>,
    save_folder: Option<PathBuf>,
    embedded_subtitles: bool,
    no_embedded_subtitles: bool,
    custom_args: Vec<String>,
) -> Result<i32> {
    validate_save_mode(cfg, save_mode.map(Into::into), save_folder.as_deref(), None)?;
    let engine_override = resolve_engine(engine, cfg)?;
    let embedded = if embedded_subtitles {
        Some(true)
    } else if no_embedded_subtitles {
        Some(false)
    } else {
        None
    };
    let opts = SyncJobOptions {
        explicit_output: output,
        suffix,
        add_tool_prefix: prefix,
        save_mode: save_mode.map(Into::into),
        destination_folder: save_folder.map(|p| p.to_string_lossy().into_owned()),
        encoding_override: encoding,
        language_hint: lang,
        output_encoding: output_encoding.map(Into::into),
        embedded_subtitles: embedded,
        custom_args,
        ..Default::default()
    };
    let cancel = AtomicBool::new(false);
    let result = execute_sync(
        cfg,
        reference,
        subtitle,
        engine_override,
        &opts,
        &cancel,
        None,
    )
    .map_err(anyhow::Error::new)?;
    let outcome = &result.outcome;
    let ok = result.ok();
    if cli.json {
        let value = json!({
            "ok": ok,
            "input": subtitle,
            "reference": reference,
            "output": outcome.output_path,
            "tool": outcome.engine,
            "message": outcome.message,
            "returncode": outcome_returncode(outcome),
            "elapsed_ms": outcome.elapsed_ms,
            "cancelled": outcome.status == SyncStatus::Cancelled,
            "needs_review": result.needs_review,
            "status": outcome.status,
        });
        println!("{}", serde_json::to_string(&value)?);
    } else if ok {
        println!(
            "Synced -> {} ({}ms)",
            outcome.output_path.as_deref().unwrap_or("<none>"),
            outcome.elapsed_ms
        );
        if result.needs_review {
            eprintln!("warning: Result needs review (low-confidence verdict)");
        }
    } else {
        eprintln!("Sync failed: {}", outcome.message);
    }
    Ok(i32::from(!ok))
}
static WATCH_MODE: AtomicBool = AtomicBool::new(false);
static CANCEL_REQUESTED: AtomicBool = AtomicBool::new(false);

struct WatchModeGuard;

impl WatchModeGuard {
    fn enter() -> Self {
        CANCEL_REQUESTED.store(false, Ordering::SeqCst);
        WATCH_MODE.store(true, Ordering::SeqCst);
        Self
    }
}

impl Drop for WatchModeGuard {
    fn drop(&mut self) {
        WATCH_MODE.store(false, Ordering::SeqCst);
    }
}

fn normalized_path_key(path: &Path) -> String {
    let mut normalized = path.to_string_lossy().replace('/', "\\");
    while normalized.contains("\\\\") && !normalized.starts_with("\\\\") {
        normalized = normalized.replace("\\\\", "\\");
    }
    if cfg!(windows) {
        normalized.to_ascii_lowercase()
    } else {
        normalized
    }
}

fn strip_numeric_collision_suffix(stem: &str) -> &str {
    if let Some((prefix, tail)) = stem.rsplit_once('_')
        && !prefix.is_empty()
        && !tail.is_empty()
        && tail.bytes().all(|b| b.is_ascii_digit())
    {
        return prefix;
    }
    stem
}

/// Return true for subtitle files generated by `SubSync` (`*.synced.*`, `*_repaired.*`,
/// `*_retimed.*`, `*_utf8.*`, `backup_*`, or image-based subtitles) so `watch` does not
/// re-process its own outputs or stall on non-text tracks.
fn is_generated_subtitle_path(path: &Path) -> bool {
    if is_image_subtitle_file(path) {
        return true;
    }
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = stem.to_ascii_lowercase();
    if lower.starts_with("backup_") || lower.contains(".synced.") {
        return true;
    }
    let base = strip_numeric_collision_suffix(&lower);
    base.ends_with(".synced")
        || base.ends_with("_synced")
        || base.ends_with("_repaired")
        || base.ends_with("_retimed")
        || base.ends_with("_utf8")
}

fn scan_watch_files(folder: &Path, recursive: bool) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let path = entry.path();
            if file_type.is_dir() {
                if recursive {
                    pending.push(path);
                }
            } else if file_type.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

fn pair_watch_folder(
    folder: &Path,
    recursive: bool,
    generated_outputs: &HashSet<String>,
) -> Result<Vec<(String, String)>> {
    let files = scan_watch_files(folder, recursive)?;
    let refs: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let s = p.to_str()?;
            is_reference_media_file(s).then(|| s.to_string())
        })
        .collect();
    let subs: Vec<String> = files
        .iter()
        .filter_map(|p| {
            let s = p.to_str()?;
            if !is_subtitle_file(s)
                || is_generated_subtitle_path(p)
                || generated_outputs.contains(&normalized_path_key(p))
            {
                return None;
            }
            Some(s.to_string())
        })
        .collect();
    Ok(pair_paths(&refs, &subs).pairs)
}

fn file_signature(path: &Path) -> (u64, u128) {
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_millis());
            (meta.len(), mtime)
        }
        Err(_) => (0, 0),
    }
}

fn open_dedup_store(config_path: &Path, needed: bool) -> Result<Option<DedupStore>> {
    if !needed {
        return Ok(None);
    }
    let data_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    Ok(Some(DedupStore::open(
        data_dir.join("processed_items.ndjson"),
    )?))
}

fn sleep_interruptible(interval_secs: u64, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(interval_secs);
    loop {
        if cancel.load(Ordering::SeqCst) {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        let remaining = deadline.duration_since(now);
        std::thread::sleep(remaining.min(Duration::from_millis(100)));
    }
}

struct PairExecContext<'a> {
    cli: &'a Cli,
    cfg: &'a AppConfig,
    output_dir: Option<&'a Path>,
    engine_override: Option<EngineId>,
    encoding: Option<&'a str>,
    lang: Option<&'a str>,
    output_encoding: Option<OutputEncodingArg>,
    suffix: Option<&'a str>,
    add_tool_prefix: Option<bool>,
    save_mode: Option<SaveModeArg>,
    destination_folder: Option<&'a str>,
    embedded_subtitles: Option<bool>,
    custom_args: &'a [String],
    skip_processed: bool,
    mark_processed: bool,
    repair: bool,
    strip_hi: bool,
    cancel: &'a AtomicBool,
}

struct PairExecOutcome {
    ok: bool,
    skipped: bool,
    needs_review: bool,
    cancelled: bool,
    output_path: Option<String>,
}

fn process_pair(
    ctx: &PairExecContext<'_>,
    store: Option<&mut DedupStore>,
    index: usize,
    total: usize,
    reference_str: &str,
    subtitle_str: &str,
) -> Result<PairExecOutcome> {
    let reference = PathBuf::from(reference_str);
    let subtitle = PathBuf::from(subtitle_str);
    let reference_is_media = !is_subtitle_file(reference_str);

    let mut fingerprint: Option<PartialFileHash> = None;
    if (ctx.skip_processed || ctx.mark_processed) && reference_is_media {
        match compute_partial_hash(&reference) {
            Ok(hash) => fingerprint = Some(hash),
            Err(err) => eprintln!("warning: could not hash {}: {err}", reference.display()),
        }
    }

    if ctx.skip_processed && reference_is_media {
        if let (Some(store_ref), Some(hash)) = (store.as_deref(), fingerprint.as_ref()) {
            if store_ref.contains(hash) {
                if ctx.cli.json {
                    println!(
                        "{}",
                        serde_json::to_string(&json!({
                            "ok": true,
                            "skipped": true,
                            "input": subtitle,
                            "reference": reference,
                            "output": Value::Null,
                            "message": "previously processed",
                        }))?
                    );
                } else {
                    println!(
                        "[{index}/{total}] skip (already processed): {}",
                        reference.display()
                    );
                }
                return Ok(PairExecOutcome {
                    ok: true,
                    skipped: true,
                    needs_review: false,
                    cancelled: false,
                    output_path: None,
                });
            }
        }
    }

    let opts = SyncJobOptions {
        output_dir: ctx.output_dir.map(Path::to_path_buf),
        suffix: ctx.suffix.map(str::to_string),
        add_tool_prefix: ctx.add_tool_prefix,
        save_mode: ctx.save_mode.map(Into::into),
        destination_folder: ctx.destination_folder.map(str::to_string),
        encoding_override: ctx.encoding.map(str::to_string),
        language_hint: ctx.lang.map(str::to_string),
        output_encoding: ctx.output_encoding.map(Into::into),
        embedded_subtitles: ctx.embedded_subtitles,
        custom_args: ctx.custom_args.to_vec(),
        ..Default::default()
    };
    let result = match execute_sync(
        ctx.cfg,
        &reference,
        &subtitle,
        ctx.engine_override,
        &opts,
        ctx.cancel,
        None,
    ) {
        Ok(result) => result,
        Err(err) => {
            if ctx.cancel.load(Ordering::SeqCst) {
                return Ok(PairExecOutcome {
                    ok: false,
                    skipped: false,
                    needs_review: false,
                    cancelled: true,
                    output_path: None,
                });
            }
            if ctx.cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "ok": false,
                        "skipped": false,
                        "input": subtitle,
                        "reference": reference,
                        "output": Value::Null,
                        "tool": Value::Null,
                        "message": err.to_string(),
                        "returncode": 1,
                        "elapsed_ms": 0,
                        "needs_review": false,
                    }))?
                );
            } else {
                eprintln!("[{index}/{total}] failed: {err}");
            }
            return Ok(PairExecOutcome {
                ok: false,
                skipped: false,
                needs_review: false,
                cancelled: false,
                output_path: None,
            });
        }
    };
    let outcome = &result.outcome;
    if outcome.status == SyncStatus::Cancelled {
        return Ok(PairExecOutcome {
            ok: false,
            skipped: false,
            needs_review: false,
            cancelled: true,
            output_path: None,
        });
    }
    let ok = result.ok();
    if ok && ctx.mark_processed && reference_is_media {
        if let (Some(store_mut), Some(hash)) = (store, fingerprint.as_ref()) {
            if let Err(err) = store_mut.insert(hash, reference_str) {
                eprintln!("warning: mark_processed failed: {err}");
            }
        }
    }

    let mut repair_report: Option<RepairReport> = None;
    if ok && ctx.repair {
        if let Some(output) = outcome.output_path.as_deref() {
            let repair_opts = RepairOptions {
                strip_hi: ctx.strip_hi,
                ..Default::default()
            };
            match repair_subtitle_in_place(Path::new(output), &repair_opts) {
                Ok(report) => repair_report = Some(report),
                Err(err) => eprintln!("warning: repair failed for {output}: {err}"),
            }
        }
    }

    if ctx.cli.json {
        let line = batch_json_line(
            ok,
            false,
            &subtitle,
            &reference,
            outcome,
            result.needs_review,
            repair_report.as_ref(),
        );
        println!("{}", serde_json::to_string(&line)?);
    } else if ok {
        println!(
            "[{index}/{total}] synced -> {} ({}ms)",
            outcome.output_path.as_deref().unwrap_or("<none>"),
            outcome.elapsed_ms
        );
        if let Some(report) = repair_report.as_ref()
            && report.changed()
        {
            println!("  repaired: {} cue(s)", report.cues_out);
        }
        if result.needs_review {
            eprintln!("warning: needs review");
        }
    } else {
        eprintln!("[{index}/{total}] failed: {}", outcome.message);
    }

    Ok(PairExecOutcome {
        ok,
        skipped: false,
        needs_review: result.needs_review,
        cancelled: false,
        output_path: outcome.output_path.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_batch_summary(
    json_output: bool,
    cycles: Option<u64>,
    total: usize,
    ok_count: usize,
    failed_count: usize,
    skipped_count: usize,
    review_count: usize,
    aborted: bool,
    cancelled: bool,
) -> Result<()> {
    if json_output {
        let mut summary = json!({
            "total": total,
            "ok": ok_count,
            "failed": failed_count,
            "skipped": skipped_count,
            "needs_review": review_count,
        });
        if let Some(obj) = summary.as_object_mut() {
            if let Some(c) = cycles {
                obj.insert("cycles".to_string(), json!(c));
            }
            if aborted {
                obj.insert("aborted".to_string(), json!(true));
            }
            if cancelled {
                obj.insert("cancelled".to_string(), json!(true));
            }
        }
        println!("{}", serde_json::to_string(&json!({ "summary": summary }))?);
    } else if let Some(c) = cycles {
        if cancelled {
            eprintln!(
                "Watch cancelled after {c} cycle(s): {ok_count}/{total} ok, {failed_count} failed, {skipped_count} skipped"
            );
        } else {
            println!(
                "Watch complete ({c} cycle(s)): {ok_count}/{total} ok, {failed_count} failed, {skipped_count} skipped"
            );
        }
        if review_count > 0 {
            eprintln!("warning: {review_count} result(s) need review (low-confidence verdict)");
        }
    } else {
        println!(
            "Batch complete: {ok_count}/{total} ok, {failed_count} failed, {skipped_count} skipped"
        );
        if review_count > 0 {
            eprintln!("warning: {review_count} result(s) need review (low-confidence verdict)");
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_batch(
    cli: &Cli,
    cfg: &AppConfig,
    config_path: &Path,
    folder: Option<PathBuf>,
    video_dir: Option<PathBuf>,
    subtitle_dir: Option<PathBuf>,
    pair_args: &[PathBuf],
    recursive: bool,
    output_dir: Option<&Path>,
    engine: Option<EngineArg>,
    encoding: Option<&str>,
    lang: Option<&str>,
    output_encoding: Option<OutputEncodingArg>,
    suffix: Option<&str>,
    prefix: bool,
    no_prefix: bool,
    embedded_subtitles: bool,
    no_embedded_subtitles: bool,
    skip_processed: bool,
    no_skip_processed: bool,
    mark_processed: bool,
    no_mark_processed: bool,
    continue_on_error: bool,
    repair: bool,
    strip_hi: bool,
    save_mode: Option<SaveModeArg>,
    save_folder: Option<PathBuf>,
    custom_args: &[String],
) -> Result<i32> {
    let pairs: Vec<(String, String)> = if video_dir.is_some() || subtitle_dir.is_some() {
        let (Some(video_dir), Some(subtitle_dir)) = (video_dir, subtitle_dir) else {
            bail!("--video-dir and --subtitle-dir must be provided together");
        };
        pair_folders(&video_dir, &subtitle_dir, recursive)?
    } else if let Some(folder) = folder {
        pair_folder(&folder, recursive)?
    } else if !pair_args.is_empty() {
        let mut pairs = Vec::new();
        for chunk in pair_args.chunks(2) {
            if chunk.len() != 2 {
                bail!("--pair requires two paths (REFERENCE SUBTITLE)");
            }
            if !chunk[0].exists() {
                bail!("Reference not found: {}", chunk[0].display());
            }
            if !chunk[1].exists() {
                bail!("Subtitle not found: {}", chunk[1].display());
            }
            pairs.push((
                chunk[0].to_string_lossy().into_owned(),
                chunk[1].to_string_lossy().into_owned(),
            ));
        }
        pairs
    } else {
        bail!("batch needs --folder, --video-dir+--subtitle-dir, or --pair");
    };

    if let Some(dir) = output_dir {
        std::fs::create_dir_all(dir)?;
    }

    let total = pairs.len();
    if total == 0 {
        if cli.json {
            emit_batch_summary(true, None, 0, 0, 0, 0, 0, false, false)?;
        } else {
            println!("No video+subtitle pairs found");
        }
        return Ok(0);
    }

    validate_save_mode(
        cfg,
        save_mode.map(Into::into),
        save_folder.as_deref(),
        output_dir,
    )?;
    let engine_override = resolve_engine(engine, cfg)?;
    let skip = if skip_processed {
        true
    } else if no_skip_processed {
        false
    } else {
        cfg.skip_processed_duplicates
    };
    let mark = if mark_processed {
        true
    } else if no_mark_processed {
        false
    } else {
        skip
    };
    let add_tool_prefix = if prefix {
        Some(true)
    } else if no_prefix {
        Some(false)
    } else {
        None
    };
    let destination_folder = save_folder.map(|p| p.to_string_lossy().into_owned());
    let embedded = if embedded_subtitles {
        Some(true)
    } else if no_embedded_subtitles {
        Some(false)
    } else {
        None
    };

    let mut store = open_dedup_store(config_path, skip || mark)?;
    let cancel = AtomicBool::new(false);
    let ctx = PairExecContext {
        cli,
        cfg,
        output_dir,
        engine_override,
        encoding,
        lang,
        output_encoding,
        suffix,
        add_tool_prefix,
        save_mode,
        destination_folder: destination_folder.as_deref(),
        embedded_subtitles: embedded,
        custom_args,
        skip_processed: skip,
        mark_processed: mark,
        repair,
        strip_hi,
        cancel: &cancel,
    };

    let mut ok_count = 0usize;
    let mut failed_count = 0usize;
    let mut skipped_count = 0usize;
    let mut review_count = 0usize;

    for (idx, (reference_str, subtitle_str)) in pairs.iter().enumerate() {
        let index = idx + 1;
        let outcome = process_pair(
            &ctx,
            store.as_mut(),
            index,
            total,
            reference_str,
            subtitle_str,
        )?;
        if outcome.skipped {
            skipped_count += 1;
            continue;
        }
        if outcome.ok {
            ok_count += 1;
            if outcome.needs_review {
                review_count += 1;
            }
        } else {
            failed_count += 1;
            if !continue_on_error {
                if cli.json {
                    emit_batch_summary(
                        true,
                        None,
                        total,
                        ok_count,
                        failed_count,
                        skipped_count,
                        review_count,
                        true,
                        false,
                    )?;
                } else {
                    eprintln!("Aborting batch on first failure (use --continue-on-error)");
                }
                return Ok(1);
            }
        }
    }

    emit_batch_summary(
        cli.json,
        None,
        total,
        ok_count,
        failed_count,
        skipped_count,
        review_count,
        false,
        false,
    )?;
    Ok(i32::from(failed_count != 0))
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct WatchPairKey {
    reference: String,
    subtitle: String,
    ref_sig: (u64, u128),
    sub_sig: (u64, u128),
}

#[allow(clippy::too_many_arguments)]
fn handle_watch(
    cli: &Cli,
    cfg: &AppConfig,
    config_path: &Path,
    folder: &Path,
    recursive: bool,
    interval_secs: u64,
    max_cycles: u64,
    repair: bool,
    strip_hi: bool,
    engine: Option<EngineArg>,
    save_mode: Option<SaveModeArg>,
    save_folder: Option<PathBuf>,
    continue_on_error: bool,
    custom_args: &[String],
) -> Result<i32> {
    if !folder.exists() {
        bail!("Watch folder not found: {}", folder.display());
    }
    if !folder.is_dir() {
        bail!("Watch path is not a directory: {}", folder.display());
    }
    if interval_secs == 0 {
        bail!("--interval-secs must be at least 1");
    }
    validate_save_mode(cfg, save_mode.map(Into::into), save_folder.as_deref(), None)?;
    let engine_override = resolve_engine(engine, cfg)?;

    let effective_save_mode = save_mode.map_or(cfg.save_mode, Into::into);
    let suffix = if cfg.custom_suffix.is_empty()
        && !matches!(effective_save_mode, SaveMode::OverwriteInput)
    {
        Some(".synced")
    } else {
        None
    };
    let destination_folder = save_folder.map(|p| p.to_string_lossy().into_owned());
    let mut store = open_dedup_store(config_path, true)?;
    let _watch_guard = WatchModeGuard::enter();

    let ctx = PairExecContext {
        cli,
        cfg,
        output_dir: None,
        engine_override,
        encoding: None,
        lang: None,
        output_encoding: None,
        suffix,
        add_tool_prefix: None,
        save_mode,
        destination_folder: destination_folder.as_deref(),
        embedded_subtitles: None,
        custom_args,
        skip_processed: true,
        mark_processed: true,
        repair,
        strip_hi,
        cancel: &CANCEL_REQUESTED,
    };

    if !cli.json {
        println!(
            "Watching {} (interval: {}s, recursive: {}) — press Ctrl-C to stop",
            folder.display(),
            interval_secs,
            recursive
        );
    }

    let mut generated_outputs: HashSet<String> = HashSet::new();
    let mut handled_pairs: HashSet<WatchPairKey> = HashSet::new();
    let mut cycles = 0u64;
    let mut total = 0usize;
    let mut ok_count = 0usize;
    let mut failed_count = 0usize;
    let mut skipped_count = 0usize;
    let mut review_count = 0usize;
    let mut cancelled = false;

    loop {
        if CANCEL_REQUESTED.load(Ordering::SeqCst) {
            cancelled = true;
            break;
        }
        cycles += 1;

        let pending: Vec<(String, String, WatchPairKey)> =
            pair_watch_folder(folder, recursive, &generated_outputs)?
                .into_iter()
                .filter_map(|(r, s)| {
                    let key = WatchPairKey {
                        reference: normalized_path_key(Path::new(&r)),
                        subtitle: normalized_path_key(Path::new(&s)),
                        ref_sig: file_signature(Path::new(&r)),
                        sub_sig: file_signature(Path::new(&s)),
                    };
                    if handled_pairs.contains(&key) {
                        None
                    } else {
                        Some((r, s, key))
                    }
                })
                .collect();

        let batch_total = pending.len();
        for (idx, (reference_str, subtitle_str, key)) in pending.into_iter().enumerate() {
            if CANCEL_REQUESTED.load(Ordering::SeqCst) {
                cancelled = true;
                break;
            }
            let outcome = process_pair(
                &ctx,
                store.as_mut(),
                idx + 1,
                batch_total,
                &reference_str,
                &subtitle_str,
            )?;
            if outcome.cancelled {
                cancelled = true;
                break;
            }
            total += 1;
            handled_pairs.insert(key);
            if let Some(out) = outcome.output_path.as_deref() {
                generated_outputs.insert(normalized_path_key(Path::new(out)));
            }
            if outcome.skipped {
                skipped_count += 1;
            } else if outcome.ok {
                ok_count += 1;
                if outcome.needs_review {
                    review_count += 1;
                }
            } else {
                failed_count += 1;
                if !continue_on_error {
                    if !cli.json {
                        eprintln!("Aborting watch on first failure (use --continue-on-error)");
                    }
                    emit_batch_summary(
                        cli.json,
                        Some(cycles),
                        total,
                        ok_count,
                        failed_count,
                        skipped_count,
                        review_count,
                        true,
                        false,
                    )?;
                    return Ok(1);
                }
            }
        }

        if cancelled {
            break;
        }
        if max_cycles > 0 && cycles >= max_cycles {
            break;
        }
        if sleep_interruptible(interval_secs, &CANCEL_REQUESTED) {
            cancelled = true;
            break;
        }
    }

    emit_batch_summary(
        cli.json,
        Some(cycles),
        total,
        ok_count,
        failed_count,
        skipped_count,
        review_count,
        false,
        cancelled,
    )?;
    if cancelled {
        Ok(130)
    } else {
        Ok(i32::from(failed_count != 0))
    }
}
fn batch_json_line(
    ok: bool,
    skipped: bool,
    subtitle: &Path,
    reference: &Path,
    outcome: &SyncOutcome,
    needs_review: bool,
    repair: Option<&RepairReport>,
) -> Value {
    let mut line = json!({
        "ok": ok,
        "skipped": skipped,
        "input": subtitle,
        "reference": reference,
        "output": outcome.output_path,
        "tool": outcome.engine,
        "message": outcome.message,
        "returncode": outcome_returncode(outcome),
        "elapsed_ms": outcome.elapsed_ms,
        "needs_review": needs_review,
    });
    if let Some(report) = repair
        && let Some(obj) = line.as_object_mut()
    {
        obj.insert("repair".to_string(), repair_report_json(report));
    }
    line
}

fn repair_report_json(report: &RepairReport) -> Value {
    json!({
        "changed": report.changed(),
        "cues_in": report.cues_in,
        "cues_out": report.cues_out,
        "overlaps_fixed": report.overlaps_fixed,
        "durations_extended": report.durations_extended,
        "cues_shortened": report.cues_shortened,
        "cps_extended": report.cps_extended,
        "cps_exceeded": report.cps_exceeded,
        "hi_annotations_removed": report.hi_annotations_removed,
        "empty_cues_removed": report.empty_cues_removed,
    })
}

fn handle_config(cli: &Cli, operation: ConfigOperation) -> Result<i32> {
    let path = resolved_config_path(cli.config_file.as_deref())?;
    match operation {
        ConfigOperation::Path => {
            println!("{}", path.display());
        }
        ConfigOperation::List => {
            let effective = effective_raw_config(&path)?;
            let mut keys: Vec<&String> = effective.keys().collect();
            keys.sort();
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&Value::Object(effective.clone()))?
                );
            } else {
                for key in keys {
                    println!("{key} = {}", python_repr(&effective[key]));
                }
            }
        }
        ConfigOperation::Get { key } => {
            let effective = effective_raw_config(&path)?;
            let Some(value) = effective.get(&key) else {
                bail!("Unknown config key: {key}");
            };
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({"key": key, "value": value}))?
                );
            } else {
                println!("{}", json_value_to_plain(value));
            }
        }
        ConfigOperation::Set { key, value, force } => {
            let defaults = AppConfig::default_raw();
            if !force && !defaults.contains_key(&key) {
                bail!("Unknown config key: {key} (use --force to set anyway)");
            }
            let mut raw = load_raw_config_lenient(&path)?;
            let parsed = parse_config_value(&value);
            raw.insert(key.clone(), parsed.clone());
            save_raw_config(&path, &raw)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({"ok": true, "key": key, "value": parsed}))?
                );
            } else {
                eprintln!("Set {key} = {} in {}", python_repr(&parsed), path.display());
            }
        }
        ConfigOperation::Unset { key } => {
            let mut raw = load_raw_config_lenient(&path)?;
            raw.remove(&key);
            save_raw_config(&path, &raw)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({"ok": true, "key": key}))?
                );
            } else {
                eprintln!("Unset {key} in {}", path.display());
            }
        }
    }
    Ok(0)
}

fn run(cli: &Cli) -> Result<i32> {
    match &cli.command {
        Commands::Sync {
            reference,
            subtitle,
            output,
            engine,
            encoding,
            lang,
            output_encoding,
            suffix,
            prefix,
            no_prefix,
            save_mode,
            save_folder,
            embedded_subtitles,
            no_embedded_subtitles,
            arg,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            let prefix = if *prefix {
                Some(true)
            } else if *no_prefix {
                Some(false)
            } else {
                None
            };
            handle_sync(
                cli,
                &cfg,
                reference,
                subtitle,
                output.clone(),
                *engine,
                encoding.clone(),
                lang.clone(),
                *output_encoding,
                suffix.clone(),
                prefix,
                *save_mode,
                save_folder.clone(),
                *embedded_subtitles,
                *no_embedded_subtitles,
                arg.clone(),
            )
        }
        Commands::Shift {
            subtitle,
            offset_ms,
            output,
            encoding,
            lang,
            output_encoding,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let suffix = if *offset_ms >= 0 {
                format!("_+{offset_ms}ms")
            } else {
                format!("_{offset_ms}ms")
            };
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, &suffix, None));
            let opts = TextJobOptions {
                encoding_override: encoding.clone(),
                language_hint: lang.clone(),
                output_encoding: Some((*output_encoding).into()),
            };
            let started = Instant::now();
            match shift_file(&cfg, subtitle, *offset_ms, &out_path, &opts) {
                Ok(res) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": true,
                                "input": subtitle,
                                "output": res.output_path,
                                "milliseconds": offset_ms,
                                "message": res.message,
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        println!("Shifted {offset_ms}ms -> {}", res.output_path.display());
                    }
                    Ok(0)
                }
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "input": subtitle,
                                "output": Value::Null,
                                "milliseconds": offset_ms,
                                "message": err.to_string(),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        eprintln!("Shift failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Convert {
            subtitle,
            output,
            encoding,
            lang,
            output_encoding,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, "", Some("srt")));
            let opts = TextJobOptions {
                encoding_override: encoding.clone(),
                language_hint: lang.clone(),
                output_encoding: Some((*output_encoding).into()),
            };
            let started = Instant::now();
            match convert_file(&cfg, subtitle, &out_path, &opts) {
                Ok(res) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": true,
                                "input": subtitle,
                                "output": res.output_path,
                                "message": res.message,
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        println!("Converted -> {}", res.output_path.display());
                    }
                    Ok(0)
                }
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "input": subtitle,
                                "output": Value::Null,
                                "message": err.to_string(),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        eprintln!("Conversion failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Repair {
            subtitle,
            output,
            encoding,
            lang,
            output_encoding,
            min_duration_ms,
            min_gap_ms,
            max_cps,
            no_fix_overlaps,
            strip_hi,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let preserves = subsync_core::SubtitleFormat::from_path(subtitle)
                .is_some_and(repair_preserves_format);
            let out_path = output.clone().unwrap_or_else(|| {
                default_out_path(
                    subtitle,
                    "_repaired",
                    if preserves { None } else { Some("srt") },
                )
            });
            let opts = TextJobOptions {
                encoding_override: encoding.clone(),
                language_hint: lang.clone(),
                output_encoding: Some((*output_encoding).into()),
            };
            let repair_opts = RepairOptions {
                fix_overlaps: !*no_fix_overlaps,
                min_duration_ms: *min_duration_ms,
                min_gap_ms: *min_gap_ms,
                max_cps: *max_cps,
                strip_hi: *strip_hi,
            };
            let started = Instant::now();
            match repair_file(&cfg, subtitle, &out_path, &opts, &repair_opts) {
                Ok(res) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": true,
                                "input": subtitle,
                                "output": res.output_path,
                                "message": res.message,
                                "report": repair_report_json(&res.report),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        println!(
                            "Repaired -> {} ({})",
                            res.output_path.display(),
                            res.message
                        );
                    }
                    Ok(0)
                }
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "input": subtitle,
                                "output": Value::Null,
                                "message": err.to_string(),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        eprintln!("Repair failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Retime {
            subtitle,
            output,
            factor,
            from_fps,
            to_fps,
            encoding,
            lang,
            output_encoding,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let factor = match (factor, from_fps, to_fps) {
                (Some(f), None, None) => *f,
                (None, Some(from), Some(to)) => match fps_factor(*from, *to) {
                    Ok(f) => f,
                    Err(err) => {
                        if cli.json {
                            println!(
                                "{}",
                                serde_json::to_string(&json!({
                                    "ok": false,
                                    "input": subtitle,
                                    "output": Value::Null,
                                    "message": err.to_string(),
                                    "elapsed_ms": 0,
                                }))?
                            );
                            return Ok(1);
                        }
                        bail!("{err}");
                    }
                },
                _ => bail!("retime needs either --factor or both --from-fps and --to-fps"),
            };
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, "_retimed", None));
            let opts = TextJobOptions {
                encoding_override: encoding.clone(),
                language_hint: lang.clone(),
                output_encoding: Some((*output_encoding).into()),
            };
            let started = Instant::now();
            match retime_file(&cfg, subtitle, factor, &out_path, &opts) {
                Ok(res) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": true,
                                "input": subtitle,
                                "output": res.output_path,
                                "factor": factor,
                                "message": res.message,
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        println!("Retimed (x{factor:.6}) -> {}", res.output_path.display());
                    }
                    Ok(0)
                }
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "input": subtitle,
                                "output": Value::Null,
                                "factor": factor,
                                "message": err.to_string(),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        eprintln!("Retime failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Normalize {
            subtitle,
            output,
            encoding,
            lang,
            bom,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, "_utf8", None));
            let opts = TextJobOptions {
                encoding_override: encoding.clone(),
                language_hint: lang.clone(),
                output_encoding: None,
            };
            let started = Instant::now();
            match normalize_encoding_file(&cfg, subtitle, &out_path, &opts, *bom) {
                Ok(res) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": true,
                                "input": subtitle,
                                "output": res.output_path,
                                "source_encoding": res.source_encoding,
                                "mojibake_repaired": res.mojibake_repaired,
                                "message": res.message,
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        println!(
                            "Normalized -> {} ({})",
                            res.output_path.display(),
                            res.message
                        );
                    }
                    Ok(0)
                }
                Err(err) => {
                    let elapsed_ms = started.elapsed().as_millis();
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "input": subtitle,
                                "output": Value::Null,
                                "message": err.to_string(),
                                "elapsed_ms": elapsed_ms,
                            }))?
                        );
                    } else {
                        eprintln!("Normalize failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Extract {
            video,
            list,
            stream,
            lang,
            output,
        } => {
            if !video.exists() {
                bail!("Video not found: {}", video.display());
            }
            let started = Instant::now();
            let result = (|| -> Result<Value, subsync_media::MediaError> {
                let probe = probe_subtitles(video)?;
                if *list || (stream.is_none() && lang.is_none() && probe.streams.is_empty()) {
                    let streams: Vec<Value> = probe
                        .streams
                        .iter()
                        .map(|s| {
                            json!({
                                "stream_index": s.stream_index,
                                "subtitle_order": s.subtitle_order,
                                "codec": s.codec_name,
                                "extension": s.extension,
                                "language": s.language,
                                "title": s.title,
                                "default": s.is_default,
                                "forced": s.is_forced,
                                "image_based": is_image_subtitle_codec(&s.codec_name),
                                "extractable": s.is_extractable(),
                            })
                        })
                        .collect();
                    return Ok(json!({
                        "ok": true,
                        "video": video,
                        "streams": streams,
                        "elapsed_ms": started.elapsed().as_millis(),
                    }));
                }
                let chosen = select_subtitle_stream(&probe.streams, *stream, lang.as_deref())?;
                let ext = chosen.extension.clone().unwrap_or_else(|| "srt".into());
                let out_path = output.clone().unwrap_or_else(|| {
                    let parent = video.parent().unwrap_or_else(|| Path::new("."));
                    let stem = video
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("subtitle");
                    let tag = if chosen.language.is_empty() {
                        format!("stream{}", chosen.stream_index)
                    } else {
                        chosen.language.clone()
                    };
                    pick_unique_path(&parent.join(format!("{stem}.{tag}.{ext}")))
                });
                if let Some(parent) = out_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    std::fs::create_dir_all(parent)?;
                }
                let cancel = AtomicBool::new(false);
                let _ = extract_subtitle_stream(
                    video,
                    chosen.stream_index,
                    &chosen.codec_name,
                    &out_path,
                    &cancel,
                )?;
                Ok(json!({
                    "ok": true,
                    "video": video,
                    "stream_index": chosen.stream_index,
                    "codec": chosen.codec_name,
                    "language": chosen.language,
                    "output": out_path,
                    "elapsed_ms": started.elapsed().as_millis(),
                }))
            })();
            match result {
                Ok(value) => {
                    if cli.json {
                        println!("{}", serde_json::to_string(&value)?);
                    } else if let Some(streams) = value["streams"].as_array() {
                        if streams.is_empty() {
                            println!("No embedded subtitle streams found");
                        } else {
                            for s in streams {
                                let lang = s["language"].as_str().unwrap_or("");
                                let title = s["title"].as_str().unwrap_or("");
                                let status = if s["image_based"].as_bool().unwrap_or(false) {
                                    "image-based, needs OCR"
                                } else if s["extractable"].as_bool().unwrap_or(false) {
                                    "text"
                                } else {
                                    "not extractable"
                                };
                                println!(
                                    "stream {}: {} [{lang}] {title} ({status})",
                                    s["stream_index"], s["codec"]
                                );
                            }
                        }
                    } else {
                        println!("Extracted -> {}", value["output"].as_str().unwrap_or(""));
                    }
                    Ok(0)
                }
                Err(err) => {
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::to_string(&json!({
                                "ok": false,
                                "video": video,
                                "output": Value::Null,
                                "message": err.to_string(),
                                "elapsed_ms": started.elapsed().as_millis(),
                            }))?
                        );
                    } else {
                        eprintln!("Extract failed: {err}");
                    }
                    Ok(1)
                }
            }
        }
        Commands::Pair { refs, subs } => {
            let res = pair_paths(refs, subs);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                for (r, s) in &res.pairs {
                    println!("{r}  <->  {s}");
                }
            }
            Ok(0)
        }
        Commands::Batch {
            folder,
            video_dir,
            subtitle_dir,
            pair,
            recursive,
            output_dir,
            engine,
            encoding,
            lang,
            output_encoding,
            suffix,
            prefix,
            no_prefix,
            embedded_subtitles,
            no_embedded_subtitles,
            skip_processed,
            no_skip_processed,
            mark_processed,
            no_mark_processed,
            continue_on_error,
            repair,
            strip_hi,
            save_mode,
            save_folder,
            arg,
        } => {
            let (config_path, cfg) = load_config(cli.config_file.as_deref())?;
            handle_batch(
                cli,
                &cfg,
                &config_path,
                folder.clone(),
                video_dir.clone(),
                subtitle_dir.clone(),
                pair,
                *recursive,
                output_dir.as_deref(),
                *engine,
                encoding.as_deref(),
                lang.as_deref(),
                *output_encoding,
                suffix.as_deref(),
                *prefix,
                *no_prefix,
                *embedded_subtitles,
                *no_embedded_subtitles,
                *skip_processed,
                *no_skip_processed,
                *mark_processed,
                *no_mark_processed,
                *continue_on_error,
                *repair,
                *strip_hi,
                *save_mode,
                save_folder.clone(),
                arg,
            )
        }
        Commands::Watch {
            folder,
            recursive,
            interval_secs,
            max_cycles,
            repair,
            strip_hi,
            engine,
            save_mode,
            save_folder,
            continue_on_error,
            arg,
        } => {
            let (config_path, cfg) = load_config(cli.config_file.as_deref())?;
            handle_watch(
                cli,
                &cfg,
                &config_path,
                folder,
                *recursive,
                *interval_secs,
                *max_cycles,
                *repair,
                *strip_hi,
                *engine,
                *save_mode,
                save_folder.clone(),
                *continue_on_error,
                arg,
            )
        }
        Commands::Config { operation } => handle_config(cli, operation.clone()),
        Commands::Engines => {
            let infos: Vec<_> = default_engines().into_iter().map(|e| e.info()).collect();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&infos)?);
            } else {
                for info in infos {
                    println!(
                        "{:<12} [{}] ({}) {}",
                        info.id,
                        if info.available {
                            "available"
                        } else {
                            "missing"
                        },
                        info.stage,
                        info.detail
                    );
                }
            }
            Ok(0)
        }
        Commands::Version => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(0)
        }
    }
}

fn main() {
    let cli = Cli::parse();
    // Accepted legacy logging flags; output stays quiet/plain in this headless build.
    let _ = (&cli.log_level, cli.quiet, cli.verbose, cli.no_color);
    // Map Ctrl-C/SIGINT to the documented 130 exit code (README CLI contract).
    // In `watch` mode, request cooperative cancellation on the first Ctrl-C so
    // any active sync and summary output finish cleanly.
    if let Err(err) = ctrlc::set_handler(|| {
        if WATCH_MODE.load(Ordering::SeqCst) {
            if CANCEL_REQUESTED.swap(true, Ordering::SeqCst) {
                eprintln!("error: interrupted");
                std::process::exit(130);
            }
            return;
        }
        eprintln!("error: interrupted");
        std::process::exit(130);
    }) {
        eprintln!("warning: could not install Ctrl-C handler: {err}");
    }
    let exit_code = match run(&cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            2
        }
    };
    if exit_code != 0 {
        std::process::exit(exit_code);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_generated_subtitle_outputs() {
        for name in [
            "movie.synced.srt",
            "movie.synced.en.srt",
            "movie.synced_2.srt",
            "movie_synced.srt",
            "movie_repaired.srt",
            "movie_repaired_2.srt",
            "movie_retimed.srt",
            "movie_retimed_12.srt",
            "movie_utf8.srt",
            "backup_movie.srt",
            "movie.sup",
            "movie.idx",
        ] {
            assert!(
                is_generated_subtitle_path(Path::new(name)),
                "expected {name} to be skipped"
            );
        }

        for name in [
            "movie.srt",
            "Show_01.en.srt",
            "Show.01.tr.ass",
            "Documentary_2026.srt",
        ] {
            assert!(
                !is_generated_subtitle_path(Path::new(name)),
                "expected {name} NOT to be skipped"
            );
        }
    }

    #[test]
    fn watch_pairing_ignores_generated_outputs_and_keeps_originals() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("film.mkv");
        let original = dir.path().join("film.en.srt");
        let synced = dir.path().join("film.synced.srt");
        let repaired = dir.path().join("film_repaired.srt");
        let retimed = dir.path().join("film_retimed.srt");
        let utf8 = dir.path().join("film_utf8.srt");
        let backup = dir.path().join("backup_film.srt");
        for p in [
            &video, &original, &synced, &repaired, &retimed, &utf8, &backup,
        ] {
            std::fs::write(p, b"data").unwrap();
        }

        let pairs = pair_watch_folder(dir.path(), false, &HashSet::new()).unwrap();
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].0.ends_with("film.mkv"));
        assert!(pairs[0].1.ends_with("film.en.srt"));

        let mut generated = HashSet::new();
        generated.insert(normalized_path_key(&original));
        let pairs_after = pair_watch_folder(dir.path(), false, &generated).unwrap();
        assert!(pairs_after.is_empty());
    }
}
