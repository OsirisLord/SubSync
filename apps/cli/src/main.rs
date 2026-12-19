// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/cli.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Headless CLI (`assy-cli`) reusing the pure-Rust core crates with `--json` output support.

use anyhow::{bail, Context, Result};
use autosubsync_config::{
    effective_raw_config, load_raw_config, parse_config_value, save_raw_config, AppConfig,
    DedupStore,
};
use autosubsync_core::{
    compute_partial_hash, is_subtitle_file, pair_folder, pair_folders, pair_paths, EngineId,
    OutputEncoding, PartialFileHash, SubtitleFormat, SyncOutcome, SyncStatus,
};
use autosubsync_engines::SyncRequest;
use autosubsync_subtitle::convert::convert_to_srt;
use autosubsync_subtitle::encoding::{decode_bytes, encode_text};
use autosubsync_subtitle::shift::shift_subtitle_text;
use autosubsync_synchronization::{
    classify_reference, default_engines, prepare_sync_reference, run_sync,
};
use clap::{ArgAction, Parser, Subcommand, ValueEnum};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::AtomicBool;

#[derive(Parser)]
#[command(
    name = "assy-cli",
    version,
    about = "AutoSubSyncRust headless subtitle synchronization CLI"
)]
struct Cli {
    /// Emit structured JSON on stdout.
    #[arg(long, global = true)]
    json: bool,

    /// Override the user config JSON path.
    #[arg(long, global = true)]
    config_file: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum EngineArg {
    Alass,
    Ffsubsync,
}

impl From<EngineArg> for EngineId {
    fn from(v: EngineArg) -> Self {
        match v {
            EngineArg::Alass => Self::Alass,
            EngineArg::Ffsubsync => Self::Ffsubsync,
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
        #[arg(long)]
        prefix: bool,
        /// Use a matching embedded subtitle stream as the sync reference.
        #[arg(long, conflicts_with = "no_embedded_subtitles")]
        embedded_subtitles: bool,
        /// Do not use embedded subtitle streams.
        #[arg(long, conflicts_with = "embedded_subtitles")]
        no_embedded_subtitles: bool,
        /// Additional arguments forwarded to the selected engine.
        #[arg(long)]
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
    let configured = cfg.sync_tool.trim();
    if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    Ok(Some(EngineId::from_str(configured).with_context(|| {
        format!("invalid sync_tool in config: {configured}")
    })?))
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

#[allow(clippy::too_many_arguments)]
fn compute_output_path(
    input: &Path,
    explicit_output: Option<&Path>,
    output_dir: Option<&Path>,
    cfg: &AppConfig,
    suffix: Option<&str>,
    prefix: bool,
    engine_name: &str,
) -> PathBuf {
    if let Some(path) = explicit_output {
        return path.to_path_buf();
    }
    let effective_suffix = suffix
        .map(str::to_string)
        .or_else(|| (!cfg.custom_suffix.is_empty()).then(|| cfg.custom_suffix.clone()))
        .unwrap_or_else(|| "_synced".into());
    let base = if let Some(dir) = output_dir {
        dir.join(input.file_name().unwrap_or_default())
    } else if cfg.save_mode == autosubsync_core::SaveMode::DestinationFolder {
        match &cfg.destination_folder {
            Some(dir) if !dir.is_empty() => {
                Path::new(dir).join(input.file_name().unwrap_or_default())
            }
            _ => input.to_path_buf(),
        }
    } else {
        input.to_path_buf()
    };
    let mut out = default_out_path(&base, &effective_suffix, None);
    if prefix {
        let file_name = out
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("subtitle.srt")
            .to_string();
        out.set_file_name(format!("{engine_name}_{file_name}"));
    }
    out
}

fn json_value_to_plain(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Re-encode the output subtitle according to the configured policy (ADR-003).
fn apply_output_encoding(input: &Path, output: &Path, mode: &OutputEncoding) -> Result<()> {
    if matches!(mode, OutputEncoding::Disabled) {
        return Ok(());
    }
    let input_raw = std::fs::read(input)?;
    let (_, input_encoding) = decode_bytes(&input_raw, None, None)?;
    let output_raw = std::fs::read(output)?;
    let (output_text, _) = decode_bytes(&output_raw, None, None)?;
    let encoded = encode_text(&output_text, mode, input_encoding);
    std::fs::write(output, encoded)?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_sync(
    cli: &Cli,
    cfg: &AppConfig,
    reference: PathBuf,
    subtitle: PathBuf,
    output: Option<PathBuf>,
    engine: Option<EngineArg>,
    encoding: Option<String>,
    lang: Option<String>,
    output_encoding: Option<OutputEncodingArg>,
    suffix: Option<String>,
    prefix: bool,
    embedded_subtitles: bool,
    no_embedded_subtitles: bool,
    custom_args: Vec<String>,
) -> Result<i32> {
    if !reference.exists() {
        bail!("Reference not found: {}", reference.display());
    }
    if !subtitle.exists() {
        bail!("Subtitle not found: {}", subtitle.display());
    }
    let engine_override = resolve_engine(engine, cfg)?;
    let output_encoding_mode: OutputEncoding = output_encoding
        .map(Into::into)
        .unwrap_or_else(|| cfg.output_encoding.clone());
    let effective_prefix = prefix || cfg.add_tool_prefix;
    let engine_name = engine_override
        .map(|e| e.as_str().to_string())
        .unwrap_or_else(|| cfg.sync_tool.clone());

    let out_path = compute_output_path(
        &subtitle,
        output.as_deref(),
        None,
        cfg,
        suffix.as_deref(),
        effective_prefix,
        &engine_name,
    );
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let embedded_enabled = if embedded_subtitles {
        true
    } else if no_embedded_subtitles {
        false
    } else {
        cfg.auto_extract_embedded_subtitles
    };
    let cancel = AtomicBool::new(false);
    let reference_output_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let prepared = prepare_sync_reference(
        &reference,
        &subtitle,
        reference_output_dir,
        embedded_enabled,
        &cancel,
    );

    let req = SyncRequest {
        reference_kind: classify_reference(&prepared.effective_reference),
        reference_path: prepared.effective_reference.clone(),
        subtitle_path: subtitle.clone(),
        output_path: out_path.clone(),
        encoding_override: encoding.or_else(|| cfg.encoding_override.clone()),
        language_hint: lang.or_else(|| cfg.language_hint.clone()),
        output_encoding: output_encoding_mode.clone(),
        custom_args,
    };
    let outcome = run_sync(&req, engine_override, &cancel, None);
    prepared.cleanup(cfg.keep_extracted_subtitles);

    let ok = matches!(
        outcome.status,
        SyncStatus::Success | SyncStatus::NeedsReview
    );
    if ok {
        if let Err(err) = apply_output_encoding(&subtitle, &out_path, &output_encoding_mode) {
            eprintln!("warning: failed to apply output encoding: {err}");
        }
    }

    if cli.json {
        let value = json!({
            "ok": ok,
            "input": subtitle,
            "reference": reference,
            "output": outcome.output_path,
            "tool": outcome.engine,
            "message": outcome.message,
            "elapsed_ms": outcome.elapsed_ms,
            "cancelled": outcome.status == SyncStatus::Cancelled,
            "needs_review": outcome.status == SyncStatus::NeedsReview,
            "status": outcome.status,
        });
        println!("{}", serde_json::to_string(&value)?);
    } else if ok {
        println!(
            "Synced -> {} ({}ms)",
            outcome.output_path.as_deref().unwrap_or("<none>"),
            outcome.elapsed_ms
        );
        if outcome.status == SyncStatus::NeedsReview {
            eprintln!("warning: Result needs review (low-confidence match)");
        }
    } else {
        eprintln!("Sync failed: {}", outcome.message);
    }
    Ok(if ok { 0 } else { 1 })
}

#[allow(clippy::too_many_arguments)]
fn handle_batch(
    cli: &Cli,
    cfg: &AppConfig,
    config_path: &Path,
    folder: Option<PathBuf>,
    video_dir: Option<PathBuf>,
    subtitle_dir: Option<PathBuf>,
    pair_args: Vec<PathBuf>,
    recursive: bool,
    output_dir: Option<PathBuf>,
    engine: Option<EngineArg>,
    encoding: Option<String>,
    lang: Option<String>,
    output_encoding: Option<OutputEncodingArg>,
    suffix: Option<String>,
    prefix: bool,
    no_prefix: bool,
    embedded_subtitles: bool,
    no_embedded_subtitles: bool,
    skip_processed: bool,
    no_skip_processed: bool,
    mark_processed: bool,
    no_mark_processed: bool,
    continue_on_error: bool,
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

    if let Some(dir) = &output_dir {
        std::fs::create_dir_all(dir)?;
    }

    let total = pairs.len();
    if total == 0 {
        if cli.json {
            println!(
                "{}",
                serde_json::to_string(&json!({
                    "summary": {"total": 0, "ok": 0, "failed": 0, "skipped": 0, "needs_review": 0}
                }))?
            );
        } else {
            println!("No video+subtitle pairs found");
        }
        return Ok(0);
    }

    let engine_override = resolve_engine(engine, cfg)?;
    let output_encoding_mode: OutputEncoding = output_encoding
        .map(Into::into)
        .unwrap_or_else(|| cfg.output_encoding.clone());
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
    let embedded_enabled = if embedded_subtitles {
        true
    } else if no_embedded_subtitles {
        false
    } else {
        cfg.auto_extract_embedded_subtitles
    };
    let engine_name = engine_override
        .map(|e| e.as_str().to_string())
        .unwrap_or_else(|| cfg.sync_tool.clone());
    let effective_prefix = if prefix {
        true
    } else if no_prefix {
        false
    } else {
        cfg.add_tool_prefix
    };

    let data_dir = config_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let mut store = if skip || mark {
        Some(DedupStore::open(data_dir.join("processed_items.ndjson"))?)
    } else {
        None
    };

    let mut ok_count = 0usize;
    let mut failed_count = 0usize;
    let mut skipped_count = 0usize;
    let mut review_count = 0usize;

    for (idx, (reference_str, subtitle_str)) in pairs.iter().enumerate() {
        let index = idx + 1;
        let reference = PathBuf::from(reference_str);
        let subtitle = PathBuf::from(subtitle_str);
        let reference_is_media = !is_subtitle_file(reference_str);

        let mut fingerprint: Option<PartialFileHash> = None;
        if (skip || mark) && reference_is_media {
            match compute_partial_hash(&reference) {
                Ok(hash) => fingerprint = Some(hash),
                Err(err) => eprintln!("warning: could not hash {}: {err}", reference.display()),
            }
        }

        if skip && reference_is_media {
            if let (Some(store_ref), Some(hash)) = (store.as_ref(), fingerprint.as_ref()) {
                if store_ref.contains(hash) {
                    skipped_count += 1;
                    if cli.json {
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
                    continue;
                }
            }
        }

        let out_path = compute_output_path(
            &subtitle,
            None,
            output_dir.as_deref(),
            cfg,
            suffix.as_deref(),
            effective_prefix,
            &engine_name,
        );
        let cancel = AtomicBool::new(false);
        let ref_output_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
        let prepared = prepare_sync_reference(
            &reference,
            &subtitle,
            ref_output_dir,
            embedded_enabled,
            &cancel,
        );
        let req = SyncRequest {
            reference_kind: classify_reference(&prepared.effective_reference),
            reference_path: prepared.effective_reference.clone(),
            subtitle_path: subtitle.clone(),
            output_path: out_path.clone(),
            encoding_override: encoding.clone().or_else(|| cfg.encoding_override.clone()),
            language_hint: lang.clone().or_else(|| cfg.language_hint.clone()),
            output_encoding: output_encoding_mode.clone(),
            custom_args: Vec::new(),
        };
        let outcome = run_sync(&req, engine_override, &cancel, None);
        prepared.cleanup(cfg.keep_extracted_subtitles);

        let ok = matches!(
            outcome.status,
            SyncStatus::Success | SyncStatus::NeedsReview
        );
        let needs_review = outcome.status == SyncStatus::NeedsReview;
        if ok {
            if let Err(err) = apply_output_encoding(&subtitle, &out_path, &output_encoding_mode) {
                eprintln!("warning: failed to apply output encoding: {err}");
            }
            ok_count += 1;
            if needs_review {
                review_count += 1;
            }
            if mark && reference_is_media {
                if let (Some(store_mut), Some(hash)) = (store.as_mut(), fingerprint.as_ref()) {
                    if let Err(err) = store_mut.insert(hash, reference_str) {
                        eprintln!("warning: mark_processed failed: {err}");
                    }
                }
            }
        } else {
            failed_count += 1;
        }

        if cli.json {
            let line = batch_json_line(ok, false, &subtitle, &reference, &outcome, needs_review);
            println!("{}", serde_json::to_string(&line)?);
        } else if ok {
            println!(
                "[{index}/{total}] synced -> {} ({}ms)",
                outcome.output_path.as_deref().unwrap_or("<none>"),
                outcome.elapsed_ms
            );
        } else {
            eprintln!("[{index}/{total}] failed: {}", outcome.message);
        }

        if !ok && !continue_on_error {
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "summary": {
                            "total": total,
                            "ok": ok_count,
                            "failed": failed_count,
                            "skipped": skipped_count,
                            "needs_review": review_count,
                            "aborted": true,
                        }
                    }))?
                );
            } else {
                eprintln!("Aborting batch on first failure (use --continue-on-error)");
            }
            return Ok(1);
        }
    }

    if cli.json {
        println!(
            "{}",
            serde_json::to_string(&json!({
                "summary": {
                    "total": total,
                    "ok": ok_count,
                    "failed": failed_count,
                    "skipped": skipped_count,
                    "needs_review": review_count,
                }
            }))?
        );
    } else {
        println!(
            "Batch complete: {ok_count}/{total} ok, {failed_count} failed, {skipped_count} skipped"
        );
        if review_count > 0 {
            eprintln!("warning: {review_count} result(s) need review (low-confidence match)");
        }
    }
    Ok(if failed_count == 0 { 0 } else { 1 })
}

fn batch_json_line(
    ok: bool,
    skipped: bool,
    subtitle: &Path,
    reference: &Path,
    outcome: &SyncOutcome,
    needs_review: bool,
) -> Value {
    json!({
        "ok": ok,
        "skipped": skipped,
        "input": subtitle,
        "reference": reference,
        "output": outcome.output_path,
        "tool": outcome.engine,
        "message": outcome.message,
        "elapsed_ms": outcome.elapsed_ms,
        "needs_review": needs_review,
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
                    println!("{key} = {}", json_value_to_plain(&effective[key]));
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
            let mut raw = load_raw_config(&path)?;
            let parsed = parse_config_value(&value);
            raw.insert(key.clone(), parsed.clone());
            save_raw_config(&path, &raw)?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({"ok": true, "key": key, "value": parsed}))?
                );
            } else {
                eprintln!(
                    "Set {key} = {} in {}",
                    json_value_to_plain(&parsed),
                    path.display()
                );
            }
        }
        ConfigOperation::Unset { key } => {
            let mut raw = load_raw_config(&path)?;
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
            embedded_subtitles,
            no_embedded_subtitles,
            arg,
        } => {
            let (_, cfg) = load_config(cli.config_file.as_deref())?;
            handle_sync(
                cli,
                &cfg,
                reference.clone(),
                subtitle.clone(),
                output.clone(),
                *engine,
                encoding.clone(),
                lang.clone(),
                *output_encoding,
                suffix.clone(),
                *prefix,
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
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let fmt = SubtitleFormat::from_path(subtitle)
                .with_context(|| format!("Unsupported subtitle format: {}", subtitle.display()))?;
            let raw = std::fs::read(subtitle)?;
            let (text, in_enc) = decode_bytes(&raw, encoding.as_deref(), lang.as_deref())?;
            let shifted = shift_subtitle_text(&text, fmt, *offset_ms)?;
            let suffix = if *offset_ms >= 0 {
                format!("_+{offset_ms}ms")
            } else {
                format!("_{offset_ms}ms")
            };
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, &suffix, None));
            std::fs::write(
                &out_path,
                encode_text(&shifted, &(*output_encoding).into(), in_enc),
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "ok": true,
                        "input": subtitle,
                        "output": out_path,
                        "milliseconds": offset_ms,
                        "message": "shifted",
                    }))?
                );
            } else {
                println!("Shifted {offset_ms:+} ms -> {}", out_path.display());
            }
            Ok(0)
        }
        Commands::Convert {
            subtitle,
            output,
            encoding,
            lang,
            output_encoding,
        } => {
            if !subtitle.exists() {
                bail!("Subtitle not found: {}", subtitle.display());
            }
            let fmt = SubtitleFormat::from_path(subtitle)
                .with_context(|| format!("Unsupported subtitle format: {}", subtitle.display()))?;
            let raw = std::fs::read(subtitle)?;
            let (text, in_enc) = decode_bytes(&raw, encoding.as_deref(), lang.as_deref())?;
            let srt = convert_to_srt(&text, fmt)?;
            let out_path = output
                .clone()
                .unwrap_or_else(|| default_out_path(subtitle, "", Some("srt")));
            std::fs::write(
                &out_path,
                encode_text(&srt, &(*output_encoding).into(), in_enc),
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::to_string(&json!({
                        "ok": true,
                        "input": subtitle,
                        "output": out_path,
                    }))?
                );
            } else {
                println!("Converted -> {}", out_path.display());
            }
            Ok(0)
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
        } => {
            let (config_path, cfg) = load_config(cli.config_file.as_deref())?;
            handle_batch(
                cli,
                &cfg,
                &config_path,
                folder.clone(),
                video_dir.clone(),
                subtitle_dir.clone(),
                pair.clone(),
                *recursive,
                output_dir.clone(),
                *engine,
                encoding.clone(),
                lang.clone(),
                *output_encoding,
                suffix.clone(),
                *prefix,
                *no_prefix,
                *embedded_subtitles,
                *no_embedded_subtitles,
                *skip_processed,
                *no_skip_processed,
                *mark_processed,
                *no_mark_processed,
                *continue_on_error,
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
    // Map Ctrl-C/SIGINT to the documented 130 exit code (README CLI contract).
    if let Err(err) = ctrlc::set_handler(|| {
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
