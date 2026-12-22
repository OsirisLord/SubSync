// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — std::thread + mpsc synchronization orchestrator with fallback chain

//! Single and batch synchronization orchestration using `std::thread` + `std::sync::mpsc` (no `tokio`).

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use subsync_core::{
    EngineId, ProgressEvent, ReferenceKind, SubtitleFormat, SyncOutcome, SyncStatus,
};
use subsync_engines::{
    AlassEngine, NativeFfsubsyncEngine, SyncEngine, SyncRequest, select_engines,
};

pub mod reference;

pub use reference::{
    EXTRACTED_TRACK_PREFIX, PreparedReference, ReferenceOptions, SelectedExtractionResult,
    build_extracted_subtitle_path, extract_selected_embedded_subtitles, prepare_sync_reference,
    sanitize_language_tag, should_extract_subtitles,
};

/// Facade re-export: media helpers (audio wrapping, probing) stay reachable
/// through the orchestration layer without adding a direct dependency edge.
pub use subsync_media;

/// Infer [`ReferenceKind`] from a file path extension.
#[must_use]
pub fn classify_reference(path: &Path) -> ReferenceKind {
    if SubtitleFormat::from_path(path).is_some() {
        return ReferenceKind::Subtitle;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map_or_else(String::new, str::to_ascii_lowercase);
    match ext.as_str() {
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "oga" | "opus" | "wma" | "mka"
        | "aiff" | "aif" | "ape" => ReferenceKind::Audio,
        _ => ReferenceKind::Video,
    }
}

/// Build the default list of compiled engines.
#[must_use]
pub fn default_engines() -> Vec<Box<dyn SyncEngine>> {
    vec![
        Box::new(AlassEngine::default()),
        Box::new(NativeFfsubsyncEngine),
    ]
}

/// Execute a single sync request with automatic engine selection and ordered fallback.
pub fn run_sync(
    req: &SyncRequest,
    override_engine: Option<EngineId>,
    cancel: &AtomicBool,
    progress: Option<&Sender<ProgressEvent>>,
) -> SyncOutcome {
    if cancel.load(Ordering::Relaxed) {
        return SyncOutcome {
            status: SyncStatus::Cancelled,
            engine: None,
            output_path: None,
            message: "Cancelled before start".into(),
            offset_ms: None,
            elapsed_ms: 0,
            fallback_used: false,
            reason: "cancellation token set".into(),
        };
    }

    let engines = default_engines();
    let refs: Vec<&dyn SyncEngine> = engines.iter().map(Box::as_ref).collect();
    let plan = select_engines(&refs, req.reference_kind, override_engine);

    if let Some(tx) = progress {
        let _ = tx.send(ProgressEvent::Log {
            line: plan.rationale.clone(),
        });
    }

    if plan.order.is_empty() {
        return SyncOutcome {
            status: SyncStatus::Failed,
            engine: None,
            output_path: None,
            message: plan.rationale.clone(),
            offset_ms: None,
            elapsed_ms: 0,
            fallback_used: false,
            reason: plan.rationale,
        };
    }

    let mut errors = Vec::new();
    for (attempt, engine_id) in plan.order.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return SyncOutcome {
                status: SyncStatus::Cancelled,
                engine: Some(*engine_id),
                output_path: None,
                message: "Cancelled".into(),
                offset_ms: None,
                elapsed_ms: 0,
                fallback_used: attempt > 0,
                reason: "cancellation token set".into(),
            };
        }
        let Some(engine) = refs.iter().find(|e| e.id() == *engine_id) else {
            continue;
        };
        if let Some(tx) = progress {
            let _ = tx.send(ProgressEvent::Percent {
                percent: 15,
                stage: format!("Running {engine_id}..."),
            });
        }
        match engine.synchronize(req, cancel) {
            Ok(mut outcome) => {
                outcome.fallback_used = attempt > 0;
                if let Some(tx) = progress {
                    let _ = tx.send(ProgressEvent::Percent {
                        percent: 100,
                        stage: "Done".into(),
                    });
                }
                return outcome;
            }
            Err(err) => {
                let msg = format!("{engine_id}: {err}");
                if let Some(tx) = progress {
                    let _ = tx.send(ProgressEvent::Log { line: msg.clone() });
                }
                errors.push(msg);
            }
        }
    }

    SyncOutcome {
        status: SyncStatus::Failed,
        engine: None,
        output_path: None,
        message: errors.join(" | "),
        offset_ms: None,
        elapsed_ms: 0,
        fallback_used: plan.order.len() > 1,
        reason: plan.rationale,
    }
}

/// Run a single sync request on a background `std::thread`, streaming events to `tx`.
pub fn spawn_sync(
    req: SyncRequest,
    override_engine: Option<EngineId>,
    cancel: Arc<AtomicBool>,
    tx: Sender<ProgressEvent>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let _ = tx.send(ProgressEvent::Started {
            label: req.subtitle_path.display().to_string(),
        });
        let outcome = run_sync(&req, override_engine, &cancel, Some(&tx));
        let succeeded = usize::from(outcome.status == SyncStatus::Success);
        let needs_review = usize::from(outcome.status == SyncStatus::NeedsReview);
        let failed = usize::from(outcome.status == SyncStatus::Failed);
        let _ = tx.send(ProgressEvent::ItemComplete {
            index: 0,
            total: 1,
            outcome,
        });
        let _ = tx.send(ProgressEvent::Finished {
            total: 1,
            succeeded,
            needs_review,
            failed,
        });
    })
}
