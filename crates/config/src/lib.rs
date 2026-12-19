// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — JSON settings persistence, portable mode, and pure-Rust NDJSON dedup store

//! Configuration persistence and lightweight pure-Rust deduplication store (no C SQLite needed).

use autosubsync_core::{OutputEncoding, PartialFileHash, SaveMode};
use autosubsync_platform::{atomic_write, default_config_dir, portable_data_dir, PlatformError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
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
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

/// Persistent application settings.
/// JSON keys follow the legacy AutoSubSync config names for compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Preferred sync engine name (`ffsubsync`, `alass`, `lapse`, `autosubsync`, or `auto`).
    #[serde(rename = "sync_tool")]
    pub sync_tool: String,
    /// Where synchronized subtitles are written.
    #[serde(rename = "automatic_save_location")]
    pub save_mode: SaveMode,
    /// Destination folder when `save_mode` is `destination_folder`.
    #[serde(rename = "automatic_save_folder")]
    pub destination_folder: Option<String>,
    /// Output encoding policy (ADR-003).
    #[serde(rename = "output_subtitle_encoding")]
    pub output_encoding: OutputEncoding,
    /// Optional input encoding override (`windows-1254`, `utf-8`, ...).
    pub encoding_override: Option<String>,
    /// Optional chardetng language hint.
    pub language_hint: Option<String>,
    /// Desktop always-on-top preference.
    #[serde(rename = "always_on_top")]
    pub always_on_top: bool,
    /// Desktop dark theme preference.
    pub dark_theme: bool,
    /// Desktop theme preference (`system`, `dark`, `light`).
    pub theme: String,
    /// Where manually shifted subtitles are written.
    #[serde(rename = "manual_save_location")]
    pub manual_save_mode: SaveMode,
    /// Destination folder for manual shift when `manual_save_mode` is `DestinationFolder`.
    #[serde(rename = "manual_save_folder")]
    pub manual_destination_folder: Option<String>,
    /// Create `backup_<name>` copies before overwriting an existing subtitle.
    #[serde(rename = "backup_subtitles_before_overwriting")]
    pub backup_before_overwrite: bool,
    /// Prefix manually shifted filenames with `+Nms_` / `-Nms_`.
    #[serde(rename = "add_ms_prefix_to_filename")]
    pub add_ms_prefix: bool,
    /// Check for updates at startup (notify-only, ADR-004).
    #[serde(rename = "check_updates_startup")]
    pub check_updates_startup: bool,
    /// Keep converted temporary substitution files.
    #[serde(rename = "keep_converted_subtitles")]
    pub keep_converted_subtitles: bool,
    /// Keep converted temporary audio files.
    #[serde(rename = "keep_converted_audio_files")]
    pub keep_converted_audio_files: bool,
    /// Sync extracted embedded tracks against audio instead of reusing subtitle reference.
    #[serde(rename = "sync_extracted_tracks_against_audio")]
    pub sync_extracted_tracks_against_audio: bool,
    /// Keep per-run log records.
    #[serde(rename = "keep_log_records")]
    pub keep_log_records: bool,
    /// Library folders saved for batch loading.
    pub library_folders: Vec<String>,
    /// Portable data-folder mode preference.
    pub portable_mode: bool,
    /// Use embedded subtitle streams as sync references when available.
    #[serde(rename = "check_video_for_subtitles")]
    pub auto_extract_embedded_subtitles: bool,
    /// Skip previously processed reference media during batch runs.
    #[serde(rename = "skip_previously_processed_videos")]
    pub skip_processed_duplicates: bool,
    /// Keep extracted embedded subtitles instead of deleting them after sync.
    #[serde(rename = "keep_extracted_subtitles")]
    pub keep_extracted_subtitles: bool,
    /// Prefix output filenames with the selected tool name.
    #[serde(rename = "add_tool_prefix")]
    pub add_tool_prefix: bool,
    /// Custom suffix appended to output filenames.
    #[serde(rename = "custom_suffix")]
    pub custom_suffix: String,
    /// Per-engine additional CLI arguments.
    pub custom_engine_args: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            sync_tool: "ffsubsync".into(),
            save_mode: SaveMode::SameFolder,
            destination_folder: None,
            output_encoding: OutputEncoding::Utf8Bom,
            encoding_override: None,
            language_hint: None,
            always_on_top: false,
            dark_theme: true,
            theme: "system".into(),
            manual_save_mode: SaveMode::SameFolder,
            manual_destination_folder: None,
            backup_before_overwrite: true,
            add_ms_prefix: true,
            check_updates_startup: true,
            keep_converted_subtitles: false,
            keep_converted_audio_files: false,
            sync_extracted_tracks_against_audio: true,
            keep_log_records: true,
            library_folders: Vec::new(),
            portable_mode: false,
            auto_extract_embedded_subtitles: true,
            skip_processed_duplicates: true,
            keep_extracted_subtitles: false,
            add_tool_prefix: false,
            custom_suffix: String::new(),
            custom_engine_args: BTreeMap::new(),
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

    /// Default config file path (`<active_dir>/config.json`).
    pub fn config_path() -> Result<PathBuf, ConfigError> {
        Ok(Self::active_dir()?.join("config.json"))
    }

    /// Load config from `path`, returning defaults if the file does not exist yet.
    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        if raw.trim().is_empty() {
            return Ok(Self::default());
        }
        Ok(serde_json::from_str(&raw)?)
    }

    /// Persist config atomically to `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        let json = serde_json::to_vec_pretty(self)?;
        atomic_write(path, &json)?;
        Ok(())
    }

    /// Default config represented as a JSON object (used by `assy-cli config`).
    #[must_use]
    pub fn default_raw() -> Map<String, Value> {
        match serde_json::to_value(Self::default()) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }
}

/// Load the raw JSON object from `path`, returning an empty map when absent.
pub fn load_raw_config(path: &Path) -> Result<Map<String, Value>, ConfigError> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = std::fs::read_to_string(path)?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&raw)? {
        Value::Object(map) => Ok(map),
        _ => Err(ConfigError::InvalidConfig(
            "config root must be a JSON object".into(),
        )),
    }
}

/// Persist a raw JSON config object atomically.
pub fn save_raw_config(path: &Path, map: &Map<String, Value>) -> Result<(), ConfigError> {
    let bytes = serde_json::to_vec_pretty(&Value::Object(map.clone()))?;
    atomic_write(path, &bytes)?;
    Ok(())
}

/// Merge persisted raw config over the built-in defaults.
pub fn effective_raw_config(path: &Path) -> Result<Map<String, Value>, ConfigError> {
    let mut merged = AppConfig::default_raw();
    for (key, value) in load_raw_config(path)? {
        merged.insert(key, value);
    }
    Ok(merged)
}

/// Best-effort CLI value parsing: booleans, ints, floats, JSON, else string.
#[must_use]
pub fn parse_config_value(raw: &str) -> Value {
    let trimmed = raw.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" => return Value::Bool(true),
        "false" | "no" | "off" => return Value::Bool(false),
        _ => {}
    }
    if let Ok(i) = trimmed.parse::<i64>() {
        return Value::from(i);
    }
    if let Ok(f) = trimmed.parse::<f64>() {
        if let Some(num) = serde_json::Number::from_f64(f) {
            return Value::Number(num);
        }
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return value;
    }
    Value::String(raw.to_string())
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
            sync_tool: "alass".into(),
            encoding_override: Some("windows-1254".into()),
            always_on_top: true,
            ..Default::default()
        };
        cfg.save_to(&path).unwrap();
        let loaded = AppConfig::load_from(&path).unwrap();
        assert_eq!(loaded.output_encoding, OutputEncoding::Utf8);
        assert_eq!(loaded.sync_tool, "alass");
        assert_eq!(loaded.encoding_override.as_deref(), Some("windows-1254"));
        assert!(loaded.always_on_top);

        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["sync_tool"], "alass");
        assert_eq!(raw["always_on_top"], true);
    }

    #[test]
    fn raw_config_merges_defaults_and_accepts_legacy_encoding_label() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let mut raw = Map::new();
        raw.insert(
            "output_subtitle_encoding".into(),
            Value::String("utf_8_sig".into()),
        );
        raw.insert("sync_tool".into(), Value::String("alass".into()));
        save_raw_config(&path, &raw).unwrap();

        let effective = effective_raw_config(&path).unwrap();
        assert_eq!(effective["sync_tool"], "alass");
        assert_eq!(
            effective["automatic_save_location"],
            "save_next_to_input_subtitle"
        );
        assert_eq!(effective["output_subtitle_encoding"], "utf_8_sig");
        assert_eq!(effective["skip_previously_processed_videos"], true);
        assert!(effective.contains_key("custom_suffix"));

        let typed = AppConfig::load_from(&path).unwrap();
        assert_eq!(typed.output_encoding, OutputEncoding::Utf8Bom);
        assert_eq!(typed.sync_tool, "alass");
    }

    #[test]
    fn parses_cli_config_values() {
        assert_eq!(parse_config_value("true"), Value::Bool(true));
        assert_eq!(parse_config_value("42"), Value::from(42));
        assert_eq!(parse_config_value("alass"), Value::String("alass".into()));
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
