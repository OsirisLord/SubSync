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
use subsync_core::{EngineId, OutputEncoding, ProgressEvent, SaveMode, SyncOutcome, SyncStatus};
use subsync_engines::SyncRequest;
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
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
    #[error("File not found: {0}")]
    NotFound(String),
    #[error("Unsupported subtitle format: {0}")]
    UnsupportedFormat(String),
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
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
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
    let sub_ext = subtitle
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();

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
                (sub_dir.to_path_buf(), sub_file.to_string(), true)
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
                .map(PathBuf::from)
                .unwrap_or_else(|| sub_dir.to_path_buf());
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
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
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

/// Run one complete sync job: validate, resolve output path, backup if needed,
/// optionally use an embedded reference, run the engine, and normalize output encoding.
pub fn execute_sync(
    cfg: &AppConfig,
    reference: &Path,
    subtitle: &Path,
    engine_override: Option<EngineId>,
    opts: &SyncJobOptions,
    cancel: &AtomicBool,
    progress: Option<&Sender<ProgressEvent>>,
) -> Result<SyncJobResult, JobError> {
    if !reference.exists() {
        return Err(JobError::NotFound(format!(
            "Reference not found: {}",
            reference.display()
        )));
    }
    if !subtitle.exists() {
        return Err(JobError::NotFound(format!(
            "Subtitle not found: {}",
            subtitle.display()
        )));
    }

    let output_encoding = opts
        .output_encoding
        .clone()
        .unwrap_or_else(|| cfg.output_encoding.clone());
    let engine_name = engine_override
        .map(|e| e.as_str().to_string())
        .unwrap_or_else(|| {
            if cfg.sync_tool.is_empty() {
                "ffsubsync".into()
            } else {
                cfg.sync_tool.clone()
            }
        });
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
    let prepared =
        prepare_sync_reference(reference, subtitle, ref_output_dir, &ref_options, cancel);
    let req = SyncRequest {
        reference_kind: classify_reference(&prepared.effective_reference),
        reference_path: prepared.effective_reference.clone(),
        subtitle_path: subtitle.to_path_buf(),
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
        custom_args: opts.custom_args.clone(),
    };
    let outcome = run_sync(&req, engine_override, cancel, progress);
    prepared.cleanup(cfg.keep_extracted_subtitles);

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
                .map(PathBuf::from)
                .unwrap_or_else(|| dir.to_path_buf());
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
}
