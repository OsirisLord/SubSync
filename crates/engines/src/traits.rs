// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — shared SyncEngine trait and capability model

//! Common trait implemented by all synchronization engines.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Sender;
use subsync_core::{EngineId, OutputEncoding, ProgressEvent, ReferenceKind, SyncOutcome};
use thiserror::Error;

/// Errors raised while probing or executing a synchronization engine.
#[derive(Debug, Error)]
pub enum EngineError {
    #[error("Engine {0} is not available on this system")]
    Unavailable(EngineId),
    #[error("Incompatible reference kind {ref_kind:?} for engine {engine}")]
    Incompatible {
        engine: EngineId,
        ref_kind: ReferenceKind,
    },
    #[error("Operation cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Subtitle error: {0}")]
    Subtitle(#[from] subsync_subtitle::SubtitleError),
    #[error("Media error: {0}")]
    Media(#[from] subsync_media::MediaError),
    #[error("Platform error: {0}")]
    Platform(#[from] subsync_platform::PlatformError),
    #[error("Engine execution failed: {0}")]
    Failed(String),
}

/// Capabilities declared by a synchronization engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub supports_video_ref: bool,
    pub supports_audio_ref: bool,
    pub supports_subtitle_ref: bool,
    pub supports_framerate_search: bool,
}

impl EngineCapabilities {
    #[must_use]
    pub fn supports(self, kind: ReferenceKind) -> bool {
        match kind {
            ReferenceKind::Video => self.supports_video_ref,
            ReferenceKind::Audio => self.supports_audio_ref,
            ReferenceKind::Subtitle => self.supports_subtitle_ref,
        }
    }
}

/// Availability and metadata summary for CLI/GUI inspection.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EngineInfo {
    pub id: EngineId,
    pub available: bool,
    pub stage: &'static str,
    pub detail: String,
}

/// Parameters passed to a [`SyncEngine`] execution.
#[derive(Debug, Clone)]
pub struct SyncRequest {
    pub reference_path: PathBuf,
    pub reference_kind: ReferenceKind,
    pub subtitle_path: PathBuf,
    pub output_path: PathBuf,
    pub encoding_override: Option<String>,
    pub language_hint: Option<String>,
    pub output_encoding: OutputEncoding,
    pub custom_args: Vec<String>,
}

/// Emit a plain-language sync stage to an optional progress channel.
pub(crate) fn emit_stage(progress: Option<&Sender<ProgressEvent>>, percent: u8, stage: &str) {
    if let Some(tx) = progress {
        let _ = tx.send(ProgressEvent::Percent {
            percent,
            stage: stage.to_string(),
        });
    }
}

/// Common interface for all native and optional synchronization engines.
pub trait SyncEngine: Send + Sync {
    fn id(&self) -> EngineId;
    fn stage(&self) -> &'static str;
    fn capabilities(&self) -> EngineCapabilities;
    fn is_available(&self) -> bool;
    fn availability_detail(&self) -> String;

    /// Whether this engine can run against a specific reference kind on this
    /// machine. Engines whose external requirements depend on the reference
    /// kind (for example, audio extraction for video/audio references) override
    /// this so a native path can remain available without optional tools.
    fn is_available_for(&self, ref_kind: ReferenceKind) -> bool {
        self.is_available() && self.capabilities().supports(ref_kind)
    }
    fn synchronize(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
    ) -> Result<SyncOutcome, EngineError>;

    /// Execute synchronization while optionally reporting plain-language
    /// stages through `progress`. Engines that do not override this fall back
    /// to [`SyncEngine::synchronize`].
    fn synchronize_with_progress(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
        progress: Option<&Sender<ProgressEvent>>,
    ) -> Result<SyncOutcome, EngineError> {
        let _ = progress;
        self.synchronize(req, cancel)
    }

    fn info(&self) -> EngineInfo {
        EngineInfo {
            id: self.id(),
            available: self.is_available(),
            stage: self.stage(),
            detail: self.availability_detail(),
        }
    }
}
