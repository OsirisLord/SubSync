// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/pairing.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure path-pairing helpers matching `main/pairing.py` behavior.

use crate::types::SubtitleFormat;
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
            if matches!(sep, '_' | '.' | '-') && tag.iter().all(|c| c.is_ascii_alphabetic()) {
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
        if let Some(sub) = best_match {
            if best_score >= SIMILARITY_THRESHOLD {
                pairs.push((reference.clone(), sub.clone()));
                paired_refs.insert(reference.clone());
                paired_subs.insert(sub.clone());
            }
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
}
