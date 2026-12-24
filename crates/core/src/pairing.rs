// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/pairing.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure path-pairing helpers matching `main/pairing.py` behavior.

use crate::types::{CoreError, SubtitleFormat};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

const REFERENCE_MEDIA_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma",
];

const SIMILARITY_THRESHOLD: i32 = 30;

/// Result of pairing reference media files with subtitle files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingResult {
    pub pairs: Vec<(String, String)>,
    pub unmatched_references: Vec<String>,
    pub unmatched_subtitles: Vec<String>,
}

/// Return true if the path extension is a supported video or audio reference.
#[must_use]
pub fn is_reference_media_file(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| REFERENCE_MEDIA_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Return true if the path extension is a supported subtitle format.
#[must_use]
pub fn is_subtitle_file(path: &str) -> bool {
    SubtitleFormat::from_path(Path::new(path)).is_some()
}

/// Return true when the path points at an image-based subtitle format
/// (PGS `.sup`, `VobSub` `.idx`, or the `.sub` half of a `.idx`/`.sub` pair).
///
/// These store rendered bitmap frames, not text, so they need OCR and cannot be
/// shifted, retimed, repaired, or synchronized as text.
#[must_use]
pub fn is_image_subtitle_file(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("sup" | "idx") => true,
        Some("sub") => path.with_extension("idx").is_file(),
        _ => false,
    }
}

/// Strip file extension and a trailing language tag (2–4 ASCII letters after `_`, `.`, or `-`).
/// Preserves numeric episode suffixes like `Show_01` or `Friends.101`.
#[must_use]
pub fn effective_basename(file_path: &str) -> String {
    let base = Path::new(file_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file_path);

    let chars: Vec<char> = base.chars().collect();
    for tag_len in [4usize, 3, 2] {
        if chars.len() > tag_len {
            let sep = chars[chars.len() - (tag_len + 1)];
            let tag = &chars[chars.len() - tag_len..];
            if matches!(sep, '_' | '.' | '-') && tag.iter().all(char::is_ascii_alphabetic) {
                return chars[..chars.len() - (tag_len + 1)].iter().collect();
            }
        }
    }
    base.to_string()
}

fn normalized_stem(name: &str) -> String {
    effective_basename(name)
        .to_lowercase()
        .trim_matches(|c: char| {
            matches!(c, '.' | '-' | '_' | ' ' | '[' | ']' | '(' | ')' | '{' | '}')
        })
        .to_string()
}

/// Score likelihood that `reference_name` and `sub_name` belong together.
/// Matches `main/pairing.py::calculate_file_similarity`.
#[must_use]
pub fn calculate_file_similarity(reference_name: &str, sub_name: &str) -> i32 {
    let ref_base = normalized_stem(reference_name);
    let sub_base = normalized_stem(sub_name);

    let common_len = ref_base
        .chars()
        .zip(sub_base.chars())
        .take_while(|(a, b)| a == b)
        .count() as i32;

    let mut similarity = common_len * 10;
    let length_diff = (ref_base.chars().count() as i32 - sub_base.chars().count() as i32).abs();
    similarity -= (length_diff * 2).min(similarity / 2);
    if ref_base == sub_base {
        similarity += 50;
    }
    similarity.max(0)
}

/// Two-pass pairing: (1) exact normalized effective basename, (2) similarity score >= 30.
#[must_use]
pub fn pair_paths(references: &[String], subtitles: &[String]) -> PairingResult {
    let mut paired_refs = HashSet::new();
    let mut paired_subs = HashSet::new();
    let mut pairs = Vec::new();

    // Pass 1: exact normalized basename match.
    for reference in references {
        let ref_base = normalized_stem(reference);
        for sub in subtitles {
            if paired_subs.contains(sub) {
                continue;
            }
            if ref_base == normalized_stem(sub) {
                pairs.push((reference.clone(), sub.clone()));
                paired_refs.insert(reference.clone());
                paired_subs.insert(sub.clone());
                break;
            }
        }
    }

    // Pass 2: best similarity score >= 30.
    for reference in references {
        if paired_refs.contains(reference) {
            continue;
        }
        let mut best_match: Option<&String> = None;
        let mut best_score = 0;
        for sub in subtitles {
            if paired_subs.contains(sub) {
                continue;
            }
            let score = calculate_file_similarity(reference, sub);
            if score > best_score {
                best_score = score;
                best_match = Some(sub);
            }
        }
        if let Some(sub) = best_match
            && best_score >= SIMILARITY_THRESHOLD
        {
            pairs.push((reference.clone(), sub.clone()));
            paired_refs.insert(reference.clone());
            paired_subs.insert(sub.clone());
        }
    }

    let unmatched_references = references
        .iter()
        .filter(|r| !paired_refs.contains(*r))
        .cloned()
        .collect();
    let unmatched_subtitles = subtitles
        .iter()
        .filter(|s| !paired_subs.contains(*s))
        .cloned()
        .collect();

    PairingResult {
        pairs,
        unmatched_references,
        unmatched_subtitles,
    }
}

/// Recursively or non-recursively collect all file paths under `folder`, sorted lexicographically.
fn scan_dir(folder: &Path, recursive: bool) -> Result<Vec<String>, CoreError> {
    if !folder.is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "Not a directory: {}",
            folder.display()
        )));
    }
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
                files.push(path.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Pair reference media and subtitle files found in a single folder.
/// Mirrors `main/pairing.py::pair_folder`.
pub fn pair_folder(folder: &Path, recursive: bool) -> Result<Vec<(String, String)>, CoreError> {
    let files = scan_dir(folder, recursive)?;
    let refs: Vec<String> = files
        .iter()
        .filter(|p| is_reference_media_file(p))
        .cloned()
        .collect();
    let subs: Vec<String> = files
        .iter()
        .filter(|p| is_subtitle_file(p))
        .cloned()
        .collect();
    Ok(pair_paths(&refs, &subs).pairs)
}

/// Pair reference media from `video_dir` with subtitles from `subtitle_dir`.
/// Mirrors `main/pairing.py::pair_folders`.
pub fn pair_folders(
    video_dir: &Path,
    subtitle_dir: &Path,
    recursive: bool,
) -> Result<Vec<(String, String)>, CoreError> {
    let refs: Vec<String> = scan_dir(video_dir, recursive)?
        .into_iter()
        .filter(|p| is_reference_media_file(p))
        .collect();
    let subs: Vec<String> = scan_dir(subtitle_dir, recursive)?
        .into_iter()
        .filter(|p| is_subtitle_file(p))
        .collect();
    Ok(pair_paths(&refs, &subs).pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Golden {
        references: Vec<String>,
        subtitles: Vec<String>,
        pairs: Vec<(String, String)>,
        effective_basenames: std::collections::HashMap<String, String>,
        scores: std::collections::HashMap<String, i32>,
    }

    #[test]
    fn matches_python_pairing_golden_fixture() {
        let raw = include_str!("../../../tests/fixtures/pairing_golden.json");
        let golden: Golden = serde_json::from_str(raw).expect("valid golden json");

        for (name, expected_base) in &golden.effective_basenames {
            assert_eq!(
                &effective_basename(name),
                expected_base,
                "effective_basename mismatch for {name}"
            );
        }

        for (key, expected_score) in &golden.scores {
            let (r, s) = key.split_once('|').expect("ref|sub key");
            assert_eq!(
                calculate_file_similarity(r, s),
                *expected_score,
                "similarity mismatch for {key}"
            );
        }

        let result = pair_paths(&golden.references, &golden.subtitles);
        assert_eq!(result.pairs, golden.pairs);
        assert_eq!(result.unmatched_references, vec!["Unmatched.avi"]);
        assert_eq!(result.unmatched_subtitles, vec!["CompletelyDifferent.srt"]);
    }

    #[test]
    fn preserves_numeric_episode_suffixes() {
        assert_eq!(effective_basename("Show_01.mkv"), "Show_01");
        assert_eq!(effective_basename("Friends.101.mp4"), "Friends.101");
        assert_eq!(effective_basename("Show_01.en.srt"), "Show_01");
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, b"").unwrap();
    }

    #[test]
    fn pairs_files_in_single_folder_and_recurses() {
        let dir = std::env::temp_dir().join(format!("subsync_pair_folder_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        touch(&dir.join("Show.01.mkv"));
        touch(&dir.join("Show.01.en.srt"));
        touch(&dir.join("nested/Movie.mp4"));
        touch(&dir.join("nested/Movie.srt"));
        touch(&dir.join("notes.txt"));

        let flat = pair_folder(&dir, false).unwrap();
        let expected = vec![(
            dir.join("Show.01.mkv").to_string_lossy().into_owned(),
            dir.join("Show.01.en.srt").to_string_lossy().into_owned(),
        )];
        assert_eq!(flat, expected);

        let recursive = pair_folder(&dir, true).unwrap();
        assert_eq!(recursive.len(), 2);
        assert!(recursive.iter().any(|(_, s)| s.ends_with("Movie.srt")));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pairs_two_folders_and_rejects_non_directory() {
        let root =
            std::env::temp_dir().join(format!("subsync_pair_folders_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let videos = root.join("videos");
        let subs = root.join("subs");
        touch(&videos.join("Episode_02.mkv"));
        touch(&subs.join("Episode_02.tr.srt"));

        let pairs = pair_folders(&videos, &subs, false).unwrap();
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0].0.ends_with("Episode_02.mkv"));
        assert!(pairs[0].1.ends_with("Episode_02.tr.srt"));

        let err = pair_folder(&root.join("missing"), false).unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)));

        let _ = std::fs::remove_dir_all(&root);
    }
}
