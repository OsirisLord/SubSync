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

/// Compute a partial SHA-256 fingerprint over `file_size || first 64KB || last 64KB`.
pub fn compute_partial_hash(path: &Path) -> Result<PartialFileHash, CoreError> {
    let mut file = File::open(path)?;
    let file_size = file.metadata()?.len();

    let mut hasher = Sha256::new();
    hasher.update(file_size.to_le_bytes());

    let mut buf = vec![0u8; HASH_CHUNK_SIZE];
    let head_len = file.read(&mut buf)?;
    hasher.update(&buf[..head_len]);

    if file_size > HASH_CHUNK_SIZE as u64 {
        let seek_pos = file_size.saturating_sub(HASH_CHUNK_SIZE as u64);
        file.seek(SeekFrom::Start(seek_pos))?;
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
