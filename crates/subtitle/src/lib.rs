// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure-Rust subtitle encoding detection/override, millisecond shifting,
//! format conversion, retiming, and repair.

pub mod convert;
pub mod encoding;
pub mod repair;
pub mod retime;
pub mod shift;

use thiserror::Error;

/// Errors returned by subtitle parsing, encoding, shifting, retiming, repairing, or conversion.
#[derive(Debug, Error)]
pub enum SubtitleError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Unsupported subtitle format: {0}")]
    UnsupportedFormat(String),
    #[error("Unknown encoding override: {0}")]
    UnknownEncoding(String),
    #[error("Failed to parse subtitle: {0}")]
    Parse(String),
}
