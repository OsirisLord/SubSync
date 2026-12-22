// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/subtitle_extractor.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Embedded subtitle extraction used to provide a better sync reference for video inputs.
//! Extraction failures are deliberately non-fatal: the original reference is always retained.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use subsync_core::{ProgressEvent, ReferenceKind, SubtitleFormat, pick_unique_path_reserved};
use subsync_media::{
    EmbeddedSubtitleStream, codec_to_extension, extract_pgs_cue_timings, extract_subtitle_stream,
    format_srt_timestamp, probe_subtitles_cancellable,
};
use subsync_subtitle::convert::parse_cues;
use subsync_subtitle::encoding::decode_bytes;

/// Prefix for user-selected extracted subtitle tracks.
pub const EXTRACTED_TRACK_PREFIX: &str = "extracted_track";

/// Result of extracting user-selected embedded subtitle streams next to a video.
#[derive(Debug, Clone, Default)]
pub struct SelectedExtractionResult {
    pub extracted_files: Vec<PathBuf>,
    pub error: Option<String>,
    pub cancelled: bool,
}

/// Return a filesystem-safe language tag, ignoring empty or unknown tags.
#[must_use]
pub fn sanitize_language_tag(language: &str) -> String {
    let cleaned: String = language
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if cleaned.is_empty()
        || cleaned.eq_ignore_ascii_case("und")
        || cleaned.eq_ignore_ascii_case("unknown")
    {
        return String::new();
    }
    cleaned.chars().take(32).collect()
}

/// Compute a non-colliding `extracted_track<n>_<lang or subtitle>.<ext>` path
/// for an embedded stream, mirroring legacy `build_extracted_subtitle_path`.
#[must_use]
pub fn build_extracted_subtitle_path<S: BuildHasher>(
    video_file: &Path,
    stream: &EmbeddedSubtitleStream,
    output_dir: Option<&Path>,
    reserved: &mut HashSet<String, S>,
) -> PathBuf {
    let target_dir = output_dir.map_or_else(
        || {
            video_file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        },
        Path::to_path_buf,
    );
    let ext = stream
        .extension
        .clone()
        .or_else(|| codec_to_extension(&stream.codec_name).map(str::to_string))
        .unwrap_or_else(|| "srt".into());
    let lang = sanitize_language_tag(&stream.language);
    let suffix = if lang.is_empty() {
        "subtitle".to_string()
    } else {
        lang
    };
    let base = target_dir.join(format!(
        "{EXTRACTED_TRACK_PREFIX}{}_{suffix}.{ext}",
        stream.subtitle_order
    ));
    pick_unique_path_reserved(&base, reserved)
}

/// Extract user-selected embedded subtitle streams next to `video_file`,
/// never overwriting existing files. Mirrors legacy `extract_selected_embedded_subtitles`.
pub fn extract_selected_embedded_subtitles(
    video_file: &Path,
    streams: &[EmbeddedSubtitleStream],
    output_dir: Option<&Path>,
    cancel: &AtomicBool,
) -> SelectedExtractionResult {
    if !video_file.is_file() {
        return SelectedExtractionResult {
            error: Some(format!("Video file not found: {}", video_file.display())),
            ..SelectedExtractionResult::default()
        };
    }
    let extractable: Vec<&EmbeddedSubtitleStream> =
        streams.iter().filter(|s| s.is_extractable()).collect();
    if extractable.is_empty() {
        return SelectedExtractionResult {
            error: Some("No compatible embedded subtitles were found in this video file.".into()),
            ..SelectedExtractionResult::default()
        };
    }

    let mut reserved = HashSet::new();
    let mut targets = Vec::with_capacity(extractable.len());
    for stream in &extractable {
        let path = build_extracted_subtitle_path(video_file, stream, output_dir, &mut reserved);
        targets.push(((*stream).clone(), path));
    }
    if let Some((_, first_path)) = targets.first() {
        if let Err(write_err) = subsync_platform::check_file_writable(first_path) {
            return SelectedExtractionResult {
                error: Some(format!("Subtitle extraction failed: {write_err}")),
                ..SelectedExtractionResult::default()
            };
        }
    }

    let mut extracted_files = Vec::new();
    for (stream, path) in targets {
        match extract_subtitle_stream(
            video_file,
            stream.stream_index,
            &stream.codec_name,
            &path,
            cancel,
        ) {
            Ok(Some(_)) => extracted_files.push(path),
            Ok(None) => {
                return SelectedExtractionResult {
                    extracted_files,
                    error: None,
                    cancelled: true,
                };
            }
            Err(err) => {
                return SelectedExtractionResult {
                    extracted_files,
                    error: Some(format!("Subtitle extraction failed: {err}")),
                    cancelled: false,
                };
            }
        }
    }
    SelectedExtractionResult {
        extracted_files,
        error: None,
        cancelled: false,
    }
}

/// Parameters controlling embedded-subtitle reference preparation.
#[derive(Clone, Copy)]
pub struct ReferenceOptions<'a> {
    /// Effective sync tool name used for tool gating (`alass`, `ffsubsync`, ...).
    pub tool: &'a str,
    /// Resolved per-tool `*_check_video_for_subtitles` preference.
    pub tool_check: bool,
    /// CLI/UI explicit override (`--embedded-subtitles` / `--no-embedded-subtitles`).
    pub override_enabled: Option<bool>,
    /// Keep the temporary extracted-subtitles folder after the sync.
    pub keep_extracted: bool,
    /// Legacy `sync_extracted_tracks_against_audio` setting.
    pub sync_extracted_tracks_against_audio: bool,
    /// Optional progress channel for log lines.
    pub progress: Option<&'a Sender<ProgressEvent>>,
}

/// Result of preparing a sync reference, including any temporary extracted folder to clean up.
#[derive(Debug, Clone)]
pub struct PreparedReference {
    pub original_reference: PathBuf,
    pub effective_reference: PathBuf,
    pub extracted_dir: Option<PathBuf>,
    /// Temporary files (for example PGS timing SRTs) cleaned up regardless of keep setting.
    pub temp_files: Vec<PathBuf>,
}

impl PreparedReference {
    /// Remove temporary extracted artifacts unless `keep` is set.
    ///
    /// PGS timing files are always removed, matching legacy `cleanup_extracted_subtitles`.
    pub fn cleanup(&self, keep: bool) {
        for path in &self.temp_files {
            let _ = std::fs::remove_file(path);
        }
        if !keep {
            if let Some(dir) = &self.extracted_dir {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

fn count_cues(path: &Path) -> Option<usize> {
    let format = SubtitleFormat::from_path(path)?;
    let raw = std::fs::read(path).ok()?;
    let (text, _) = decode_bytes(&raw, None, None).ok()?;
    let count = parse_cues(&text, format).ok()?.len();
    (count > 0).then_some(count)
}

/// Return true when a subtitle filename starts with the legacy selected-track prefix.
#[must_use]
pub fn is_extracted_track_subtitle(subtitle: &Path) -> bool {
    subtitle
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| {
            name.to_ascii_lowercase()
                .starts_with(EXTRACTED_TRACK_PREFIX)
        })
}

/// Return true when `path` looks like a remote URL.
#[must_use]
pub fn is_remote_url(path: &Path) -> bool {
    let raw = path.to_string_lossy().to_ascii_lowercase();
    ["http://", "https://", "rtmp://", "rtsp://", "ftp://"]
        .iter()
        .any(|prefix| raw.starts_with(prefix))
}

/// Whether the given tool exposes the legacy `check_video_for_subtitles` option.
///
/// `ffsubsync` is audio-based and has no such option upstream; `lapse` handles
/// embedded streams natively and is excluded separately.
#[must_use]
pub fn tool_supports_embedded_check(tool: &str) -> bool {
    matches!(
        tool.trim().to_ascii_lowercase().as_str(),
        "alass" | "autosubsync" | "lapse"
    )
}

/// Mirror of legacy `should_extract_subtitles`.
#[must_use]
pub fn should_extract_subtitles(
    reference: &Path,
    subtitle: &Path,
    options: &ReferenceOptions<'_>,
) -> bool {
    let tool = options.tool.trim().to_ascii_lowercase();
    if is_remote_url(reference) {
        return false;
    }
    if SubtitleFormat::from_path(reference).is_some() {
        return false;
    }
    if crate::classify_reference(reference) != ReferenceKind::Video {
        return false;
    }
    if tool == "lapse" {
        return false;
    }
    if !tool_supports_embedded_check(&tool) {
        return false;
    }
    if options.sync_extracted_tracks_against_audio
        && is_extracted_track_subtitle(subtitle)
        && crate::classify_reference(reference) == ReferenceKind::Video
    {
        return false;
    }
    match options.override_enabled {
        Some(value) => value,
        None => options.tool_check,
    }
}

/// Pick the extracted subtitle whose cue count is closest to the target subtitle,
/// returning the path plus the legacy score label.
/// When the target cannot be parsed, choose the extracted file with the most cues.
fn choose_best_candidate_with_score(
    target_cue_count: Option<usize>,
    candidates: &[(PathBuf, Option<usize>)],
) -> Option<(PathBuf, String)> {
    match target_cue_count {
        None => {
            let mut best: Option<(&PathBuf, usize)> = None;
            for (path, count) in candidates {
                let Some(count) = count else { continue };
                if best.is_none_or(|(_, best_count)| *count > best_count) {
                    best = Some((path, *count));
                }
            }
            best.map(|(path, _)| (path.clone(), "Used the longest subtitle file".into()))
        }
        Some(target) => {
            let mut best: Option<(&PathBuf, usize)> = None;
            for (path, count) in candidates {
                let Some(count) = count else { continue };
                let diff = target.abs_diff(*count);
                if best.is_none_or(|(_, best_diff)| diff < best_diff) {
                    best = Some((path, diff));
                }
            }
            best.map(|(path, diff)| (path.clone(), diff.to_string()))
        }
    }
}

/// Pick the extracted subtitle whose cue count is closest to the target subtitle.
#[cfg(test)]
fn choose_best_candidate(
    target_cue_count: Option<usize>,
    candidates: &[(PathBuf, Option<usize>)],
) -> Option<PathBuf> {
    choose_best_candidate_with_score(target_cue_count, candidates).map(|(path, _)| path)
}

fn emit_log(options: &ReferenceOptions<'_>, line: impl Into<String>) {
    if let Some(tx) = options.progress {
        let _ = tx.send(ProgressEvent::Log { line: line.into() });
    }
}

/// Format PGS packet timings as a placeholder SRT document (legacy parity).
fn format_pgs_timing_srt(cues: &[(f64, f64)]) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (idx, &(start_sec, end_sec)) in cues.iter().enumerate() {
        let start = start_sec.max(0.0);
        let end = end_sec.max(start + 0.05);
        let _ = writeln!(
            out,
            "{}\n{} --> {}\nPGS\n",
            idx + 1,
            format_srt_timestamp(start),
            format_srt_timestamp(end)
        );
    }
    out
}

#[cfg(test)]
fn write_pgs_timing_srt(path: &Path, cues: &[(f64, f64)]) -> std::io::Result<()> {
    std::fs::write(path, format_pgs_timing_srt(cues))
}

/// Write PGS timing cues into a unique temporary SRT in the logs directory,
/// named `autosubsync_pgs_*.srt` like legacy `extract_pgs_timings_to_srt`.
fn create_pgs_timing_srt_file(cues: &[(f64, f64)]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;
    let dir = subsync_platform::logs_dir().map_err(std::io::Error::other)?;
    let mut tmp = tempfile::Builder::new()
        .prefix("autosubsync_pgs_")
        .suffix(".srt")
        .tempfile_in(dir)?;
    tmp.write_all(format_pgs_timing_srt(cues).as_bytes())?;
    tmp.flush()?;
    let (_file, path) = tmp.keep().map_err(|err| err.error)?;
    Ok(path)
}

/// Probe `reference` (a video file) for extractable embedded subtitles, extract them,
/// and select the best match for `subtitle`. Falls back to `reference` on any failure.
#[must_use]
pub fn prepare_sync_reference(
    reference: &Path,
    subtitle: &Path,
    output_dir: &Path,
    options: &ReferenceOptions<'_>,
    cancel: &AtomicBool,
) -> PreparedReference {
    let unchanged = PreparedReference {
        original_reference: reference.to_path_buf(),
        effective_reference: reference.to_path_buf(),
        extracted_dir: None,
        temp_files: Vec::new(),
    };
    if cancel.load(Ordering::Relaxed) || !should_extract_subtitles(reference, subtitle, options) {
        return unchanged;
    }

    emit_log(options, "Checking video for embedded subtitles...");
    // Probe failures and empty results both degrade to "no embedded subs"
    // (upstream parity: probing errors are never fatal and are logged).
    let probe = match probe_subtitles_cancellable(reference, cancel) {
        Ok(Some(probe)) => Some(probe),
        Ok(None) => return unchanged,
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                return unchanged;
            }
            let message = if reference.is_file() {
                match err {
                    subsync_media::MediaError::ToolMissing(tool) => {
                        format!("Subtitle extraction failed: {tool} not found")
                    }
                    subsync_media::MediaError::SubprocessFailed { .. } => {
                        "FFprobe failed to analyze video file".to_string()
                    }
                    other => format!("Subtitle extraction failed: {other}"),
                }
            } else {
                format!("Video file not found: {}", reference.display())
            };
            emit_log(options, message);
            None
        }
    };
    let empty_streams = Vec::new();
    let streams = probe.as_ref().map_or(&empty_streams, |p| &p.streams);
    let compatible: Vec<&EmbeddedSubtitleStream> = streams
        .iter()
        .filter(|stream| stream.is_extractable())
        .collect();
    let pgs_stream = streams
        .iter()
        .find(|stream| stream.codec_name.eq_ignore_ascii_case("hdmv_pgs_subtitle"));

    let tool = options.tool.trim().to_ascii_lowercase();
    let extracted_dir = {
        let file_name = reference
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("reference");
        output_dir.join(format!("extracted_subtitles_{file_name}"))
    };
    let mut created_dir = false;
    let mut candidates: Vec<(PathBuf, Option<usize>)> = Vec::new();

    if !compatible.is_empty() {
        if std::fs::create_dir_all(&extracted_dir).is_err() {
            return unchanged;
        }
        created_dir = true;
        emit_log(
            options,
            format!(
                "Found {} compatible subtitle(s) in video file. Extracting to: {}",
                compatible.len(),
                extracted_dir.display()
            ),
        );
        for (i, stream) in compatible.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                let _ = std::fs::remove_dir_all(&extracted_dir);
                return unchanged;
            }
            let Some(ext) = stream.extension.as_deref() else {
                continue;
            };
            let lang = stream.language.trim();
            let lang_suffix = if lang.is_empty() {
                String::new()
            } else {
                format!("_{lang}")
            };
            let out_path = extracted_dir.join(format!("subtitle_{}{lang_suffix}.{ext}", i + 1));
            match extract_subtitle_stream(
                reference,
                stream.stream_index,
                &stream.codec_name,
                &out_path,
                cancel,
            ) {
                Ok(Some(path)) => {
                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                        emit_log(options, format!("Successfully extracted: {name}"));
                    }
                    candidates.push((out_path, count_cues(&path)));
                }
                Ok(None) => {
                    let _ = std::fs::remove_dir_all(&extracted_dir);
                    return unchanged;
                }
                // Extraction failure: log and keep scanning remaining streams.
                Err(err) => emit_log(
                    options,
                    format!("Extraction failed: Subtitle extraction failed: {err}"),
                ),
            }
        }
    }

    if !candidates.is_empty() {
        emit_log(options, "Choosing best subtitle match...");
        let target_count = count_cues(subtitle);
        if let Some((best, score)) = choose_best_candidate_with_score(target_count, &candidates) {
            emit_log(
                options,
                format!(
                    "Selected: {} with timestamp difference: {score}",
                    best.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("subtitle")
                ),
            );
            return PreparedReference {
                original_reference: reference.to_path_buf(),
                effective_reference: best,
                extracted_dir: Some(extracted_dir),
                temp_files: Vec::new(),
            };
        }
    }

    // Legacy alass fallback: derive timing-only SRT cues from PGS subtitle packets.
    if tool == "alass" {
        if let Some(stream) = pgs_stream {
            emit_log(options, "Checking for PGS subtitles...");
            let stream_spec = format!("0:s:{}", stream.subtitle_order.saturating_sub(1));
            let mut reason = format!("No usable PGS timing packets in stream {stream_spec}");
            let cues = match extract_pgs_cue_timings(reference, stream.stream_index, cancel) {
                Ok(Some(cues)) => cues,
                Ok(None) => {
                    if created_dir {
                        let _ = std::fs::remove_dir_all(&extracted_dir);
                    }
                    return unchanged;
                }
                Err(err) => {
                    reason = format!("PGS timing extraction failed: {err}");
                    Vec::new()
                }
            };
            if !cues.is_empty() {
                match create_pgs_timing_srt_file(&cues) {
                    Ok(pgs_path) => {
                        emit_log(
                            options,
                            format!(
                                "Using embedded PGS subtitles as reference (Detected PGS stream {stream_spec}; {} cues).",
                                cues.len()
                            ),
                        );
                        let kept_dir = if options.keep_extracted {
                            created_dir.then_some(extracted_dir.clone())
                        } else {
                            if created_dir {
                                let _ = std::fs::remove_dir_all(&extracted_dir);
                            }
                            None
                        };
                        return PreparedReference {
                            original_reference: reference.to_path_buf(),
                            effective_reference: pgs_path.clone(),
                            extracted_dir: kept_dir,
                            temp_files: vec![pgs_path],
                        };
                    }
                    Err(err) => {
                        reason = format!("PGS timing extraction failed: {err}");
                    }
                }
            }
            emit_log(
                options,
                format!("No usable PGS subtitles found ({reason}). Using video audio."),
            );
            return finish_unchanged(
                reference,
                &extracted_dir,
                created_dir,
                options.keep_extracted,
                unchanged,
            );
        }
    }

    emit_log(
        options,
        "No compatible subtitles found to extract, using video...",
    );
    finish_unchanged(
        reference,
        &extracted_dir,
        created_dir,
        options.keep_extracted,
        unchanged,
    )
}

/// Keep the extracted folder when requested, otherwise delete it and fall back
/// to the original reference.
fn finish_unchanged(
    reference: &Path,
    extracted_dir: &Path,
    created_dir: bool,
    keep_extracted: bool,
    unchanged: PreparedReference,
) -> PreparedReference {
    if keep_extracted && created_dir {
        PreparedReference {
            original_reference: reference.to_path_buf(),
            effective_reference: reference.to_path_buf(),
            extracted_dir: Some(extracted_dir.to_path_buf()),
            temp_files: Vec::new(),
        }
    } else {
        if created_dir {
            let _ = std::fs::remove_dir_all(extracted_dir);
        }
        unchanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(tool: &'static str) -> ReferenceOptions<'static> {
        ReferenceOptions {
            tool,
            tool_check: true,
            override_enabled: None,
            keep_extracted: false,
            sync_extracted_tracks_against_audio: true,
            progress: None,
        }
    }

    #[test]
    fn sanitize_language_tag_matches_legacy() {
        assert_eq!(sanitize_language_tag(" eng "), "eng");
        assert_eq!(sanitize_language_tag("pt-BR"), "pt-BR");
        assert_eq!(sanitize_language_tag("en/US:1"), "enUS1");
        assert_eq!(sanitize_language_tag("und"), "");
        assert_eq!(sanitize_language_tag("UNKNOWN"), "");
        assert_eq!(sanitize_language_tag(""), "");
        let long = "a".repeat(40);
        assert_eq!(sanitize_language_tag(&long).len(), 32);
    }

    #[test]
    fn build_extracted_subtitle_path_uses_track_prefix_and_unique_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("movie.mkv");
        let stream = EmbeddedSubtitleStream {
            stream_index: 3,
            subtitle_order: 2,
            codec_name: "subrip".into(),
            extension: Some("srt".into()),
            language: "eng".into(),
            title: String::new(),
            is_default: false,
            is_forced: false,
        };
        let mut reserved = HashSet::new();
        let first = build_extracted_subtitle_path(&video, &stream, None, &mut reserved);
        assert_eq!(first, dir.path().join("extracted_track2_eng.srt"));
        let second = build_extracted_subtitle_path(&video, &stream, None, &mut reserved);
        assert_eq!(second, dir.path().join("extracted_track2_eng_2.srt"));

        let unknown = EmbeddedSubtitleStream {
            language: "und".into(),
            extension: None,
            codec_name: "hdmv_pgs_subtitle".into(),
            ..stream
        };
        let mut reserved = HashSet::new();
        let path = build_extracted_subtitle_path(&video, &unknown, None, &mut reserved);
        assert_eq!(path, dir.path().join("extracted_track2_subtitle.srt"));
    }

    #[test]
    fn chooses_candidate_closest_to_target_cue_count() {
        let candidates = vec![
            (PathBuf::from("a.srt"), Some(10)),
            (PathBuf::from("b.srt"), Some(40)),
            (PathBuf::from("c.srt"), Some(25)),
        ];
        assert_eq!(
            choose_best_candidate(Some(28), &candidates),
            Some(PathBuf::from("c.srt"))
        );
        assert_eq!(
            choose_best_candidate(None, &candidates),
            Some(PathBuf::from("b.srt"))
        );
    }

    #[test]
    fn non_video_reference_is_unchanged() {
        let cancel = AtomicBool::new(false);
        let prepared = prepare_sync_reference(
            Path::new("subs.srt"),
            Path::new("other.srt"),
            Path::new("."),
            &options("alass"),
            &cancel,
        );
        assert_eq!(prepared.effective_reference, Path::new("subs.srt"));
        assert!(prepared.extracted_dir.is_none());
    }

    #[test]
    fn tool_gating_matches_legacy_should_extract_subtitles() {
        let video = Path::new("movie.mkv");
        let subtitle = Path::new("movie.srt");
        assert!(should_extract_subtitles(video, subtitle, &options("alass")));
        assert!(!should_extract_subtitles(
            video,
            subtitle,
            &options("ffsubsync")
        ));
        assert!(!should_extract_subtitles(
            video,
            subtitle,
            &options("lapse")
        ));
        // Subtitle/audio/remote references are never probed for embedded streams.
        assert!(!should_extract_subtitles(
            Path::new("ref.srt"),
            subtitle,
            &options("alass")
        ));
        assert!(!should_extract_subtitles(
            Path::new("ref.mp3"),
            subtitle,
            &options("alass")
        ));
        assert!(!should_extract_subtitles(
            Path::new("https://example.com/movie.mkv"),
            subtitle,
            &options("alass")
        ));
        // Overrides still require the tool to expose the embedded-check option.
        let mut override_options = options("alass");
        override_options.override_enabled = Some(false);
        assert!(!should_extract_subtitles(
            video,
            subtitle,
            &override_options
        ));
        let mut ff_override = options("ffsubsync");
        ff_override.override_enabled = Some(true);
        assert!(!should_extract_subtitles(video, subtitle, &ff_override));
        // Selected extracted tracks sync against audio when requested.
        assert!(!should_extract_subtitles(
            video,
            Path::new("extracted_track1_eng.srt"),
            &options("alass")
        ));
        let mut audio_only = options("alass");
        audio_only.sync_extracted_tracks_against_audio = false;
        assert!(should_extract_subtitles(
            video,
            Path::new("extracted_track1_eng.srt"),
            &audio_only
        ));
    }

    #[test]
    fn pgs_timing_srt_format_is_valid_srt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pgs.srt");
        write_pgs_timing_srt(&path, &[(1.0, 2.5), (3.0, 3.01)]).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("1\n00:00:01,000 --> 00:00:02,500\nPGS"));
        assert!(text.contains("2\n00:00:03,000 --> 00:00:03,050\nPGS"));
    }

    #[test]
    fn pgs_temp_file_uses_legacy_prefix_and_logs_directory() {
        let path = create_pgs_timing_srt_file(&[(1.0, 2.0)]).unwrap();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap();
        assert!(name.starts_with("autosubsync_pgs_"), "{name}");
        assert!(
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("srt")),
            "{name}"
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("00:00:01,000 --> 00:00:02,000"));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn longest_candidate_score_matches_legacy_label() {
        let candidates = vec![
            (PathBuf::from("a.srt"), Some(10)),
            (PathBuf::from("b.srt"), Some(40)),
        ];
        let (_, score) = choose_best_candidate_with_score(None, &candidates).unwrap();
        assert_eq!(score, "Used the longest subtitle file");
        let (_, score) = choose_best_candidate_with_score(Some(42), &candidates).unwrap();
        assert_eq!(score, "2");
    }

    #[test]
    fn extracts_embedded_subtitle_from_generated_mkv_when_ffmpeg_available() {
        let dir = std::env::temp_dir().join(format!("subsync_embedded_ref_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let embedded_srt = dir.join("embedded.srt");
        std::fs::write(
            &embedded_srt,
            "1\n00:00:01,000 --> 00:00:02,000\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n\n",
        )
        .unwrap();
        let video = dir.join("movie.mkv");
        let status = std::process::Command::new("ffmpeg")
            .args(["-y", "-v", "error", "-i"])
            .arg(&embedded_srt)
            .args(["-c:s", "srt"])
            .arg(&video)
            .status();
        let Ok(status) = status else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        if !status.success() {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }

        let target = dir.join("target.srt");
        std::fs::write(
            &target,
            "1\n00:00:01,000 --> 00:00:02,000\nA\n\n2\n00:00:03,000 --> 00:00:04,000\nB\n\n",
        )
        .unwrap();
        let cancel = AtomicBool::new(false);
        let prepared = prepare_sync_reference(&video, &target, &dir, &options("alass"), &cancel);
        assert_ne!(prepared.effective_reference, video);
        assert!(prepared.effective_reference.is_file());
        assert!(prepared.extracted_dir.is_some());
        prepared.cleanup(false);
        assert!(!dir.join("extracted_subtitles_movie.mkv").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
