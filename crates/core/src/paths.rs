// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/utils.py::pick_unique_path (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Non-colliding output path helpers shared by extraction and job runners.

use std::collections::HashSet;
use std::hash::BuildHasher;
use std::path::{Path, PathBuf};

fn normalized_key(path: &Path) -> String {
    // Mirror Python `os.path.normcase(os.path.normpath(path))` on Windows.
    let mut normalized = path.to_string_lossy().replace('/', "\\");
    while normalized.contains("\\\\") && !normalized.starts_with("\\\\") {
        normalized = normalized.replace("\\\\", "\\");
    }
    normalized.to_lowercase()
}

fn unique_path<S: BuildHasher>(
    base_path: &Path,
    reserved: Option<&mut HashSet<String, S>>,
) -> PathBuf {
    let parent = base_path.parent().unwrap_or_else(|| Path::new("."));
    let stem = base_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = base_path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, |e| format!(".{e}"));

    let mut candidate = base_path.to_path_buf();
    let mut counter = 2u32;
    loop {
        let taken_reserved = reserved.as_ref().is_some_and(|set| {
            let key = normalized_key(&candidate);
            set.contains(&key)
        });
        if !candidate.exists() && !taken_reserved {
            break;
        }
        candidate = parent.join(format!("{stem}_{counter}{ext}"));
        counter += 1;
    }
    if let Some(set) = reserved {
        set.insert(normalized_key(&candidate));
    }
    candidate
}

/// Return a non-colliding path by appending `_2`, `_3`, ... before the extension.
#[must_use]
pub fn pick_unique_path(base_path: &Path) -> PathBuf {
    unique_path::<std::collections::hash_map::RandomState>(base_path, None)
}

/// Like [`pick_unique_path`], also avoiding paths already claimed in `reserved`.
///
/// The chosen path is inserted into `reserved` so a batch of planned outputs
/// never claims the same filename twice.
pub fn pick_unique_path_reserved<S: BuildHasher>(
    base_path: &Path,
    reserved: &mut HashSet<String, S>,
) -> PathBuf {
    unique_path(base_path, Some(reserved))
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn reserved_paths_do_not_collide_before_files_exist() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("track.srt");
        let mut reserved = HashSet::new();
        let first = pick_unique_path_reserved(&base, &mut reserved);
        let second = pick_unique_path_reserved(&base, &mut reserved);
        assert_eq!(first, base);
        assert_eq!(second, dir.path().join("track_2.srt"));
        assert_eq!(reserved.len(), 2);
    }
}
