// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/processed_items_manager.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Fast partial content hashing for batch deduplication (size + first 64KB + last 64KB).

use crate::types::CoreError;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Chunk size read from start and end of a file (64 KiB).
pub const HASH_CHUNK_SIZE: usize = 64 * 1024;

/// Fingerprint matching the legacy `ProcessedItemsManager` strategy using SHA-256.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PartialFileHash {
    pub file_size: u64,
    pub sha256_hex: String,
}

/// Compute a partial SHA-256 fingerprint matching the legacy
/// `ProcessedItemsManager` formula: `ASCII(size) || first 64 KiB || tail`,
/// where the tail is the last 64 KiB for files > 128 KiB, the remaining
/// bytes for files in (64 KiB, 128 KiB], and omitted for smaller files.
pub fn compute_partial_hash(path: &Path) -> Result<PartialFileHash, CoreError> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();

    let mut hasher = Sha256::new();
    hasher.update(file_size.to_string().as_bytes());

    let mut buf = vec![0u8; HASH_CHUNK_SIZE];
    let head_len = file.read(&mut buf)?;
    hasher.update(&buf[..head_len]);

    if file_size > (HASH_CHUNK_SIZE as u64) * 2 {
        let seek_pos = file_size - HASH_CHUNK_SIZE as u64;
        file.seek(SeekFrom::Start(seek_pos))?;
        let tail_len = file.read(&mut buf)?;
        hasher.update(&buf[..tail_len]);
    } else if file_size > HASH_CHUNK_SIZE as u64 {
        // File is between 64 KiB and 128 KiB: hash the remaining bytes after the head.
        let tail_len = file.read(&mut buf)?;
        hasher.update(&buf[..tail_len]);
    }

    Ok(PartialFileHash {
        file_size,
        sha256_hex: hex::encode(hasher.finalize()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn golden_partial_hashes_match_legacy_python_formula() {
        // Expected digests were generated from main/processed_items_manager.py's
        // formula: sha256(str(size).encode() + first64K + tail_rule).
        let cases: [(usize, &str); 8] = [
            (
                0,
                "5feceb66ffc86f38d952786c6d696c79c2dbc239dd4e91b46729d73a27fb57e9",
            ),
            (
                1,
                "6765b8e78fcd1ba80d9a1671413468227efebe293d2a06ffb3fc1e9631348353",
            ),
            (
                65535,
                "d44321e588e13d7733f42cedc2b10d0bae8a2cb110ac281a704a447bc96707cc",
            ),
            (
                65536,
                "daa645091f5ff614faf21f2788b13686d7b8801881d9683e9e30f8c8c5e99f09",
            ),
            (
                65537,
                "6ec1ef1b6d6a384fb99207d184154224b90c67f752369acac37c5c27b7e41e14",
            ),
            (
                131072,
                "703a75d3f58c868b0c0eda6770208cf875d71b2c1bad8d04eb0b9b4771fbcab5",
            ),
            (
                131073,
                "bbe770137e1d30e7aa974c28f58cd7af65fa41e86e02319e38b025eb733acf85",
            ),
            (
                139387,
                "62a174f179e3510fa7baccbf101c7182f6ff2bb8d0349c51dbf5e0b323e28688",
            ),
        ];
        let dir = tempfile::tempdir().unwrap();
        for (size, expected) in cases {
            let path = dir.path().join(format!("size_{size}.bin"));
            let data: Vec<u8> = (0..size).map(|i| ((i * 37 + 11) % 256) as u8).collect();
            std::fs::write(&path, &data).unwrap();
            let hash = compute_partial_hash(&path).unwrap();
            assert_eq!(hash.file_size, size as u64, "size {size}");
            assert_eq!(hash.sha256_hex, expected, "size {size}");
        }
    }

    #[test]
    fn identical_content_produces_identical_hash() {
        let dir = std::env::temp_dir().join("autosubsync_hash_test");
        let _ = std::fs::create_dir_all(&dir);
        let a = dir.join("a.bin");
        let b = dir.join("b.bin");
        let payload = vec![42u8; HASH_CHUNK_SIZE * 2 + 123];
        std::fs::File::create(&a)
            .unwrap()
            .write_all(&payload)
            .unwrap();
        std::fs::File::create(&b)
            .unwrap()
            .write_all(&payload)
            .unwrap();

        let ha = compute_partial_hash(&a).unwrap();
        let hb = compute_partial_hash(&b).unwrap();
        assert_eq!(ha, hb);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
