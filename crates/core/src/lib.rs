// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — workspace core module exports

//! Core domain types, filename pairing, and content-based hashing for AutoSubSyncRust.

pub mod hash;
pub mod pairing;
pub mod types;

pub use hash::{compute_partial_hash, PartialFileHash};
pub use pairing::{
    calculate_file_similarity, effective_basename, is_reference_media_file, is_subtitle_file,
    pair_folder, pair_folders, pair_paths, PairingResult,
};
pub use types::{
    CoreError, EngineId, OutputEncoding, ProgressEvent, ReferenceKind, SaveMode, SubtitleFormat,
    SyncOutcome, SyncStatus,
};
