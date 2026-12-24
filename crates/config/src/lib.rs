// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — JSON settings persistence, portable mode, and pure-Rust NDJSON dedup store

//! Configuration persistence and lightweight pure-Rust deduplication store (no C SQLite needed).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use subsync_core::{OutputEncoding, PartialFileHash, SaveMode};
use subsync_platform::{
    PlatformError, atomic_write, default_config_dir, legacy_default_config_dirs, portable_data_dir,
    resolve_config_dir,
};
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

/// One recently processed reference/subtitle pair shown on the desktop home
/// screen so a previous job can be reopened with a single click.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecentItem {
    /// Reference video, audio, or subtitle path.
    pub reference: String,
    /// Subtitle path that was synchronized.
    pub subtitle: String,
}

/// Persistent application settings.
/// JSON keys follow the legacy `AutoSubSync` config names for compatibility.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Recently used reference/subtitle pairs (desktop recents list).
    pub recent_files: Vec<RecentItem>,
    /// UI language/locale (legacy key; desktop UI currently renders English).
    pub language: String,
    /// Persist GUI setting changes immediately (legacy key).
    #[serde(rename = "remember_changes")]
    pub remember_changes: bool,
    /// Legacy batch-mode toggle.
    #[serde(rename = "batch_mode")]
    pub batch_mode: bool,
    /// Auto-rename bracketed files (legacy GUI option).
    #[serde(rename = "auto_rename_bracket_paths")]
    pub auto_rename_bracket_paths: bool,
    /// Do not prompt before alass renames a subtitle (legacy GUI option).
    #[serde(rename = "disable_alass_rename_prompt")]
    pub disable_alass_rename_prompt: bool,
    /// Last LAPSE version marker (legacy key).
    #[serde(rename = "lapse_skip_version")]
    pub lapse_skip_version: String,
    /// Last directory used in file dialogs.
    #[serde(rename = "last_used_dir")]
    pub last_used_dir: Option<String>,
    /// Preferred sync engine name (`ffsubsync`, `alass`, `lapse`, `subsync`, or `auto`).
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
    /// Check for stable updates at startup; installation always requires an explicit user action.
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
    /// Fallback preference for using embedded subtitle streams as sync
    /// references when the selected tool supports it. Per-tool
    /// `*_check_video_for_subtitles` keys take precedence.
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
    /// Legacy per-engine extra CLI arguments (`alass_arguments`).
    #[serde(rename = "alass_arguments")]
    pub alass_arguments: String,
    /// Legacy per-engine extra CLI arguments (`ffsubsync_arguments`).
    #[serde(rename = "ffsubsync_arguments")]
    pub ffsubsync_arguments: String,
    /// Legacy per-engine extra CLI arguments (`lapse_arguments`).
    #[serde(rename = "lapse_arguments")]
    pub lapse_arguments: String,
    /// Legacy per-engine extra CLI arguments (`autosubsync_arguments`).
    #[serde(rename = "autosubsync_arguments")]
    pub autosubsync_arguments: String,
    /// Legacy ffsubsync option: disable framerate correction.
    #[serde(rename = "ffsubsync_dont_fix_framerate")]
    pub ffsubsync_dont_fix_framerate: bool,
    /// Legacy ffsubsync option: use golden-section search.
    #[serde(rename = "ffsubsync_use_golden_section")]
    pub ffsubsync_use_golden_section: bool,
    /// Legacy ffsubsync option: use embedded PGS subtitle timings as fallback.
    #[serde(rename = "ffsubsync_use_pgs_subtitles")]
    pub ffsubsync_use_pgs_subtitles: bool,
    /// Legacy ffsubsync option: multi-segment sync.
    #[serde(rename = "ffsubsync_multi_segment_sync")]
    pub ffsubsync_multi_segment_sync: bool,
    /// Legacy ffsubsync option: split penalty.
    #[serde(rename = "ffsubsync_split_penalty")]
    pub ffsubsync_split_penalty: i64,
    /// Legacy ffsubsync option: VAD backend.
    #[serde(rename = "ffsubsync_vad")]
    pub ffsubsync_vad: String,
    /// Legacy ffsubsync option: skip sync on low quality.
    #[serde(rename = "ffsubsync_skip_sync_on_low_quality")]
    pub ffsubsync_skip_sync_on_low_quality: bool,
    /// Legacy ffsubsync option: quality max offset seconds.
    #[serde(rename = "ffsubsync_quality_max_offset_seconds")]
    pub ffsubsync_quality_max_offset_seconds: i64,
    /// Legacy ffsubsync option: max offset seconds.
    #[serde(rename = "ffsubsync_max_offset_seconds")]
    pub ffsubsync_max_offset_seconds: i64,
    /// Legacy ffsubsync option: segment count.
    #[serde(rename = "ffsubsync_segment_count")]
    pub ffsubsync_segment_count: i64,
    /// Legacy ffsubsync option: skip intro/outro.
    #[serde(rename = "ffsubsync_skip_intro_outro")]
    pub ffsubsync_skip_intro_outro: bool,
    /// Legacy ffsubsync option: audio track index (-1 = auto).
    #[serde(rename = "ffsubsync_audio_track")]
    pub ffsubsync_audio_track: i64,
    /// Legacy ffsubsync option: max duration seconds (0 = unlimited).
    #[serde(rename = "ffsubsync_max_duration_seconds")]
    pub ffsubsync_max_duration_seconds: i64,
    /// Legacy ffsubsync option: strict decoding.
    #[serde(rename = "ffsubsync_strict")]
    pub ffsubsync_strict: bool,
    /// Legacy LAPSE option: check embedded subtitles.
    #[serde(rename = "lapse_check_video_for_subtitles")]
    pub lapse_check_video_for_subtitles: bool,
    /// Legacy LAPSE option: use whisper.
    #[serde(rename = "lapse_use_whisper")]
    pub lapse_use_whisper: bool,
    /// Legacy LAPSE option: disable cache.
    #[serde(rename = "lapse_no_cache")]
    pub lapse_no_cache: bool,
    /// Legacy LAPSE option: split penalty.
    #[serde(rename = "lapse_split_penalty")]
    pub lapse_split_penalty: i64,
    /// Legacy LAPSE option: mode.
    #[serde(rename = "lapse_mode")]
    pub lapse_mode: String,
    /// Legacy LAPSE option: force.
    #[serde(rename = "lapse_force")]
    pub lapse_force: bool,
    /// Legacy LAPSE option: strict.
    #[serde(rename = "lapse_strict")]
    pub lapse_strict: bool,
    /// Legacy LAPSE option: snap.
    #[serde(rename = "lapse_snap")]
    pub lapse_snap: bool,
    /// Legacy LAPSE option: no sidecar.
    #[serde(rename = "lapse_no_sidecar")]
    pub lapse_no_sidecar: bool,
    /// Legacy LAPSE option: confidence.
    #[serde(rename = "lapse_confidence")]
    pub lapse_confidence: i64,
    /// Legacy LAPSE option: audio track (-1 = auto).
    #[serde(rename = "lapse_audio_track")]
    pub lapse_audio_track: i64,
    /// Legacy LAPSE option: subtitle track (-1 = auto).
    #[serde(rename = "lapse_sub_track")]
    pub lapse_sub_track: i64,
    /// Legacy LAPSE option: minimum shift.
    #[serde(rename = "lapse_min_shift")]
    pub lapse_min_shift: i64,
    /// Legacy alass option: check embedded subtitles.
    #[serde(rename = "alass_check_video_for_subtitles")]
    pub alass_check_video_for_subtitles: bool,
    /// Legacy alass option: disable FPS guessing.
    #[serde(rename = "alass_disable_fps_guessing")]
    pub alass_disable_fps_guessing: bool,
    /// Legacy alass option: disable speed optimization.
    #[serde(rename = "alass_disable_speed_optimization")]
    pub alass_disable_speed_optimization: bool,
    /// Legacy alass option: split penalty.
    #[serde(rename = "alass_split_penalty")]
    pub alass_split_penalty: i64,
    /// Legacy alass option: allow negative timestamps.
    #[serde(rename = "alass_allow_negative_timestamps")]
    pub alass_allow_negative_timestamps: bool,
    /// Legacy alass option: interval.
    #[serde(rename = "alass_interval")]
    pub alass_interval: i64,
    /// Legacy alass option: subtitle FPS increment.
    #[serde(rename = "alass_sub_fps_inc")]
    pub alass_sub_fps_inc: String,
    /// Legacy `AutoSubSync` engine option: check embedded subtitles.
    #[serde(rename = "autosubsync_check_video_for_subtitles")]
    pub autosubsync_check_video_for_subtitles: bool,
    /// Legacy `AutoSubSync` engine option: max shift seconds.
    #[serde(rename = "autosubsync_max_shift_secs")]
    pub autosubsync_max_shift_secs: i64,
    /// Legacy `AutoSubSync` engine option: parallelism.
    #[serde(rename = "autosubsync_parallelism")]
    pub autosubsync_parallelism: i64,
    /// Legacy `AutoSubSync` engine option: fixed skew (`auto` or seconds).
    #[serde(rename = "autosubsync_fixed_skew")]
    pub autosubsync_fixed_skew: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            language: "en_US".into(),
            remember_changes: true,
            batch_mode: false,
            auto_rename_bracket_paths: false,
            disable_alass_rename_prompt: false,
            lapse_skip_version: String::new(),
            last_used_dir: None,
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
            alass_arguments: String::new(),
            ffsubsync_arguments: String::new(),
            lapse_arguments: String::new(),
            autosubsync_arguments: String::new(),
            ffsubsync_dont_fix_framerate: false,
            ffsubsync_use_golden_section: false,
            ffsubsync_use_pgs_subtitles: true,
            ffsubsync_multi_segment_sync: false,
            ffsubsync_split_penalty: -1,
            ffsubsync_vad: "default".into(),
            ffsubsync_skip_sync_on_low_quality: false,
            ffsubsync_quality_max_offset_seconds: 30,
            ffsubsync_max_offset_seconds: 60,
            ffsubsync_segment_count: 8,
            ffsubsync_skip_intro_outro: false,
            ffsubsync_audio_track: -1,
            ffsubsync_max_duration_seconds: 0,
            ffsubsync_strict: false,
            lapse_check_video_for_subtitles: true,
            lapse_use_whisper: false,
            lapse_no_cache: false,
            lapse_split_penalty: 6,
            lapse_mode: "auto".into(),
            lapse_force: false,
            lapse_strict: false,
            lapse_snap: false,
            lapse_no_sidecar: false,
            lapse_confidence: 8,
            lapse_audio_track: -1,
            lapse_sub_track: -1,
            lapse_min_shift: 1,
            alass_check_video_for_subtitles: true,
            alass_disable_fps_guessing: false,
            alass_disable_speed_optimization: false,
            alass_split_penalty: 7,
            alass_allow_negative_timestamps: false,
            alass_interval: 1,
            alass_sub_fps_inc: "30.0".into(),
            autosubsync_check_video_for_subtitles: true,
            autosubsync_max_shift_secs: 20,
            autosubsync_parallelism: 3,
            autosubsync_fixed_skew: "auto".into(),
        }
    }
}

impl AppConfig {
    /// Resolve the active config directory.
    ///
    /// Portable folder wins when present (including the legacy `AutoSubSync_data`
    /// folder). Otherwise the new `SubSync` system config directory is used unless
    /// it has no `config.json` yet while a legacy `AutoSubSync` config directory
    /// does, in which case the legacy file is reused in place.
    pub fn active_dir() -> Result<PathBuf, ConfigError> {
        if let Some(dir) = portable_data_dir() {
            return Ok(dir);
        }
        let system = default_config_dir()?;
        let legacy = legacy_default_config_dirs();
        Ok(resolve_config_dir(system, &legacy))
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

    /// Default config represented as a JSON object (used by `subsync-cli config`).
    #[must_use]
    pub fn default_raw() -> Map<String, Value> {
        match serde_json::to_value(Self::default()) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        }
    }

    /// Legacy per-engine additional CLI arguments string for `engine`.
    #[must_use]
    pub fn engine_arguments(&self, engine: &str) -> &str {
        match engine.trim().to_ascii_lowercase().as_str() {
            "alass" => &self.alass_arguments,
            "ffsubsync" => &self.ffsubsync_arguments,
            "lapse" => &self.lapse_arguments,
            "subsync" | "autosubsync" => &self.autosubsync_arguments,
            _ => "",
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
    if let Ok(f) = trimmed.parse::<f64>()
        && let Some(num) = serde_json::Number::from_f64(f)
    {
        return Value::Number(num);
    }
    if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
        return value;
    }
    Value::String(raw.to_string())
}

/// Lightweight pure-Rust NDJSON deduplication index replacing C-compiled SQLite `bundled`.
#[derive(Debug, Default)]
pub struct DedupStore {
    entries: HashMap<String, DedupEntry>,
    path: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DedupEntry {
    file_size: u64,
    sha256_hex: String,
    filename: String,
}

impl DedupStore {
    /// Load an existing NDJSON dedup index from `path` (or start empty).
    pub fn open(path: PathBuf) -> Result<Self, ConfigError> {
        let mut entries = HashMap::new();
        if path.exists() {
            let content = std::fs::read_to_string(&path)?;
            for line in content.lines() {
                if let Ok(entry) = serde_json::from_str::<DedupEntry>(line) {
                    entries.insert(entry.sha256_hex.clone(), entry);
                }
            }
        }
        Ok(Self { entries, path })
    }

    /// Path of the backing NDJSON file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Number of recorded processed items.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the store has no recorded items.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Check whether a file fingerprint has already been processed.
    #[must_use]
    pub fn contains(&self, hash: &PartialFileHash) -> bool {
        self.entries.contains_key(&hash.sha256_hex)
    }

    /// Record a processed file fingerprint and append it to the store.
    pub fn insert(&mut self, hash: &PartialFileHash, filename: &str) -> Result<(), ConfigError> {
        use std::io::Write;
        let entry = DedupEntry {
            file_size: hash.file_size,
            sha256_hex: hash.sha256_hex.clone(),
            filename: filename.to_string(),
        };
        if self.entries.contains_key(&hash.sha256_hex) {
            return Ok(());
        }
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut line = serde_json::to_string(&entry)?;
        line.push('\n');
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?;
        file.write_all(line.as_bytes())?;
        self.entries.insert(hash.sha256_hex.clone(), entry);
        Ok(())
    }

    /// Remove one fingerprint from the store and rewrite the backing file.
    /// Returns `true` when an entry was actually removed.
    pub fn remove(&mut self, hash: &PartialFileHash) -> Result<bool, ConfigError> {
        if self.entries.remove(&hash.sha256_hex).is_none() {
            return Ok(false);
        }
        self.rewrite()?;
        Ok(true)
    }

    /// Clear all recorded fingerprints, rewriting the backing file. Returns the
    /// number of removed entries.
    pub fn clear(&mut self) -> Result<usize, ConfigError> {
        let removed = self.entries.len();
        self.entries.clear();
        self.rewrite()?;
        Ok(removed)
    }

    fn rewrite(&self) -> Result<(), ConfigError> {
        let mut out = String::new();
        let mut keys: Vec<&String> = self.entries.keys().collect();
        keys.sort();
        for key in keys {
            if let Some(entry) = self.entries.get(key) {
                out.push_str(&serde_json::to_string(entry)?);
                out.push('\n');
            }
        }
        atomic_write(&self.path, out.as_bytes())?;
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
    fn default_config_exposes_all_legacy_keys() {
        let raw = AppConfig::default_raw();
        for key in [
            "recent_files",
            "language",
            "sync_tool",
            "automatic_save_location",
            "automatic_save_folder",
            "manual_save_location",
            "remember_changes",
            "check_updates_startup",
            "batch_mode",
            "add_tool_prefix",
            "custom_suffix",
            "backup_subtitles_before_overwriting",
            "keep_extracted_subtitles",
            "sync_extracted_tracks_against_audio",
            "keep_converted_subtitles",
            "keep_converted_audio_files",
            "output_subtitle_encoding",
            "add_ms_prefix_to_filename",
            "keep_log_records",
            "always_on_top",
            "theme",
            "skip_previously_processed_videos",
            "auto_rename_bracket_paths",
            "disable_alass_rename_prompt",
            "lapse_skip_version",
            "last_used_dir",
            "ffsubsync_dont_fix_framerate",
            "ffsubsync_use_golden_section",
            "ffsubsync_use_pgs_subtitles",
            "ffsubsync_multi_segment_sync",
            "ffsubsync_split_penalty",
            "ffsubsync_vad",
            "ffsubsync_skip_sync_on_low_quality",
            "ffsubsync_quality_max_offset_seconds",
            "ffsubsync_max_offset_seconds",
            "ffsubsync_segment_count",
            "ffsubsync_skip_intro_outro",
            "ffsubsync_audio_track",
            "ffsubsync_max_duration_seconds",
            "ffsubsync_strict",
            "lapse_check_video_for_subtitles",
            "lapse_use_whisper",
            "lapse_no_cache",
            "lapse_split_penalty",
            "lapse_mode",
            "lapse_force",
            "lapse_strict",
            "lapse_snap",
            "lapse_no_sidecar",
            "lapse_confidence",
            "lapse_audio_track",
            "lapse_sub_track",
            "lapse_min_shift",
            "alass_check_video_for_subtitles",
            "alass_disable_fps_guessing",
            "alass_disable_speed_optimization",
            "alass_split_penalty",
            "alass_allow_negative_timestamps",
            "alass_interval",
            "alass_sub_fps_inc",
            "autosubsync_check_video_for_subtitles",
            "autosubsync_max_shift_secs",
            "autosubsync_parallelism",
            "autosubsync_fixed_skew",
            "alass_arguments",
            "ffsubsync_arguments",
            "lapse_arguments",
            "autosubsync_arguments",
        ] {
            assert!(raw.contains_key(key), "missing default key: {key}");
        }
        assert_eq!(raw["language"], "en_US");
        assert_eq!(raw["remember_changes"], true);
        assert_eq!(raw["output_subtitle_encoding"], "utf_8_sig");
        assert_eq!(raw["ffsubsync_vad"], "default");
        assert_eq!(raw["alass_split_penalty"], 7);
        assert_eq!(raw["autosubsync_fixed_skew"], "auto");
        assert_eq!(raw["alass_arguments"], "");
    }

    #[test]
    fn loads_legacy_engine_arguments_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(
            &path,
            r#"{
                "alass_arguments": "--sub-fps-inc 25.0",
                "ffsubsync_arguments": "--gss",
                "lapse_arguments": "--strict",
                "autosubsync_arguments": "--max_shift_secs 12"
            }"#,
        )
        .unwrap();
        let cfg = AppConfig::load_from(&path).unwrap();
        assert_eq!(cfg.engine_arguments("alass"), "--sub-fps-inc 25.0");
        assert_eq!(cfg.engine_arguments("ffsubsync"), "--gss");
        assert_eq!(cfg.engine_arguments("lapse"), "--strict");
        assert_eq!(cfg.engine_arguments("subsync"), "--max_shift_secs 12");
        assert_eq!(cfg.engine_arguments("autosubsync"), "--max_shift_secs 12");
    }

    #[test]
    fn loads_legacy_config_with_extra_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        let legacy = r#"{
            "language": "en_US",
            "sync_tool": "alass",
            "automatic_save_location": "overwrite_input_subtitle",
            "output_subtitle_encoding": "utf_8",
            "auto_rename_bracket_paths": true,
            "ffsubsync_use_pgs_subtitles": false,
            "lapse_full_scan": false,
            "last_used_dir": "C:/Videos"
        }"#;
        std::fs::write(&path, legacy).unwrap();
        let cfg = AppConfig::load_from(&path).unwrap();
        assert_eq!(cfg.language, "en_US");
        assert_eq!(cfg.sync_tool, "alass");
        assert_eq!(cfg.save_mode, SaveMode::OverwriteInput);
        assert_eq!(cfg.output_encoding, OutputEncoding::Utf8);
        assert!(cfg.auto_rename_bracket_paths);
        assert!(!cfg.ffsubsync_use_pgs_subtitles);
        assert_eq!(cfg.last_used_dir.as_deref(), Some("C:/Videos"));
        // Unknown persisted keys stay visible through raw config reads.
        let effective = effective_raw_config(&path).unwrap();
        assert_eq!(effective["lapse_full_scan"], false);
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
            assert_eq!(store.len(), 1);
        }
        let reloaded = DedupStore::open(path).unwrap();
        assert!(reloaded.contains(&hash));
        assert_eq!(reloaded.len(), 1);
    }

    #[test]
    fn dedup_store_remove_and_clear_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("processed.ndjson");
        let first = PartialFileHash {
            file_size: 1,
            sha256_hex: "first".into(),
        };
        let second = PartialFileHash {
            file_size: 2,
            sha256_hex: "second".into(),
        };
        {
            let mut store = DedupStore::open(path.clone()).unwrap();
            store.insert(&first, "a.mkv").unwrap();
            store.insert(&second, "b.mkv").unwrap();
            assert!(store.remove(&first).unwrap());
            assert!(!store.remove(&first).unwrap());
            assert!(!store.contains(&first));
            assert!(store.contains(&second));
            assert_eq!(store.clear().unwrap(), 1);
            assert!(store.is_empty());
        }
        let reloaded = DedupStore::open(path).unwrap();
        assert!(reloaded.is_empty());
        assert!(!reloaded.contains(&second));
    }

    #[test]
    fn malformed_and_invalid_config_files_are_handled_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");

        // Missing and blank files fall back to defaults.
        assert_eq!(AppConfig::load_from(&path).unwrap().sync_tool, "ffsubsync");
        std::fs::write(&path, "  \r\n\t").unwrap();
        assert_eq!(AppConfig::load_from(&path).unwrap().sync_tool, "ffsubsync");
        assert!(load_raw_config(&path).unwrap().is_empty());

        // Corrupt JSON and wrong types return errors instead of panicking.
        std::fs::write(&path, "{truncated").unwrap();
        assert!(matches!(
            AppConfig::load_from(&path),
            Err(ConfigError::Json(_))
        ));
        assert!(matches!(load_raw_config(&path), Err(ConfigError::Json(_))));

        std::fs::write(&path, "[1,2,3]").unwrap();
        assert!(matches!(
            load_raw_config(&path),
            Err(ConfigError::InvalidConfig(_))
        ));
        assert!(AppConfig::load_from(&path).is_err());

        std::fs::write(
            &path,
            r#"{"sync_tool": 123, "ffsubsync_segment_count": "many"}"#,
        )
        .unwrap();
        assert!(matches!(
            AppConfig::load_from(&path),
            Err(ConfigError::Json(_))
        ));

        // Partially valid config with unknown fields still loads defaults for the rest.
        std::fs::write(&path, r#"{"sync_tool":"alass","future_option":true}"#).unwrap();
        let cfg = AppConfig::load_from(&path).unwrap();
        assert_eq!(cfg.sync_tool, "alass");
        assert_eq!(cfg.output_encoding, OutputEncoding::Utf8Bom);
    }

    #[test]
    fn dedup_store_tolerates_corrupt_lines_and_skips_duplicate_inserts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("processed.ndjson");
        let hash = PartialFileHash {
            file_size: 10,
            sha256_hex: "deadbeef".into(),
        };
        std::fs::write(
            &path,
            "not json\n{\"file_size\":10,\"sha256_hex\":\"deadbeef\",\"filename\":\"a.mkv\"}\n\n{\"half\":\n",
        )
        .unwrap();
        let mut store = DedupStore::open(path.clone()).unwrap();
        assert_eq!(store.len(), 1);
        assert!(store.contains(&hash));

        // Inserting an already-recorded fingerprint does not append a new line.
        store.insert(&hash, "a.mkv").unwrap();
        let lines = std::fs::read_to_string(&path).unwrap();
        assert_eq!(lines.lines().filter(|l| l.contains("deadbeef")).count(), 1);

        // Non-UTF-8 backing files surface an I/O error rather than panicking.
        let bad_path = dir.path().join("bad.ndjson");
        std::fs::write(&bad_path, [0xFF, 0xFE, 0x00]).unwrap();
        assert!(matches!(
            DedupStore::open(bad_path),
            Err(ConfigError::Io(_))
        ));
    }

    #[test]
    fn parse_config_value_handles_non_finite_and_json_values() {
        assert_eq!(parse_config_value("off"), Value::Bool(false));
        assert_eq!(parse_config_value(" 12.5 "), Value::from(12.5));
        assert_eq!(parse_config_value("nan"), Value::String("nan".into()));
        assert_eq!(parse_config_value("inf"), Value::String("inf".into()));
        assert_eq!(
            parse_config_value("[\"a\", 1]"),
            Value::Array(vec![Value::String("a".into()), Value::from(1)])
        );
        assert_eq!(
            parse_config_value("\"quoted\""),
            Value::String("quoted".into())
        );
    }
}
