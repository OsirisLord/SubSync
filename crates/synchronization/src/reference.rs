// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/subtitle_extractor.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Embedded subtitle extraction used to provide a better sync reference for video inputs.
//! Extraction failures are deliberately non-fatal: the original reference is always retained.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use subsync_core::{ProgressEvent, ReferenceKind, SubtitleFormat};
use subsync_media::{
    extract_pgs_cue_timings, extract_subtitle_stream, format_srt_timestamp,
    probe_subtitles_cancellable, EmbeddedSubtitleStream,
};
use subsync_subtitle::convert::parse_cues;
use subsync_subtitle::encoding::decode_bytes;

/// Prefix for user-selected extracted subtitle tracks.
pub const EXTRACTED_TRACK_PREFIX: &str = "extracted_track";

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
    parse_cues(&text, format).ok().map(|cues| cues.len())
}

fn sanitize_language_tag(language: &str) -> String {
    language
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(32)
        .collect()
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

/// Pick the extracted subtitle whose cue count is closest to the target subtitle.
/// When the target cannot be parsed, choose the extracted file with the most cues.
fn choose_best_candidate(
    target_cue_count: Option<usize>,
    candidates: &[(PathBuf, Option<usize>)],
) -> Option<PathBuf> {
    match target_cue_count {
        None => {
            let mut best: Option<(&PathBuf, usize)> = None;
            for (path, count) in candidates {
                let Some(count) = count else { continue };
                if best.is_none_or(|(_, best_count)| *count > best_count) {
                    best = Some((path, *count));
                }
            }
            best.map(|(path, _)| path.clone())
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
            best.map(|(path, _)| path.clone())
        }
    }
}

fn emit_log(options: &ReferenceOptions<'_>, line: impl Into<String>) {
    if let Some(tx) = options.progress {
        let _ = tx.send(ProgressEvent::Log { line: line.into() });
    }
}

fn write_pgs_timing_srt(path: &Path, cues: &[(f64, f64)]) -> std::io::Result<()> {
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
    std::fs::write(path, out)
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
    let probe = match probe_subtitles_cancellable(reference, cancel) {
        Ok(Some(probe)) => probe,
        Ok(None) => return unchanged,
        Err(_) => return unchanged,
    };
    let compatible: Vec<&EmbeddedSubtitleStream> = probe
        .streams
        .iter()
        .filter(|stream| stream.is_extractable())
        .collect();
    let pgs_stream = probe
        .streams
        .iter()
        .find(|stream| stream.codec_name.eq_ignore_ascii_case("hdmv_pgs_subtitle"));

    let tool = options.tool.trim().to_ascii_lowercase();
    if compatible.is_empty() && (tool != "alass" || pgs_stream.is_none()) {
        emit_log(options, "No compatible embedded subtitles found");
        return unchanged;
    }

    let file_name = reference
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("reference");
    let extracted_dir = output_dir.join(format!("extracted_subtitles_{file_name}"));
    if std::fs::create_dir_all(&extracted_dir).is_err() {
        return unchanged;
    }

    let mut candidates: Vec<(PathBuf, Option<usize>)> = Vec::new();
    for (i, stream) in compatible.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_dir_all(&extracted_dir);
            return unchanged;
        }
        let Some(ext) = stream.extension.as_deref() else {
            continue;
        };
        let lang = sanitize_language_tag(&stream.language);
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
            Ok(Some(_)) => candidates.push((out_path.clone(), count_cues(&out_path))),
            Ok(None) => {
                let _ = std::fs::remove_dir_all(&extracted_dir);
                return unchanged;
            }
            Err(_) => continue,
        }
    }

    let target_count = count_cues(subtitle);
    if let Some(best) = choose_best_candidate(target_count, &candidates) {
        emit_log(
            options,
            format!(
                "Selected embedded subtitle {} for synchronization",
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

    // Legacy alass fallback: derive timing-only SRT cues from PGS subtitle packets.
    if tool == "alass" {
        if let Some(stream) = pgs_stream {
            emit_log(options, "Checking video for PGS subtitle timings...");
            let cues = match extract_pgs_cue_timings(reference, stream.stream_index, cancel) {
                Ok(Some(cues)) => cues,
                Ok(None) => {
                    let _ = std::fs::remove_dir_all(&extracted_dir);
                    return unchanged;
                }
                Err(_) => Vec::new(),
            };
            if !cues.is_empty() {
                let pgs_path = extracted_dir.join("subtitle_pgs_timings.srt");
                if write_pgs_timing_srt(&pgs_path, &cues).is_ok() {
                    emit_log(
                        options,
                        format!(
                            "Using embedded PGS subtitle timings as reference ({} cues)",
                            cues.len()
                        ),
                    );
                    return PreparedReference {
                        original_reference: reference.to_path_buf(),
                        effective_reference: pgs_path.clone(),
                        extracted_dir: Some(extracted_dir),
                        temp_files: vec![pgs_path],
                    };
                }
            }
            emit_log(
                options,
                "No usable PGS subtitle timings; falling back to video/audio sync",
            );
        }
    }

    if options.keep_extracted {
        PreparedReference {
            original_reference: reference.to_path_buf(),
            effective_reference: reference.to_path_buf(),
            extracted_dir: Some(extracted_dir),
            temp_files: Vec::new(),
        }
    } else {
        let _ = std::fs::remove_dir_all(&extracted_dir);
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
