// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — engine abstraction layer for staged native Rust engines (ADR-002)

//! Synchronization engine traits, automatic selector, and staged native Rust engine implementations.

pub mod alass;
pub mod ffsubsync_native;
pub mod selector;
pub mod traits;

pub use alass::AlassEngine;
pub use ffsubsync_native::{
    compute_energy_vad, cross_correlate_offset_bins, rasterize_cues, search_best_offset_and_ratio,
    NativeFfsubsyncEngine, SignalMatch,
};
pub use selector::{select_engines, SelectionPlan};
pub use traits::{EngineCapabilities, EngineError, EngineInfo, SyncEngine, SyncRequest};
