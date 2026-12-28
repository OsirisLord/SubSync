// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original wrapper invoking GPLv3 alass (https://github.com/kaegi/alass, GPL-3.0-only/or-later)

//! Stage 1 `alass` synchronization adapter.
//! Wraps the bundled `alass-cli.exe` / `PATH` binary cleanly behind [`SyncEngine`].
//! Direct `alass-core` crate linkage is planned for the follow-up Stage 1 iteration.

use crate::traits::{EngineCapabilities, EngineError, SyncEngine, SyncRequest, emit_stage};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;
use subsync_core::{EngineId, ProgressEvent, ReferenceKind, SyncOutcome, SyncStatus};
use subsync_platform::{find_on_path, run_command_cancellable, silent_command};
use subsync_subtitle::encoding::decode_bytes;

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
        // Check the Rust-owned repository resource path first.
        let repo_candidate = PathBuf::from("resources").join("alass-bin").join(exe_name);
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

fn is_subtitle_reference(reference: &Path) -> bool {
    subsync_core::SubtitleFormat::from_path(reference).is_some()
}

/// Build `--encoding-inc` / `--encoding-ref` arguments matching legacy alass behavior.
///
/// Uses explicit override/language hints when supplied, otherwise auto-detects
/// through `chardetng`. Detection failures are non-fatal, just like upstream.
fn encoding_args(req: &SyncRequest) -> Vec<String> {
    let mut args = Vec::new();
    if let Ok(raw) = std::fs::read(&req.subtitle_path) {
        if let Ok((_, encoding)) = decode_bytes(
            &raw,
            req.encoding_override.as_deref(),
            req.language_hint.as_deref(),
        ) {
            args.push("--encoding-inc".into());
            args.push(encoding.name().into());
        }
    }
    if is_subtitle_reference(&req.reference_path) {
        if let Ok(raw) = std::fs::read(&req.reference_path) {
            if let Ok((_, encoding)) = decode_bytes(
                &raw,
                req.encoding_override.as_deref(),
                req.language_hint.as_deref(),
            ) {
                args.push("--encoding-ref".into());
                args.push(encoding.name().into());
            }
        }
    }
    args
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter()
        .any(|arg| arg.split('=').next().is_some_and(|head| head == flag))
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
        let detected = encoding_args(req);
        if !has_flag(&req.custom_args, "--encoding-inc") {
            if let Some(pos) = detected.iter().position(|a| a == "--encoding-inc") {
                cmd.args(&detected[pos..pos + 2]);
            }
        }
        if !has_flag(&req.custom_args, "--encoding-ref") {
            if let Some(pos) = detected.iter().position(|a| a == "--encoding-ref") {
                cmd.args(&detected[pos..pos + 2]);
            }
        }
        cmd.args(&req.custom_args);

        let Some(output) = run_command_cancellable(&mut cmd, cancel)? else {
            return Err(EngineError::Cancelled);
        };
        let elapsed_ms = started.elapsed().as_millis() as u64;
        if output.status.success() {
            let produced = std::fs::metadata(&req.output_path).is_ok_and(|meta| meta.len() > 0);
            if !produced {
                return Err(EngineError::Failed(
                    "alass produced an empty or missing output file".into(),
                ));
            }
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
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
            let detail = if !stderr.is_empty() {
                stderr
            } else if !stdout.is_empty() {
                stdout
            } else {
                format!("alass exited with {:?}", output.status.code())
            };
            Err(EngineError::Failed(detail))
        }
    }

    fn synchronize_with_progress(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
        progress: Option<&Sender<ProgressEvent>>,
    ) -> Result<SyncOutcome, EngineError> {
        let stage = if req.reference_kind == ReferenceKind::Subtitle {
            "Comparing subtitles…"
        } else {
            "Aligning speech…"
        };
        emit_stage(progress, 25, stage);
        self.synchronize(req, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subsync_core::ReferenceKind;

    #[test]
    fn encoding_args_detect_transcoded_subtitle_and_reference() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub.srt");
        let reference = dir.path().join("ref.srt");
        // Turkish "bırakayım" encoded as windows-1254, invalid UTF-8.
        let raw = b"1\n00:00:01,000 --> 00:00:02,000\nb\xfdrakay\xfdm\n";
        std::fs::write(&sub, raw).unwrap();
        std::fs::write(&reference, raw).unwrap();
        let req = SyncRequest {
            reference_path: reference,
            reference_kind: ReferenceKind::Subtitle,
            subtitle_path: sub,
            output_path: dir.path().join("out.srt"),
            encoding_override: Some("windows-1254".into()),
            language_hint: None,
            output_encoding: subsync_core::OutputEncoding::Utf8Bom,
            custom_args: Vec::new(),
        };
        let args = encoding_args(&req);
        assert!(
            args.windows(2)
                .any(|w| w == ["--encoding-inc", "windows-1254"])
        );
        assert!(
            args.windows(2)
                .any(|w| w == ["--encoding-ref", "windows-1254"])
        );
    }
}
