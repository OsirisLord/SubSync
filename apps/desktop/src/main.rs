// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — Slint desktop shell wiring UI events to pure-Rust synchronization crate

// Generated bindings contain patterns that trip restriction lints; keep the allow scoped.
mod ui {
    #![allow(clippy::all)]
    #![allow(clippy::pedantic)]
    #![allow(clippy::unwrap_used)]
    slint::include_modules!();
}

use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use subsync_config::AppConfig;
use subsync_core::{EngineId, OutputEncoding, ProgressEvent, SyncStatus};
use subsync_engines::SyncRequest;
use subsync_synchronization::{classify_reference, spawn_sync};
use ui::{MainWindow, StatusKind};

fn default_output(subtitle: &Path) -> PathBuf {
    let parent = subtitle.parent().unwrap_or_else(|| Path::new("."));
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
    let config_path = AppConfig::config_path().ok();
    let initial_config = config_path
        .as_deref()
        .and_then(|path| AppConfig::load_from(path).ok())
        .unwrap_or_default();

    let ui = MainWindow::new()?;
    ui.set_dark_theme(initial_config.dark_theme);
    ui.set_utf8_bom(initial_config.output_encoding == OutputEncoding::Utf8Bom);
    ui.set_engine_override(match initial_config.sync_tool.as_str() {
        "alass" => "alass".into(),
        "ffsubsync" => "ffsubsync".into(),
        _ => "Auto".into(),
    });
    if let Some(enc) = &initial_config.encoding_override {
        ui.set_encoding_override(enc.as_str().into());
    }

    let app_config = Arc::new(Mutex::new(initial_config));
    let cancel_flag = Arc::new(AtomicBool::new(false));

    {
        let ui_handle = ui.as_weak();
        ui.on_pick_reference(move || {
            if let Some(path) = rfd::FileDialog::new()
                .add_filter(
                    "Media or subtitle",
                    &[
                        "mkv", "mp4", "avi", "mov", "webm", "mp3", "wav", "flac", "srt", "ass",
                        "vtt",
                    ],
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
                .add_filter(
                    "Subtitles",
                    &["srt", "vtt", "ass", "ssa", "sub", "ttml", "dfxp", "sbv"],
                )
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
        let app_config = Arc::clone(&app_config);
        let config_path = config_path.clone();
        ui.on_toggle_theme(move || {
            if let Some(w) = ui_handle.upgrade() {
                let dark = !w.get_dark_theme();
                w.set_dark_theme(dark);
                if let Ok(mut cfg) = app_config.lock() {
                    cfg.dark_theme = dark;
                    if let Some(path) = &config_path {
                        let _ = cfg.save_to(path);
                    }
                }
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
        let app_config = Arc::clone(&app_config);
        let config_path = config_path.clone();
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
            let output_encoding = if w.get_utf8_bom() {
                OutputEncoding::Utf8Bom
            } else {
                OutputEncoding::Utf8
            };
            if let Ok(mut cfg) = app_config.lock() {
                cfg.dark_theme = w.get_dark_theme();
                cfg.output_encoding = output_encoding.clone();
                cfg.sync_tool = w.get_engine_override().to_string();
                cfg.encoding_override = if enc.is_empty() {
                    None
                } else {
                    Some(enc.clone())
                };
                if let Some(path) = &config_path {
                    let _ = cfg.save_to(path);
                }
            }
            let req = SyncRequest {
                reference_kind: classify_reference(&ref_path),
                reference_path: ref_path,
                subtitle_path: sub_path,
                output_path: out_path,
                encoding_override: if enc.is_empty() { None } else { Some(enc) },
                language_hint: None,
                output_encoding,
                custom_args: Vec::new(),
            };

            cancel_clone.store(false, Ordering::Relaxed);
            w.set_is_running(true);
            w.set_progress(0.05);
            w.set_status_kind(StatusKind::Info);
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
                                win.set_progress(f32::from(percent) / 100.0);
                                win.set_status_kind(StatusKind::Info);
                                win.set_status_text(stage.into());
                            }
                            ProgressEvent::ItemComplete { outcome, .. } => {
                                let (label, kind) = match outcome.status {
                                    SyncStatus::Success => {
                                        (format!("Done: {}", outcome.message), StatusKind::Ok)
                                    }
                                    SyncStatus::NeedsReview => (
                                        format!("Needs Review: {}", outcome.message),
                                        StatusKind::NeedsReview,
                                    ),
                                    SyncStatus::Cancelled => {
                                        ("Cancelled.".into(), StatusKind::Info)
                                    }
                                    SyncStatus::Failed => {
                                        (format!("Failed: {}", outcome.message), StatusKind::Failed)
                                    }
                                };
                                win.set_status_kind(kind);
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
