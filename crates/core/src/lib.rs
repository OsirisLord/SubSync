// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — workspace core module exports

//! Core domain types, filename pairing, and content-based hashing for `SubSync`.

pub mod hash;
pub mod pairing;
pub mod paths;
pub mod types;

pub use hash::{PartialFileHash, compute_partial_hash};
pub use pairing::{
    PairingResult, calculate_file_similarity, effective_basename, is_image_subtitle_file,
    is_reference_media_file, is_subtitle_file, pair_folder, pair_folders, pair_paths,
};
pub use paths::{pick_unique_path, pick_unique_path_reserved};
pub use types::{
    CoreError, EngineId, OutputEncoding, ProgressEvent, ReferenceKind, SaveMode, SubtitleFormat,
    SyncOutcome, SyncStatus,
};
