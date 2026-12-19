// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/subtitle_extractor.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Embedded subtitle extraction used to provide a better sync reference for video inputs.
//! Extraction failures are deliberately non-fatal: the original reference is always retained.

use autosubsync_core::SubtitleFormat;
use autosubsync_media::{extract_subtitle_track, probe_subtitles};
use autosubsync_subtitle::convert::parse_cues;
use autosubsync_subtitle::encoding::decode_bytes;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Result of preparing a sync reference, including any temporary extracted folder to clean up.
#[derive(Debug, Clone)]
pub struct PreparedReference {
    pub original_reference: PathBuf,
    pub effective_reference: PathBuf,
    pub extracted_dir: Option<PathBuf>,
}

impl PreparedReference {
    /// Remove the temporary extracted-subtitle folder unless `keep` is set.
    pub fn cleanup(&self, keep: bool) {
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
        .collect()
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

/// Probe `reference` (a video file) for extractable embedded subtitles, extract them,
/// and select the best match for `subtitle`. Falls back to `reference` on any failure.
#[must_use]
pub fn prepare_sync_reference(
    reference: &Path,
    subtitle: &Path,
    output_dir: &Path,
    enabled: bool,
    cancel: &AtomicBool,
) -> PreparedReference {
    let unchanged = PreparedReference {
        original_reference: reference.to_path_buf(),
        effective_reference: reference.to_path_buf(),
        extracted_dir: None,
    };
    if !enabled || cancel.load(Ordering::Relaxed) {
        return unchanged;
    }
    // Only local video-file references can carry embedded subtitle streams.
    if crate::classify_reference(reference) != autosubsync_core::ReferenceKind::Video
        || autosubsync_core::SubtitleFormat::from_path(reference).is_some()
    {
        return unchanged;
    }

    let Ok(probe) = probe_subtitles(reference) else {
        return unchanged;
    };
    let compatible: Vec<_> = probe
        .streams
        .iter()
        .filter(|stream| stream.is_extractable())
        .collect();
    if compatible.is_empty() {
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
        if extract_subtitle_track(reference, stream.subtitle_order, &out_path).is_err() {
            continue;
        }
        candidates.push((out_path.clone(), count_cues(&out_path)));
    }

    let target_count = count_cues(subtitle);
    let Some(best) = choose_best_candidate(target_count, &candidates) else {
        let _ = std::fs::remove_dir_all(&extracted_dir);
        return unchanged;
    };

    PreparedReference {
        original_reference: reference.to_path_buf(),
        effective_reference: best,
        extracted_dir: Some(extracted_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            true,
            &cancel,
        );
        assert_eq!(prepared.effective_reference, Path::new("subs.srt"));
        assert!(prepared.extracted_dir.is_none());
    }

    #[test]
    fn extracts_embedded_subtitle_from_generated_mkv_when_ffmpeg_available() {
        let dir =
            std::env::temp_dir().join(format!("autosubsync_embedded_ref_{}", std::process::id()));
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
        let prepared = prepare_sync_reference(&video, &target, &dir, true, &cancel);
        assert_ne!(prepared.effective_reference, video);
        assert!(prepared.effective_reference.is_file());
        assert!(prepared.extracted_dir.is_some());
        prepared.cleanup(false);
        assert!(!dir.join("extracted_subtitles_movie.mkv").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
