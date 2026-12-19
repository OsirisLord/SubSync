// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original wrapper invoking GPLv3 alass (https://github.com/kaegi/alass, GPL-3.0-only/or-later)

//! Stage 1 `alass` synchronization adapter.
//! Wraps the bundled `alass-cli.exe` / `PATH` binary cleanly behind [`SyncEngine`].
//! Direct `alass-core` crate linkage is planned for the follow-up Stage 1 iteration.

use crate::traits::{EngineCapabilities, EngineError, SyncEngine, SyncRequest};
use autosubsync_core::{EngineId, SyncOutcome, SyncStatus};
use autosubsync_platform::{find_on_path, silent_command};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Adapter for `alass` (Automatic Language-Agnostic Subtitle Synchronization).
#[derive(Debug, Default)]
pub struct AlassEngine {
    explicit_binary: Option<PathBuf>,
}

impl AlassEngine {
    #[must_use]
    pub fn new(explicit_binary: Option<PathBuf>) -> Self {
        Self { explicit_binary }
    }

    fn locate_binary(&self) -> Option<PathBuf> {
        if let Some(bin) = &self.explicit_binary {
            if bin.is_file() {
                return Some(bin.clone());
            }
        }
        let exe_name = if cfg!(windows) {
            "alass-cli.exe"
        } else {
            "alass-linux64"
        };
        // Check bundled legacy repo resource path first.
        let repo_candidate = PathBuf::from("main")
            .join("resources")
            .join("alass-bin")
            .join(exe_name);
        if repo_candidate.is_file() {
            return Some(repo_candidate);
        }
        // Check beside current executable.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(parent) = exe.parent() {
                let beside = parent.join("resources").join("alass-bin").join(exe_name);
                if beside.is_file() {
                    return Some(beside);
                }
            }
        }
        find_on_path("alass-cli").or_else(|| find_on_path("alass"))
    }
}

impl SyncEngine for AlassEngine {
    fn id(&self) -> EngineId {
        EngineId::Alass
    }

    fn stage(&self) -> &'static str {
        "stage-1"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            supports_video_ref: true,
            supports_audio_ref: false,
            supports_subtitle_ref: true,
            supports_framerate_search: true,
        }
    }

    fn is_available(&self) -> bool {
        self.locate_binary().is_some()
    }

    fn availability_detail(&self) -> String {
        match self.locate_binary() {
            Some(p) => format!("found: {}", p.display()),
            None => "alass-cli binary not found".into(),
        }
    }

    fn synchronize(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
    ) -> Result<SyncOutcome, EngineError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        if !self.capabilities().supports(req.reference_kind) {
            return Err(EngineError::Incompatible {
                engine: self.id(),
                ref_kind: req.reference_kind,
            });
        }
        let bin = self
            .locate_binary()
            .ok_or(EngineError::Unavailable(EngineId::Alass))?;

        let started = Instant::now();
        let mut cmd = silent_command(bin);
        cmd.arg(&req.reference_path)
            .arg(&req.subtitle_path)
            .arg(&req.output_path);
        for arg in &req.custom_args {
            cmd.arg(arg);
        }

        let output = cmd.output()?;
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if output.status.success() {
            Ok(SyncOutcome {
                status: SyncStatus::Success,
                engine: Some(EngineId::Alass),
                output_path: Some(req.output_path.display().to_string()),
                message: "Synchronized with alass".into(),
                offset_ms: None,
                elapsed_ms,
                fallback_used: false,
                reason: "alass exited with status 0".into(),
            })
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            Err(EngineError::Failed(if stderr.is_empty() {
                format!("alass exited with {:?}", output.status.code())
            } else {
                stderr
            }))
        }
    }
}
