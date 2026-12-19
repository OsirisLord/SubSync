// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — Slint desktop shell wiring UI events to pure-Rust synchronization crate

slint::include_modules!();

use autosubsync_core::{EngineId, ProgressEvent, SyncStatus};
use autosubsync_engines::SyncRequest;
use autosubsync_synchronization::{classify_reference, spawn_sync};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

fn default_output(subtitle: &PathBuf) -> PathBuf {
    let parent = subtitle.parent().unwrap_or_else(|| std::path::Path::new("."));
    let stem = subtitle
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = subtitle
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("srt");
    parent.join(format!("{stem}_synced.{ext}"))
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = MainWindow::new()?;
    let cancel_flag = Arc::new(AtomicBool::new(false));

    {
        let ui_handle = ui.as_weak();
        ui.on_pick_reference(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "Media or subtitle",
                    &["mkv", "mp4", "avi", "mov", "webm", "mp3", "wav", "flac", "srt", "ass", "vtt"],
                )
                .pick_file()
            {
                if let Some(w) = ui_handle.upgrade() {
                    w.set_reference_path(path.display().to_string().into());
                }
            }
        });
    }

    {
        let ui_handle = ui.as_weak();
        ui.on_pick_subtitle(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("Subtitles", &["srt", "vtt", "ass", "ssa", "sub", "ttml", "dfxp", "sbv"])
                .pick_file()
            {
                if let Some(w) = ui_handle.upgrade() {
                    w.set_subtitle_path(path.display().to_string().into());
                }
            }
        });
    }

    {
        let ui_handle = ui.as_weak();
        ui.on_toggle_theme(move || {
            if let Some(w) = ui_handle.upgrade() {
                w.set_dark_theme(!w.get_dark_theme());
            }
        });
    }

    {
        let cancel_clone = Arc::clone(&cancel_flag);
        ui.on_cancel_sync(move || {
            cancel_clone.store(true, Ordering::Relaxed);
        });
    }

    {
        let ui_handle = ui.as_weak();
        let cancel_clone = Arc::clone(&cancel_flag);
        ui.on_start_sync(move || {
            let Some(w) = ui_handle.upgrade() else {
                return;
            };
            let ref_path = PathBuf::from(w.get_reference_path().as_str());
            let sub_path = PathBuf::from(w.get_subtitle_path().as_str());
            let out_path = default_output(&sub_path);
            let override_engine = match w.get_engine_override().as_str() {
                "alass" => Some(EngineId::Alass),
                "ffsubsync" => Some(EngineId::Ffsubsync),
                _ => None,
            };
            let enc = w.get_encoding_override().trim().to_string();
            let req = SyncRequest {
                reference_kind: classify_reference(&ref_path),
                reference_path: ref_path,
                subtitle_path: sub_path,
                output_path: out_path,
                encoding_override: if enc.is_empty() { None } else { Some(enc) },
                language_hint: None,
                custom_args: Vec::new(),
            };

            cancel_clone.store(false, Ordering::Relaxed);
            w.set_is_running(true);
            w.set_progress(0.05);
            w.set_status_text("Starting synchronization...".into());

            let (tx, rx) = mpsc::channel();
            let _handle = spawn_sync(req, override_engine, Arc::clone(&cancel_clone), tx);

            let weak_for_thread = ui_handle.clone();
            std::thread::spawn(move || {
                while let Ok(evt) = rx.recv() {
                    let weak = weak_for_thread.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        let Some(win) = weak.upgrade() else { return };
                        match evt {
                            ProgressEvent::Percent { percent, stage } => {
                                win.set_progress(percent as f32 / 100.0);
                                win.set_status_text(stage.into());
                            }
                            ProgressEvent::ItemComplete { outcome, .. } => {
                                let label = match outcome.status {
                                    SyncStatus::Success => format!("Done: {}", outcome.message),
                                    SyncStatus::NeedsReview => format!("Needs Review: {}", outcome.message),
                                    SyncStatus::Cancelled => "Cancelled.".into(),
                                    SyncStatus::Failed => format!("Failed: {}", outcome.message),
                                };
                                win.set_status_text(label.into());
                            }
                            ProgressEvent::Finished { .. } => {
                                win.set_is_running(false);
                                win.set_progress(1.0);
                            }
                            _ => {}
                        }
                    });
                }
            });
        });
    }

    ui.run()
}
