// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — JSON settings persistence, portable mode, and pure-Rust NDJSON dedup store

//! Configuration persistence and lightweight pure-Rust deduplication store (no C SQLite needed).

use autosubsync_core::{EngineId, OutputEncoding, PartialFileHash, SaveMode};
use autosubsync_platform::{atomic_write, default_config_dir, portable_data_dir, PlatformError};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Configuration and store errors.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Platform error: {0}")]
    Platform(#[from] PlatformError),
}

/// Persistent application settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub output_encoding: OutputEncoding,
    pub encoding_override: Option<String>,
    pub language_hint: Option<String>,
    pub save_mode: SaveMode,
    pub destination_folder: Option<String>,
    pub preferred_engine: Option<EngineId>,
    pub always_on_top: bool,
    pub dark_theme: bool,
    pub portable_mode: bool,
    pub auto_extract_embedded_subtitles: bool,
    pub skip_processed_duplicates: bool,
    pub custom_engine_args: std::collections::BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            output_encoding: OutputEncoding::Utf8Bom,
            encoding_override: None,
            language_hint: None,
            save_mode: SaveMode::SameFolder,
            destination_folder: None,
            preferred_engine: None,
            always_on_top: false,
            dark_theme: true,
            portable_mode: false,
            auto_extract_embedded_subtitles: true,
            skip_processed_duplicates: false,
            custom_engine_args: std::collections::BTreeMap::new(),
        }
    }
}

impl AppConfig {
    /// Resolve the active config directory (portable folder wins when present).
    pub fn active_dir() -> Result<PathBuf, ConfigError> {
        if let Some(dir) = portable_data_dir() {
            return Ok(dir);
        }
        Ok(default_config_dir()?)
    }

    /// Load config from `path`, returning defaults if the file does not exist yet.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Persist config atomically to `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let json = serde_json::to_vec_pretty(self)?;
        atomic_write(path, &json)?;
        Ok(())
    }
}

/// Lightweight pure-Rust NDJSON deduplication index replacing C-compiled SQLite `bundled`.
#[derive(Debug, Default)]
pub struct DedupStore {
    seen: HashSet<String>,
    path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct DedupEntry {
    file_size: u64,
    sha256_hex: String,
    filename: String,
}

impl DedupStore {
    /// Load an existing NDJSON dedup index from `path` (or start empty).
    pub fn open(path: PathBuf) -> Result<Self, ConfigError> {
        let mut seen = HashSet::new();
        if path.exists() {
            let content = std::fs::read_to_string(&path)?;
            for line in content.lines() {
                if let Ok(entry) = serde_json::from_str::<DedupEntry>(line) {
                    seen.insert(entry.sha256_hex);
                }
            }
        }
        Ok(Self { seen, path })
    }

    /// Check whether a file fingerprint has already been processed.
    #[must_use]
    pub fn contains(&self, hash: &PartialFileHash) -> bool {
        self.seen.contains(&hash.sha256_hex)
    }

    /// Record a processed file fingerprint and append it to the store.
    pub fn insert(&mut self, hash: &PartialFileHash, filename: &str) -> Result<(), ConfigError> {
        if !self.seen.insert(hash.sha256_hex.clone()) {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let entry = DedupEntry {
            file_size: hash.file_size,
            sha256_hex: hash.sha256_hex.clone(),
            filename: filename.to_string(),
        };
        let mut line = serde_json::to_string(&entry)?;
        line.push('\n');
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let cfg = AppConfig {
            output_encoding: OutputEncoding::Utf8,
            encoding_override: Some("windows-1254".into()),
            always_on_top: true,
            ..Default::default()
        };
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded.output_encoding, OutputEncoding::Utf8);
        assert_eq!(loaded.encoding_override.as_deref(), Some("windows-1254"));
        assert!(loaded.always_on_top);
    }

    #[test]
    fn dedup_store_persists_entries() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("processed.ndjson");
        let hash = PartialFileHash {
            file_size: 1234,
            sha256_hex: "abc123".into(),
        };
        {
            let mut store = DedupStore::open(path.clone()).unwrap();
            assert!(!store.contains(&hash));
            store.insert(&hash, "movie.mkv").unwrap();
            assert!(store.contains(&hash));
        }
        let reloaded = DedupStore::open(path).unwrap();
        assert!(reloaded.contains(&hash));
    }
}
