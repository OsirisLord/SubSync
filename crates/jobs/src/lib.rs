// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — shared sync/shift/convert job orchestration for CLI and desktop

//! Shared job orchestration used by both `subsync-cli` and `subsync-desktop`.
//!
//! Centralizes legacy-compatible output-path selection, backup-before-overwrite,
//! synchronization execution, post-sync encoding normalization, manual shifts,
//! and SRT conversion so the CLI and GUI cannot drift apart.

use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use subsync_config::AppConfig;
use subsync_core::{
    EngineId, OutputEncoding, ProgressEvent, ReferenceKind, SaveMode, SyncOutcome, SyncStatus,
};
use subsync_engines::{
    build_alass_args, build_ffsubsync_args, split_extra_tokens, AlassOptions, FfsubsyncOptions,
    SyncRequest,
};
use subsync_platform::user_desktop_dir;
use subsync_subtitle::convert::convert_to_srt;
use subsync_subtitle::encoding::{decode_bytes, encode_text};
use subsync_subtitle::shift::shift_subtitle_text;
use subsync_synchronization::{
    classify_reference, prepare_sync_reference, run_sync, ReferenceOptions,
};
use thiserror::Error;

/// Errors raised by shared job helpers.
#[derive(Debug, Error)]
pub enum JobError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Subtitle error: {0}")]
    Subtitle(#[from] subsync_subtitle::SubtitleError),
    #[error("Media error: {0}")]
    Media(#[from] subsync_synchronization::subsync_media::MediaError),
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("File not found: {0}")]
    NotFound(String),
    #[error("Unsupported subtitle format: {0}")]
    UnsupportedFormat(String),
    #[error("Conversion failed for {0}")]
    ConversionFailed(String),
    #[error("Operation cancelled")]
    Cancelled,
}

/// Options controlling where a synchronized subtitle is written.
#[derive(Debug, Clone, Default)]
pub struct OutputPathOptions<'a> {
    /// Explicit output file path; bypasses all naming rules.
    pub explicit_output: Option<&'a Path>,
    /// Batch output directory override.
    pub output_dir: Option<&'a Path>,
    /// Override `AppConfig::custom_suffix`.
    pub suffix: Option<&'a str>,
    /// Override `AppConfig::add_tool_prefix`.
    pub add_tool_prefix: Option<bool>,
    /// Tool name used when prefixing the output filename.
    pub engine_name: Option<&'a str>,
    /// Override the configured save mode.
    pub save_mode: Option<SaveMode>,
    /// Override the configured destination folder.
    pub destination_folder: Option<&'a str>,
    /// The input subtitle was converted to SRT before syncing, so the output
    /// extension must be `.srt` even in overwrite mode (legacy parity).
    pub subtitle_was_converted: bool,
}

/// Return a non-colliding path by appending `_2`, `_3`, ... before the extension.
#[must_use]
pub fn pick_unique_path(base_path: &Path) -> PathBuf {
    if !base_path.exists() {
        return base_path.to_path_buf();
    }
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = base_path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, |e| format!(".{e}"));
    let mut counter = 2u32;
    loop {
        let candidate = parent.join(format!("{stem}_{counter}{ext}"));
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

/// Compute the legacy-compatible output path for a sync operation.
#[must_use]
pub fn compute_output_path(
    reference: Option<&Path>,
    subtitle: &Path,
    cfg: &AppConfig,
    options: &OutputPathOptions<'_>,
) -> PathBuf {
    if let Some(explicit) = options.explicit_output {
        return explicit.to_path_buf();
    }

    let save_mode = options.save_mode.unwrap_or(cfg.save_mode);
    let tool = options
        .engine_name
        .filter(|name| !name.is_empty())
        .unwrap_or(if cfg.sync_tool.is_empty() {
            "ffsubsync"
        } else {
            cfg.sync_tool.as_str()
        });
    let add_prefix = options.add_tool_prefix.unwrap_or(cfg.add_tool_prefix);
    let prefix = if add_prefix {
        format!("{tool}_")
    } else {
        String::new()
    };
    let suffix = options.suffix.unwrap_or(cfg.custom_suffix.as_str());

    let sub_dir = subtitle.parent().unwrap_or_else(|| Path::new("."));
    let sub_file = subtitle
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("subtitle");
    let sub_stem = subtitle
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let sub_ext = if options.subtitle_was_converted {
        ".srt".to_string()
    } else {
        subtitle
            .extension()
            .and_then(|e| e.to_str())
            .map_or_else(String::new, |e| format!(".{e}"))
    };

    let ref_dir = reference
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(sub_dir);
    let ref_stem = reference
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .unwrap_or(sub_stem);

    if let Some(dir) = options.output_dir {
        let out = dir.join(format!("{prefix}{sub_stem}{suffix}{sub_ext}"));
        return pick_unique_path(&out);
    }

    let (out_dir, out_name, allow_overwrite) = match save_mode {
        SaveMode::SameFolder => (
            sub_dir.to_path_buf(),
            format!("{prefix}{sub_stem}{suffix}{sub_ext}"),
            false,
        ),
        SaveMode::OverwriteInput => {
            if suffix.is_empty() {
                let name = if options.subtitle_was_converted {
                    format!("{sub_stem}{sub_ext}")
                } else {
                    sub_file.to_string()
                };
                (sub_dir.to_path_buf(), name, true)
            } else {
                (
                    sub_dir.to_path_buf(),
                    format!("{sub_stem}{suffix}{sub_ext}"),
                    true,
                )
            }
        }
        SaveMode::NextToVideo => (
            ref_dir.to_path_buf(),
            format!("{prefix}{sub_stem}{suffix}{sub_ext}"),
            false,
        ),
        SaveMode::NextToVideoSameName => (
            ref_dir.to_path_buf(),
            format!("{ref_stem}{suffix}{sub_ext}"),
            true,
        ),
        SaveMode::Desktop => {
            let dir = user_desktop_dir().unwrap_or_else(|| sub_dir.to_path_buf());
            (dir, format!("{prefix}{sub_stem}{suffix}{sub_ext}"), false)
        }
        SaveMode::DestinationFolder => {
            let configured = options
                .destination_folder
                .map(str::to_string)
                .or_else(|| cfg.destination_folder.clone());
            let dir = configured
                .filter(|dir| !dir.is_empty() && Path::new(dir).is_dir())
                .map_or_else(|| sub_dir.to_path_buf(), PathBuf::from);
            // Legacy destination-folder mode ignores custom suffix.
            (dir, format!("{prefix}{sub_stem}{sub_ext}"), false)
        }
    };

    let candidate = out_dir.join(out_name);
    if allow_overwrite {
        candidate
    } else {
        pick_unique_path(&candidate)
    }
}

/// Copy an existing subtitle to `backup_<stem>.ext` (`_2`, `_3`, ...) before overwriting.
pub fn backup_existing(path: &Path) -> Result<Option<PathBuf>, JobError> {
    if !path.exists() {
        return Ok(None);
    }
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, |e| format!(".{e}"));
    let mut candidate = parent.join(format!("backup_{stem}{ext}"));
    let mut counter = 2u32;
    while candidate.exists() {
        candidate = parent.join(format!("backup_{stem}_{counter}{ext}"));
        counter += 1;
    }
    std::fs::copy(path, &candidate)?;
    Ok(Some(candidate))
}

/// Re-encode the output subtitle according to the configured policy (ADR-003).
pub fn apply_output_encoding(
    input: &Path,
    output: &Path,
    mode: &OutputEncoding,
) -> Result<(), JobError> {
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

/// Resolve the configured default engine (`sync_tool`), treating `auto`/blank as automatic.
pub fn configured_engine(cfg: &AppConfig) -> Result<Option<EngineId>, JobError> {
    let configured = cfg.sync_tool.trim();
    if configured.is_empty() || configured.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    EngineId::from_str(configured)
        .map(Some)
        .map_err(|err| JobError::InvalidConfig(format!("invalid sync_tool: {err}")))
}

/// Subtitle extensions the legacy app treats as subtitle files (upstream `constants.py`).
pub const SUBTITLE_EXTENSIONS: &[&str] = &[
    "srt", "vtt", "sbv", "sub", "ass", "ssa", "dfxp", "ttml", "itt", "stl", "idx", "smi",
];

/// Subtitle input formats each engine can read natively (upstream `supported_formats`).
/// Anything else among [`SUBTITLE_EXTENSIONS`] is converted to SRT before syncing.
#[must_use]
pub fn engine_supported_subtitle_exts(engine: EngineId) -> &'static [&'static str] {
    match engine {
        EngineId::Alass => &["srt", "ass", "ssa", "sub", "idx"],
        EngineId::Ffsubsync => &["srt", "ass", "ssa", "vtt"],
        EngineId::Lapse => &[
            "srt", "ass", "ssa", "vtt", "sbv", "ttml", "dfxp", "smi", "sub", "idx",
        ],
        EngineId::Autosubsync => &["srt"],
    }
}

/// Legacy gate: convert only when the extension IS a subtitle extension but is
/// not natively supported by the selected engine (upstream `run_sync`).
#[must_use]
pub fn subtitle_needs_conversion(path: &Path, engine: EngineId) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase);
    SUBTITLE_EXTENSIONS.contains(&ext.as_str())
        && !engine_supported_subtitle_exts(engine).contains(&ext.as_str())
}

/// Convert `source` to SRT inside `temp_dir`, never overwriting existing files.
/// Returns the created path plus human-readable log lines (legacy parity).
pub fn convert_subtitle_to_srt(
    source: &Path,
    temp_dir: &Path,
    progress: Option<&Sender<ProgressEvent>>,
) -> Result<PathBuf, JobError> {
    let format = subsync_core::SubtitleFormat::from_path(source)
        .ok_or_else(|| JobError::UnsupportedFormat(source.display().to_string()))?;
    let raw = std::fs::read(source)?;
    let (text, _encoding) = decode_bytes(&raw, None, None)?;
    let srt = convert_to_srt(&text, format)?;
    let stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let target = pick_unique_path(&temp_dir.join(format!("{stem}.srt")));
    std::fs::create_dir_all(temp_dir)?;
    std::fs::write(&target, srt.as_bytes())?;
    if let Some(tx) = progress {
        let _ = tx.send(ProgressEvent::Log {
            line: format!("Converted {} to SRT for synchronization", source.display()),
        });
    }
    Ok(target)
}

/// Map legacy `alass_*` config values onto the argument builder input.
#[must_use]
pub fn alass_options_from_config(cfg: &AppConfig) -> AlassOptions {
    AlassOptions {
        disable_fps_guessing: cfg.alass_disable_fps_guessing,
        disable_speed_optimization: cfg.alass_disable_speed_optimization,
        split_penalty: cfg.alass_split_penalty,
        allow_negative_timestamps: cfg.alass_allow_negative_timestamps,
        interval: cfg.alass_interval,
        sub_fps_inc: cfg.alass_sub_fps_inc.clone(),
    }
}

/// Map legacy `ffsubsync_*` config values onto the argument builder input.
#[must_use]
pub fn ffsubsync_options_from_config(cfg: &AppConfig) -> FfsubsyncOptions {
    FfsubsyncOptions {
        dont_fix_framerate: cfg.ffsubsync_dont_fix_framerate,
        use_golden_section: cfg.ffsubsync_use_golden_section,
        use_pgs_subtitles: cfg.ffsubsync_use_pgs_subtitles,
        multi_segment_sync: cfg.ffsubsync_multi_segment_sync,
        split_penalty: cfg.ffsubsync_split_penalty,
        vad: cfg.ffsubsync_vad.clone(),
        skip_sync_on_low_quality: cfg.ffsubsync_skip_sync_on_low_quality,
        quality_max_offset_seconds: cfg.ffsubsync_quality_max_offset_seconds,
        max_offset_seconds: cfg.ffsubsync_max_offset_seconds,
        segment_count: cfg.ffsubsync_segment_count,
        skip_intro_outro: cfg.ffsubsync_skip_intro_outro,
        audio_track: cfg.ffsubsync_audio_track,
        max_duration_seconds: cfg.ffsubsync_max_duration_seconds,
        strict: cfg.ffsubsync_strict,
    }
}

/// Build the full engine argument list from config, mirroring upstream
/// `build_cmd`: built-in options first (extras suppress overridden flags),
/// `<tool>_arguments` extras plus caller extras appended last.
#[must_use]
pub fn build_engine_custom_args(
    cfg: &AppConfig,
    engine: EngineId,
    caller_extra: &[String],
) -> Vec<String> {
    let mut extra = split_extra_tokens(cfg.engine_arguments(engine.as_str()));
    extra.extend(caller_extra.iter().cloned());
    match engine {
        EngineId::Alass => {
            let built = build_alass_args(&alass_options_from_config(cfg), &extra);
            for warning in &built.warnings {
                eprintln!("warning: {warning}");
            }
            built.args
        }
        EngineId::Ffsubsync => {
            let built = build_ffsubsync_args(&ffsubsync_options_from_config(cfg), &extra);
            for warning in &built.warnings {
                eprintln!("warning: {warning}");
            }
            built.args
        }
        // LAPSE / AutoSubSync engines are not compiled yet (Stage 3/4 of
        // ADR-002); forward the raw extra tokens like upstream does.
        EngineId::Lapse | EngineId::Autosubsync => extra,
    }
}

/// Validate that both sync inputs exist and are readable (upstream `run_sync` gates).
pub fn validate_sync_inputs(reference: &Path, subtitle: &Path) -> Result<(), JobError> {
    let ref_missing = !reference.exists();
    let sub_missing = !subtitle.exists();
    if ref_missing && sub_missing {
        return Err(JobError::NotFound(format!(
            "Reference and subtitle files do not exist: {} / {}",
            reference.display(),
            subtitle.display()
        )));
    }
    if ref_missing {
        return Err(JobError::NotFound(format!(
            "Reference file does not exist: {}",
            reference.display()
        )));
    }
    if sub_missing {
        return Err(JobError::NotFound(format!(
            "Subtitle file does not exist: {}",
            subtitle.display()
        )));
    }
    for (role, path) in [("reference", reference), ("subtitle", subtitle)] {
        if std::fs::File::open(path).is_err() {
            return Err(JobError::InvalidConfig(format!(
                "Could not access {role} file: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

/// Options for a single end-to-end sync operation.
#[derive(Debug, Clone, Default)]
pub struct SyncJobOptions {
    pub explicit_output: Option<PathBuf>,
    pub output_dir: Option<PathBuf>,
    pub suffix: Option<String>,
    pub add_tool_prefix: Option<bool>,
    pub save_mode: Option<SaveMode>,
    pub destination_folder: Option<String>,
    pub encoding_override: Option<String>,
    pub language_hint: Option<String>,
    pub output_encoding: Option<OutputEncoding>,
    pub embedded_subtitles: Option<bool>,
    pub custom_args: Vec<String>,
}

/// Result of a single sync job.
#[derive(Debug, Clone)]
pub struct SyncJobResult {
    pub outcome: SyncOutcome,
    pub output_path: PathBuf,
    pub needs_review: bool,
}

impl SyncJobResult {
    #[must_use]
    pub fn ok(&self) -> bool {
        matches!(
            self.outcome.status,
            SyncStatus::Success | SyncStatus::NeedsReview
        )
    }
}

/// Run one complete sync job: validate inputs, pre-convert subtitle formats the
/// engine cannot read and audio-only references, resolve the output path, back
/// up if needed, optionally use an embedded reference, run the engine, clean up
/// temporaries, and normalize output encoding. Mirrors upstream `run_sync` gates.
pub fn execute_sync(
    cfg: &AppConfig,
    reference: &Path,
    subtitle: &Path,
    engine_override: Option<EngineId>,
    opts: &SyncJobOptions,
    cancel: &AtomicBool,
    progress: Option<&Sender<ProgressEvent>>,
) -> Result<SyncJobResult, JobError> {
    validate_sync_inputs(reference, subtitle)?;

    let output_encoding = opts
        .output_encoding
        .clone()
        .unwrap_or_else(|| cfg.output_encoding.clone());
    let engine_id = match engine_override {
        Some(engine) => Some(engine),
        None => configured_engine(cfg)?,
    };
    let engine_for_gates = engine_id.unwrap_or(EngineId::Ffsubsync);
    let engine_name = engine_id.map_or_else(
        || {
            if cfg.sync_tool.is_empty() {
                "ffsubsync".into()
            } else {
                cfg.sync_tool.clone()
            }
        },
        |e| e.as_str().to_string(),
    );

    // Conversion temp directory: next to an explicit output when given,
    // otherwise next to the input subtitle (upstream parity).
    let conversion_dir = opts
        .explicit_output
        .as_deref()
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .map_or_else(
            || {
                subtitle
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf()
            },
            Path::to_path_buf,
        );

    // (path, keep_after_run) — kept files are never deleted (legacy flags).
    let mut converted_temp_files: Vec<(PathBuf, bool)> = Vec::new();

    // Pre-run subtitle conversion for formats the engine cannot read natively.
    let effective_subtitle;
    let mut subtitle_was_converted = false;
    if subtitle_needs_conversion(subtitle, engine_for_gates) {
        let converted = convert_subtitle_to_srt(subtitle, &conversion_dir, progress)
            .map_err(|err| JobError::ConversionFailed(format!("{}: {err}", subtitle.display())))?;
        effective_subtitle = converted;
        subtitle_was_converted = true;
        converted_temp_files.push((effective_subtitle.clone(), cfg.keep_converted_subtitles));
    } else {
        effective_subtitle = subtitle.to_path_buf();
    }

    // Audio-only references are wrapped into an audio-only .mp4 next to them
    // (remux first, AAC re-encode fallback) because sync tools expect a container.
    let mut effective_reference = reference.to_path_buf();
    if classify_reference(&effective_reference) == ReferenceKind::Audio {
        if let Some(tx) = progress {
            let _ = tx.send(ProgressEvent::Log {
                line: format!(
                    "Converting audio reference {} to MP4...",
                    effective_reference.display()
                ),
            });
        }
        let target = pick_unique_path(&effective_reference.with_extension("mp4"));
        let converted = subsync_synchronization::subsync_media::convert_audio_to_mp4_cancellable(
            &effective_reference,
            &target,
            cancel,
        );
        match converted {
            Ok(Some(path)) => {
                effective_reference = path;
                converted_temp_files
                    .push((effective_reference.clone(), cfg.keep_converted_audio_files));
            }
            Ok(None) => return Err(JobError::Cancelled),
            Err(err) => {
                return Err(JobError::ConversionFailed(reference.display().to_string()))
                    .inspect_err(|_| {
                        if let Some(tx) = progress {
                            let _ = tx.send(ProgressEvent::Log {
                                line: format!("Audio conversion failed: {err}"),
                            });
                        }
                    });
            }
        }
    }

    // Reference subtitle conversion when the engine cannot read it natively.
    if subtitle_needs_conversion(&effective_reference, engine_for_gates) {
        let converted = convert_subtitle_to_srt(&effective_reference, &conversion_dir, progress)
            .map_err(|err| {
                JobError::ConversionFailed(format!("{}: {err}", effective_reference.display()))
            })?;
        effective_reference.clone_from(&converted);
        converted_temp_files.push((converted, cfg.keep_converted_subtitles));
    }

    let out_path = compute_output_path(
        Some(reference),
        subtitle,
        cfg,
        &OutputPathOptions {
            explicit_output: opts.explicit_output.as_deref(),
            output_dir: opts.output_dir.as_deref(),
            suffix: opts.suffix.as_deref(),
            add_tool_prefix: opts.add_tool_prefix,
            engine_name: Some(&engine_name),
            save_mode: opts.save_mode,
            destination_folder: opts.destination_folder.as_deref(),
            subtitle_was_converted,
        },
    );
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if out_path.exists() && cfg.backup_before_overwrite {
        let _ = backup_existing(&out_path);
    }

    let ref_output_dir = out_path.parent().unwrap_or_else(|| Path::new("."));
    let configured_check = match engine_name.trim().to_ascii_lowercase().as_str() {
        "alass" => cfg.alass_check_video_for_subtitles,
        "autosubsync" => cfg.autosubsync_check_video_for_subtitles,
        // ffsubsync has no embedded-subtitle check option upstream; lapse is
        // excluded inside `should_extract_subtitles`.
        _ => false,
    };
    let ref_options = ReferenceOptions {
        tool: &engine_name,
        tool_check: configured_check,
        override_enabled: opts.embedded_subtitles,
        keep_extracted: cfg.keep_extracted_subtitles,
        sync_extracted_tracks_against_audio: cfg.sync_extracted_tracks_against_audio,
        progress,
    };
    let prepared = prepare_sync_reference(
        &effective_reference,
        &effective_subtitle,
        ref_output_dir,
        &ref_options,
        cancel,
    );

    // Legacy engine argument builder: config-driven options first, extras last.
    let custom_args = build_engine_custom_args(cfg, engine_for_gates, &opts.custom_args);

    let req = SyncRequest {
        reference_kind: classify_reference(&prepared.effective_reference),
        reference_path: prepared.effective_reference.clone(),
        subtitle_path: effective_subtitle,
        output_path: out_path.clone(),
        encoding_override: opts
            .encoding_override
            .clone()
            .or_else(|| cfg.encoding_override.clone()),
        language_hint: opts
            .language_hint
            .clone()
            .or_else(|| cfg.language_hint.clone()),
        output_encoding: output_encoding.clone(),
        custom_args,
    };
    let outcome = run_sync(&req, engine_id, cancel, progress);
    prepared.cleanup(cfg.keep_extracted_subtitles);

    // Remove converted temporaries unless the keep flags say otherwise
    // (upstream `finally` block cleanup).
    for (path, keep) in &converted_temp_files {
        if !keep {
            let _ = std::fs::remove_file(path);
        }
    }

    let ok = matches!(
        outcome.status,
        SyncStatus::Success | SyncStatus::NeedsReview
    );
    if ok {
        if let Err(err) = apply_output_encoding(subtitle, &out_path, &output_encoding) {
            eprintln!("warning: failed to apply output encoding: {err}");
        }
    }
    let needs_review = outcome.status == SyncStatus::NeedsReview;
    Ok(SyncJobResult {
        outcome,
        output_path: out_path,
        needs_review,
    })
}

/// Compute the manual-shift output path following legacy GUI save-location rules.
#[must_use]
pub fn manual_shift_output_path(
    cfg: &AppConfig,
    subtitle: &Path,
    offset_ms: i64,
    add_ms_prefix: bool,
    save_mode: Option<SaveMode>,
    destination_folder: Option<&str>,
) -> PathBuf {
    let prefix = if add_ms_prefix {
        if offset_ms >= 0 {
            format!("+{offset_ms}ms_")
        } else {
            format!("{offset_ms}ms_")
        }
    } else {
        String::new()
    };
    let dir = subtitle.parent().unwrap_or_else(|| Path::new("."));
    let file_name = subtitle
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("subtitle.srt");
    let mode = save_mode.unwrap_or(cfg.manual_save_mode);
    match mode {
        SaveMode::OverwriteInput => subtitle.to_path_buf(),
        SaveMode::Desktop => user_desktop_dir()
            .unwrap_or_else(|| dir.to_path_buf())
            .join(format!("{prefix}{file_name}")),
        SaveMode::DestinationFolder => {
            let configured = destination_folder
                .map(str::to_string)
                .or_else(|| cfg.manual_destination_folder.clone());
            let out_dir = configured
                .filter(|d| !d.is_empty() && Path::new(d).is_dir())
                .map_or_else(|| dir.to_path_buf(), PathBuf::from);
            out_dir.join(format!("{prefix}{file_name}"))
        }
        _ => dir.join(format!("{prefix}{file_name}")),
    }
}

/// Options for text-level subtitle file jobs.
#[derive(Debug, Clone, Default)]
pub struct TextJobOptions {
    pub encoding_override: Option<String>,
    pub language_hint: Option<String>,
    pub output_encoding: Option<OutputEncoding>,
}

/// Result of a shift or convert file job.
#[derive(Debug, Clone)]
pub struct TextJobResult {
    pub input_path: PathBuf,
    pub output_path: PathBuf,
    pub message: String,
}

/// Shift a subtitle file and write it to `output_path`.
pub fn shift_file(
    cfg: &AppConfig,
    subtitle: &Path,
    offset_ms: i64,
    output_path: &Path,
    opts: &TextJobOptions,
) -> Result<TextJobResult, JobError> {
    if !subtitle.exists() {
        return Err(JobError::NotFound(format!(
            "Subtitle not found: {}",
            subtitle.display()
        )));
    }
    let format = subsync_core::SubtitleFormat::from_path(subtitle)
        .ok_or_else(|| JobError::UnsupportedFormat(subtitle.display().to_string()))?;
    let raw = std::fs::read(subtitle)?;
    let enc_override = opts
        .encoding_override
        .clone()
        .or_else(|| cfg.encoding_override.clone());
    let lang = opts
        .language_hint
        .clone()
        .or_else(|| cfg.language_hint.clone());
    let (text, in_enc) = decode_bytes(&raw, enc_override.as_deref(), lang.as_deref())?;
    let shifted = shift_subtitle_text(&text, format, offset_ms)?;
    let mode = opts
        .output_encoding
        .clone()
        .unwrap_or_else(|| cfg.output_encoding.clone());
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if output_path.exists() && cfg.backup_before_overwrite && output_path != subtitle {
        let _ = backup_existing(output_path);
    }
    std::fs::write(output_path, encode_text(&shifted, &mode, in_enc))?;
    Ok(TextJobResult {
        input_path: subtitle.to_path_buf(),
        output_path: output_path.to_path_buf(),
        message: format!("shifted {offset_ms:+} ms"),
    })
}

/// Convert a subtitle file to SRT at `output_path`.
pub fn convert_file(
    cfg: &AppConfig,
    subtitle: &Path,
    output_path: &Path,
    opts: &TextJobOptions,
) -> Result<TextJobResult, JobError> {
    if !subtitle.exists() {
        return Err(JobError::NotFound(format!(
            "Subtitle not found: {}",
            subtitle.display()
        )));
    }
    let format = subsync_core::SubtitleFormat::from_path(subtitle)
        .ok_or_else(|| JobError::UnsupportedFormat(subtitle.display().to_string()))?;
    let raw = std::fs::read(subtitle)?;
    let enc_override = opts
        .encoding_override
        .clone()
        .or_else(|| cfg.encoding_override.clone());
    let lang = opts
        .language_hint
        .clone()
        .or_else(|| cfg.language_hint.clone());
    let (text, in_enc) = decode_bytes(&raw, enc_override.as_deref(), lang.as_deref())?;
    let srt = convert_to_srt(&text, format)?;
    let mode = opts
        .output_encoding
        .clone()
        .unwrap_or_else(|| cfg.output_encoding.clone());
    if let Some(parent) = output_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if output_path.exists() && cfg.backup_before_overwrite && output_path != subtitle {
        let _ = backup_existing(output_path);
    }
    std::fs::write(output_path, encode_text(&srt, &mode, in_enc))?;
    Ok(TextJobResult {
        input_path: subtitle.to_path_buf(),
        output_path: output_path.to_path_buf(),
        message: "converted to SRT".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> AppConfig {
        AppConfig {
            add_tool_prefix: false,
            custom_suffix: String::new(),
            ..Default::default()
        }
    }

    #[test]
    fn unique_path_sequence_matches_legacy() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("movie.srt");
        assert_eq!(pick_unique_path(&base), base);
        std::fs::write(&base, b"a").unwrap();
        let second = pick_unique_path(&base);
        assert_eq!(second, dir.path().join("movie_2.srt"));
        std::fs::write(&second, b"b").unwrap();
        assert_eq!(pick_unique_path(&base), dir.path().join("movie_3.srt"));
    }

    #[test]
    fn same_folder_mode_leaves_existing_input_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("movie.srt");
        std::fs::write(&sub, b"x").unwrap();
        let out = compute_output_path(None, &sub, &cfg(), &OutputPathOptions::default());
        assert_eq!(out, dir.path().join("movie_2.srt"));

        let mut with_suffix = cfg();
        with_suffix.custom_suffix = "_en".into();
        let out = compute_output_path(None, &sub, &with_suffix, &OutputPathOptions::default());
        assert_eq!(out, dir.path().join("movie_en.srt"));
    }

    #[test]
    fn next_to_video_and_same_name_modes_follow_reference() {
        let dir = tempfile::tempdir().unwrap();
        let video_dir = dir.path().join("videos");
        let sub_dir = dir.path().join("subs");
        std::fs::create_dir_all(&video_dir).unwrap();
        std::fs::create_dir_all(&sub_dir).unwrap();
        let video = video_dir.join("Show.01.mkv");
        let sub = sub_dir.join("Show.01.tr.srt");

        let mut c = cfg();
        c.save_mode = SaveMode::NextToVideo;
        c.custom_suffix = "_sync".into();
        let out = compute_output_path(Some(&video), &sub, &c, &OutputPathOptions::default());
        assert_eq!(out, video_dir.join("Show.01.tr_sync.srt"));

        c.save_mode = SaveMode::NextToVideoSameName;
        let out = compute_output_path(Some(&video), &sub, &c, &OutputPathOptions::default());
        assert_eq!(out, video_dir.join("Show.01_sync.srt"));

        c.save_mode = SaveMode::OverwriteInput;
        let out = compute_output_path(Some(&video), &sub, &c, &OutputPathOptions::default());
        assert_eq!(out, sub_dir.join("Show.01.tr_sync.srt"));
    }

    #[test]
    fn tool_prefix_and_destination_folder_behavior() {
        let dir = tempfile::tempdir().unwrap();
        let sub_dir = dir.path().join("in");
        let dest = dir.path().join("out");
        std::fs::create_dir_all(&sub_dir).unwrap();
        std::fs::create_dir_all(&dest).unwrap();
        let sub = sub_dir.join("episode.srt");
        let mut c = cfg();
        c.save_mode = SaveMode::DestinationFolder;
        c.destination_folder = Some(dest.to_string_lossy().into_owned());
        c.add_tool_prefix = true;
        c.custom_suffix = "_ignored".into();
        c.sync_tool = "alass".into();
        let out = compute_output_path(None, &sub, &c, &OutputPathOptions::default());
        assert_eq!(out, dest.join("alass_episode.srt"));
    }

    #[test]
    fn backup_existing_numbers_copies() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("movie.srt");
        std::fs::write(&target, b"new").unwrap();
        let first = backup_existing(&target).unwrap().unwrap();
        assert!(first.ends_with("backup_movie.srt"));
        let second = backup_existing(&target).unwrap().unwrap();
        assert!(second.ends_with("backup_movie_2.srt"));
    }

    #[test]
    fn shift_and_convert_respect_output_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("sample.srt");
        std::fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/sample.srt"),
            &input,
        )
        .unwrap();
        let out = dir.path().join("shifted.srt");
        let opts = TextJobOptions {
            output_encoding: Some(OutputEncoding::Utf8),
            ..Default::default()
        };
        let res = shift_file(&cfg(), &input, 500, &out, &opts).unwrap();
        assert_eq!(res.output_path, out);
        let bytes = std::fs::read(&out).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.contains("00:00:01,500 --> 00:00:05,000"));
    }

    #[test]
    fn converted_subtitle_forces_srt_output_extension() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("movie.ttml");
        std::fs::write(&sub, b"<tt/>").unwrap();
        let options = OutputPathOptions {
            subtitle_was_converted: true,
            ..OutputPathOptions::default()
        };
        let out = compute_output_path(None, &sub, &cfg(), &options);
        assert_eq!(out, dir.path().join("movie.srt"));

        // Overwrite mode with a converted subtitle also lands on .srt.
        let mut overwrite = cfg();
        overwrite.save_mode = SaveMode::OverwriteInput;
        let out = compute_output_path(None, &sub, &overwrite, &options);
        assert_eq!(out, dir.path().join("movie.srt"));

        // Without conversion the original extension is preserved.
        let out = compute_output_path(None, &sub, &overwrite, &OutputPathOptions::default());
        assert_eq!(out, dir.path().join("movie.ttml"));
    }

    #[test]
    fn conversion_gate_matches_engine_supported_formats() {
        let srt = Path::new("movie.srt");
        let idx = Path::new("movie.idx");
        let ttml = Path::new("movie.ttml");
        let unknown = Path::new("movie.bin");

        // alass reads srt/sub/idx natively but not TTML.
        assert!(!subtitle_needs_conversion(srt, EngineId::Alass));
        assert!(!subtitle_needs_conversion(idx, EngineId::Alass));
        assert!(subtitle_needs_conversion(ttml, EngineId::Alass));

        // ffsubsync (native) supports srt/ass/ssa/vtt upstream; .sub converts.
        assert!(!subtitle_needs_conversion(srt, EngineId::Ffsubsync));
        assert!(subtitle_needs_conversion(
            Path::new("movie.sub"),
            EngineId::Ffsubsync
        ));
        assert!(subtitle_needs_conversion(idx, EngineId::Ffsubsync));

        // Non-subtitle extensions are passed through untouched (upstream gate).
        assert!(!subtitle_needs_conversion(unknown, EngineId::Alass));
        // autosubsync reads only SRT.
        assert!(subtitle_needs_conversion(
            Path::new("movie.ass"),
            EngineId::Autosubsync
        ));
    }

    #[test]
    fn convert_subtitle_to_srt_writes_unique_output() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("clip.sbv");
        std::fs::write(
            &source,
            "0:00:01.000,0:00:02.000\nHello\n\n0:00:03.000,0:00:04.000\nWorld\n",
        )
        .unwrap();
        let converted = convert_subtitle_to_srt(&source, dir.path(), None).unwrap();
        assert_eq!(converted, dir.path().join("clip.srt"));
        let text = std::fs::read_to_string(&converted).unwrap();
        assert!(text.contains("00:00:01,000 --> 00:00:02,000"));

        // A second conversion never overwrites the first result.
        let second = convert_subtitle_to_srt(&source, dir.path(), None).unwrap();
        assert_eq!(second, dir.path().join("clip_2.srt"));
    }

    #[test]
    fn build_engine_custom_args_maps_legacy_config() {
        let c = AppConfig {
            alass_disable_fps_guessing: true,
            alass_split_penalty: 5,
            alass_sub_fps_inc: "23.976".into(),
            alass_arguments: "--extra-flag".into(),
            ..AppConfig::default()
        };
        let args = build_engine_custom_args(&c, EngineId::Alass, &[]);
        assert_eq!(
            args,
            vec![
                "--disable-fps-guessing",
                "--split-penalty",
                "5",
                "--sub-fps-inc",
                "23.976",
                "--extra-flag",
            ]
        );

        // Defaults emit nothing beyond upstream's always-on ffsubsync PGS flag.
        let c = AppConfig::default();
        let args = build_engine_custom_args(&c, EngineId::Ffsubsync, &[]);
        assert_eq!(args, vec!["--pgs-ref-stream"]);

        // Caller extras are appended after config extras.
        let c = AppConfig {
            ffsubsync_arguments: "--from-config".into(),
            ..AppConfig::default()
        };
        let args = build_engine_custom_args(&c, EngineId::Ffsubsync, &["--from-cli".to_string()]);
        assert!(args.ends_with(&["--from-config".to_string(), "--from-cli".to_string()]));
    }

    #[test]
    fn validate_sync_inputs_reports_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let existing = dir.path().join("sub.srt");
        std::fs::write(&existing, b"1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
        let missing = dir.path().join("missing.mkv");

        let err = validate_sync_inputs(&missing, &missing).unwrap_err();
        assert!(err.to_string().contains("do not exist"));
        let err = validate_sync_inputs(&missing, &existing).unwrap_err();
        assert!(err.to_string().contains("Reference file does not exist"));
        let err = validate_sync_inputs(&existing, &missing).unwrap_err();
        assert!(err.to_string().contains("Subtitle file does not exist"));
        assert!(validate_sync_inputs(&existing, &existing).is_ok());
    }
}
