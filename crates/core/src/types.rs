// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — domain models and error types

//! Shared domain models and error types.

use serde::{Deserialize, Serialize};
use std::path::Path;
use thiserror::Error;

/// Errors originating from core domain operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unsupported subtitle format: {0}")]
    UnsupportedFormat(String),
    #[error("Invalid input: {0}")]
    InvalidInput(String),
}

/// Supported subtitle container/text formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubtitleFormat {
    Srt,
    Vtt,
    Ass,
    Ssa,
    Sub,
    Sbv,
    Ttml,
    Dfxp,
    Itt,
    Stl,
    Smi,
}

impl SubtitleFormat {
    /// Detect format from a file path extension (case-insensitive).
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::from_extension(&ext)
    }

    /// Detect format from a bare extension string (with or without leading dot).
    #[must_use]
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "ass" => Some(Self::Ass),
            "ssa" => Some(Self::Ssa),
            "sub" => Some(Self::Sub),
            "sbv" => Some(Self::Sbv),
            "ttml" => Some(Self::Ttml),
            "dfxp" => Some(Self::Dfxp),
            "itt" => Some(Self::Itt),
            "stl" => Some(Self::Stl),
            "smi" => Some(Self::Smi),
            _ => None,
        }
    }

    /// Canonical lowercase extension without leading dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ass => "ass",
            Self::Ssa => "ssa",
            Self::Sub => "sub",
            Self::Sbv => "sbv",
            Self::Ttml => "ttml",
            Self::Dfxp => "dfxp",
            Self::Itt => "itt",
            Self::Stl => "stl",
            Self::Smi => "smi",
        }
    }
}

/// Kind of reference input supplied for synchronization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceKind {
    Video,
    Audio,
    Subtitle,
}

/// Supported synchronization engines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EngineId {
    Alass,
    Ffsubsync,
    Lapse,
    Autosubsync,
}

impl EngineId {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Alass => "alass",
            Self::Ffsubsync => "ffsubsync",
            Self::Lapse => "lapse",
            Self::Autosubsync => "subsync",
        }
    }
}

impl std::fmt::Display for EngineId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for EngineId {
    type Err = CoreError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "alass" => Ok(Self::Alass),
            "ffsubsync" => Ok(Self::Ffsubsync),
            "lapse" => Ok(Self::Lapse),
            "subsync" | "autosubsync" => Ok(Self::Autosubsync),
            _ => Err(CoreError::InvalidInput(format!(
                "Unknown sync tool: {}",
                value.trim()
            ))),
        }
    }
}

/// Configurable output encoding mode (ADR-003).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OutputEncoding {
    /// UTF-8 with BOM (legacy `AutoSubSync` v6.7 default).
    #[default]
    #[serde(rename = "utf_8_sig", alias = "utf8_bom")]
    Utf8Bom,
    /// UTF-8 without BOM (preferred by many modern players).
    #[serde(rename = "utf_8", alias = "utf8")]
    Utf8,
    /// Preserve detected input encoding when possible.
    #[serde(rename = "same_as_input")]
    SameAsInput,
    /// Do not re-encode output.
    #[serde(rename = "disabled")]
    Disabled,
}

/// Output path placement mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SaveMode {
    #[default]
    #[serde(rename = "save_next_to_input_subtitle", alias = "same_folder")]
    SameFolder,
    #[serde(rename = "overwrite_input_subtitle", alias = "overwrite_input")]
    OverwriteInput,
    #[serde(rename = "save_next_to_video", alias = "next_to_video")]
    NextToVideo,
    #[serde(
        rename = "save_next_to_video_with_same_filename",
        alias = "next_to_video_same_name"
    )]
    NextToVideoSameName,
    #[serde(rename = "save_to_desktop")]
    Desktop,
    #[serde(rename = "select_destination_folder", alias = "destination_folder")]
    DestinationFolder,
}

impl SaveMode {
    /// Parse a legacy JSON config save-location label.
    #[must_use]
    pub fn from_legacy_label(label: &str) -> Option<Self> {
        match label.trim() {
            "save_next_to_input_subtitle" | "same_folder" => Some(Self::SameFolder),
            "overwrite_input_subtitle" | "overwrite_input" => Some(Self::OverwriteInput),
            "save_next_to_video" | "next_to_video" => Some(Self::NextToVideo),
            "save_next_to_video_with_same_filename" | "next_to_video_same_name" => {
                Some(Self::NextToVideoSameName)
            }
            "save_to_desktop" => Some(Self::Desktop),
            "select_destination_folder" | "destination_folder" => Some(Self::DestinationFolder),
            _ => None,
        }
    }

    /// Legacy JSON config label for this save mode.
    #[must_use]
    pub fn legacy_label(self) -> &'static str {
        match self {
            Self::SameFolder => "save_next_to_input_subtitle",
            Self::OverwriteInput => "overwrite_input_subtitle",
            Self::NextToVideo => "save_next_to_video",
            Self::NextToVideoSameName => "save_next_to_video_with_same_filename",
            Self::Desktop => "save_to_desktop",
            Self::DestinationFolder => "select_destination_folder",
        }
    }
}

/// Final disposition of a sync operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    Success,
    NeedsReview,
    Failed,
    Cancelled,
}

/// Structured result of a single sync operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncOutcome {
    pub status: SyncStatus,
    pub engine: Option<EngineId>,
    pub output_path: Option<String>,
    pub message: String,
    pub offset_ms: Option<i64>,
    pub elapsed_ms: u64,
    pub fallback_used: bool,
    pub reason: String,
}

/// Progress update emitted on `std::sync::mpsc` channels to CLI or GUI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ProgressEvent {
    Started {
        label: String,
    },
    Percent {
        percent: u8,
        stage: String,
    },
    Log {
        line: String,
    },
    ItemComplete {
        index: usize,
        total: usize,
        outcome: SyncOutcome,
    },
    Finished {
        total: usize,
        succeeded: usize,
        needs_review: usize,
        failed: usize,
    },
}
