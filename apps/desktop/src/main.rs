// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — Slint desktop shell wiring UI events to shared pure-Rust job crates

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// Generated bindings contain patterns that trip restriction lints; keep the allow scoped.
mod ui {
    #![allow(clippy::all)]
    #![allow(clippy::pedantic)]
    #![allow(clippy::unwrap_used)]
    slint::include_modules!();
}

mod settings;
mod updates;

use settings::SettingsForm;
use slint::winit_030::{EventResult, WinitWindowAccessor, winit};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::thread;
use subsync_config::{AppConfig, DedupStore, RecentItem};
use subsync_core::{
    EngineId, PartialFileHash, ProgressEvent, SaveMode, SubtitleFormat, SyncStatus,
    compute_partial_hash, is_image_subtitle_file, is_subtitle_file, pair_folder, pair_folders,
    pick_unique_path,
};
use subsync_jobs::{
    JobError, SyncJobOptions, TextJobOptions, convert_file, execute_sync, image_subtitle_message,
    manual_shift_output_path, normalize_encoding_file, repair_subtitle_in_place, retime_file,
    shift_file, text_subtitle_format,
};
use subsync_media::{
    EmbeddedSubtitleStream, extract_subtitle_stream, probe_subtitles, select_subtitle_stream,
};
use subsync_subtitle::convert::parse_cues;
use subsync_subtitle::encoding::{decode_bytes, normalize_bytes};
use subsync_subtitle::repair::{RepairOptions, RepairReport, scan_cues};
use subsync_subtitle::retime::fps_factor;
use subsync_subtitle::shift::format_hms_ms;
use ui::{BatchRow, EmbeddedRow, FlowState, MainWindow, RecentRow, StatusKind, UpdateState};

/// Output filename suffix used by the safe one-click default.
const SAFE_SYNC_SUFFIX: &str = ".synced";

const VERSION: &str = env!("CARGO_PKG_VERSION");
const REPO_URL: &str = "https://github.com/OsirisLord/SubSync";

const REFERENCE_FILTERS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "srt", "ass", "vtt", "sub", "ssa",
    "ttml", "sbv",
];
const SUBTITLE_FILTERS: &[&str] = &[
    "srt", "vtt", "ass", "ssa", "sub", "ttml", "dfxp", "sbv", "smi", "itt", "stl", "idx", "sup",
];
const PRIMARY_FILTERS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "srt", "ass", "vtt", "sub", "ssa",
    "ttml", "dfxp", "sbv", "smi", "itt", "stl", "idx", "sup",
];
/// Sidecar subtitle files auto-detected for a video with the same base name.
const SIDECAR_SUBTITLE_EXTS: [&str; 3] = ["srt", "ass", "vtt"];
/// Media files auto-detected when a subtitle is dropped on its own.
const SIDECAR_MEDIA_EXTS: [&str; 21] = [
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma",
];

/// Snapshot captured before an in-place Review & fix action so it can be undone.
struct UndoSnapshot {
    path: PathBuf,
    bytes: Vec<u8>,
}

/// Tracks the original synced output and accumulated verify nudge offset.
/// Storing `base_bytes` keeps repeated nudges anchored to the original synced
/// subtitle instead of compounding prior shifts.
#[derive(Default)]
struct VerifyState {
    base_output: Option<PathBuf>,
    base_bytes: Vec<u8>,
    offset_ms: i64,
}

/// Staged update installer verified by SHA-256 and ready for explicit hand-off.
#[derive(Clone)]
struct StagedUpdate {
    tag: String,
    installer_path: PathBuf,
    interactive: bool,
}

/// UI-thread state shared by the Slint callbacks. Mutex-wrapped fields are
/// locked only for short reads/writes and may be cloned into worker closures.
struct UiState {
    config: Arc<Mutex<AppConfig>>,
    config_path: Option<PathBuf>,
    undo: Arc<Mutex<Option<UndoSnapshot>>>,
    verify: Arc<Mutex<VerifyState>>,
    embedded: Arc<Mutex<Vec<EmbeddedSubtitleStream>>>,
    staged_update: Arc<Mutex<Option<StagedUpdate>>>,
}

fn lock_state<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl UiState {
    fn save_if_enabled(&self) {
        if let Some(path) = self.config_path.as_deref()
            && let Err(err) = lock_state(&self.config).save_to(path)
        {
            eprintln!("warning: failed to save config: {err}");
        }
    }
}

fn dedup_store_path(config_path: Option<&Path>) -> PathBuf {
    config_path
        .and_then(Path::parent)
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join("processed_items.ndjson")
}

fn read_form(win: &MainWindow) -> SettingsForm {
    SettingsForm {
        engine: win.get_engine_override().to_string(),
        output_encoding: win.get_output_encoding().to_string(),
        encoding_override: win.get_encoding_override().to_string(),
        language_hint: win.get_language_hint().to_string(),
        save_mode: win.get_save_mode().to_string(),
        destination_folder: win.get_destination_folder().to_string(),
        custom_suffix: win.get_custom_suffix().to_string(),
        add_tool_prefix: win.get_add_tool_prefix(),
        backup_before_overwrite: win.get_backup_before_overwrite(),
        embedded_subtitles: win.get_embedded_subtitles(),
        keep_extracted: win.get_keep_extracted(),
        keep_converted_subtitles: win.get_keep_converted_subtitles(),
        keep_converted_audio: win.get_keep_converted_audio(),
        skip_processed: win.get_skip_processed(),
        alass_arguments: win.get_alass_arguments().to_string(),
        ffsubsync_arguments: win.get_ffsubsync_arguments().to_string(),
        manual_save_mode: win.get_manual_save_mode().to_string(),
        manual_destination_folder: win.get_manual_destination_folder().to_string(),
        add_ms_prefix: win.get_add_ms_prefix(),
        check_updates_startup: win.get_check_updates_startup(),
        sync_extracted_tracks_against_audio: win.get_sync_extracted_against_audio(),
        always_on_top: win.get_pin_on_top(),
        theme_mode: win.get_theme_mode().to_string(),
        overwrite_input: win.get_overwrite_input(),
        remember_changes: win.get_remember_changes(),
    }
}

fn load_form(win: &MainWindow, cfg: &AppConfig) {
    let form = SettingsForm::from_config(cfg);
    win.set_engine_override(form.engine.into());
    win.set_output_encoding(form.output_encoding.into());
    win.set_encoding_override(form.encoding_override.into());
    win.set_language_hint(form.language_hint.into());
    win.set_save_mode(form.save_mode.into());
    win.set_destination_folder(form.destination_folder.into());
    win.set_custom_suffix(form.custom_suffix.into());
    win.set_add_tool_prefix(form.add_tool_prefix);
    win.set_backup_before_overwrite(form.backup_before_overwrite);
    win.set_embedded_subtitles(form.embedded_subtitles);
    win.set_keep_extracted(form.keep_extracted);
    win.set_keep_converted_subtitles(form.keep_converted_subtitles);
    win.set_keep_converted_audio(form.keep_converted_audio);
    win.set_skip_processed(form.skip_processed);
    win.set_alass_arguments(form.alass_arguments.into());
    win.set_ffsubsync_arguments(form.ffsubsync_arguments.into());
    win.set_manual_save_mode(form.manual_save_mode.into());
    win.set_manual_destination_folder(form.manual_destination_folder.into());
    win.set_add_ms_prefix(form.add_ms_prefix);
    win.set_check_updates_startup(form.check_updates_startup);
    win.set_sync_extracted_against_audio(form.sync_extracted_tracks_against_audio);
    win.set_pin_on_top(form.always_on_top);
    win.set_theme_mode(form.theme_mode.into());
    win.set_overwrite_input(form.overwrite_input);
    win.set_remember_changes(form.remember_changes);
}

fn apply_ui_settings(win: &MainWindow, state: &UiState, force_save: bool) {
    let form = read_form(win);
    let mut cfg = lock_state(&state.config);
    let old_remember = cfg.remember_changes;
    form.apply_to_config(&mut cfg);
    // `remember_changes` itself always persists when toggled (legacy parity).
    let remember_toggled = cfg.remember_changes != old_remember;
    if force_save || cfg.remember_changes || remember_toggled {
        drop(cfg);
        state.save_if_enabled();
    }
}

fn set_status(win: &MainWindow, kind: StatusKind, text: &str) {
    win.set_status_kind(kind);
    win.set_status_text(text.into());
}

/// Parse a user-entered shift in seconds (fractional milliseconds allowed) to
/// integer milliseconds. Negative values move subtitles earlier.
fn parse_shift_seconds(raw: &str) -> Result<i64, String> {
    let trimmed = raw.trim().replace(',', ".");
    if trimmed.is_empty() {
        return Err("Enter how many seconds to shift by (for example -1.5 or 0.25).".into());
    }
    let seconds: f64 = trimmed
        .parse()
        .map_err(|_| "Shift must be a number of seconds, such as -1.5 or 0.25.".to_string())?;
    if !seconds.is_finite() {
        return Err("Shift must be a finite number of seconds.".into());
    }
    if seconds.abs() > 31_536_000.0 {
        return Err("Shift is too large; use at most one year (31536000 seconds).".into());
    }
    Ok((seconds * 1000.0).round() as i64)
}

fn trim_fixed3(value: f64) -> String {
    let mut text = format!("{value:.3}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    if text == "-0" {
        return "0".into();
    }
    text
}

fn format_shift_seconds_value(seconds: f64) -> String {
    let rounded = (seconds * 1000.0).round() / 1000.0;
    trim_fixed3(rounded)
}

fn format_shift_human(offset_ms: i64) -> String {
    let seconds = offset_ms as f64 / 1000.0;
    let mut text = trim_fixed3(seconds);
    if offset_ms > 0 {
        text.insert(0, '+');
    }
    if offset_ms % 1000 == 0 {
        format!("{text} s")
    } else {
        format!("{text} s ({offset_ms:+} ms)")
    }
}

/// Job options for the one-click desktop sync.
///
/// By default the original subtitle is never modified: the synced copy is
/// written next to it as `<name>.synced.<ext>`. Overwriting is only allowed
/// when the user explicitly opts in from Advanced settings.
fn sync_job_options(cfg: &AppConfig, overwrite_input: bool) -> SyncJobOptions {
    if overwrite_input {
        SyncJobOptions {
            save_mode: Some(SaveMode::OverwriteInput),
            suffix: Some(String::new()),
            add_tool_prefix: Some(false),
            ..Default::default()
        }
    } else {
        let destination = (cfg.save_mode == SaveMode::DestinationFolder)
            .then(|| {
                cfg.destination_folder
                    .as_deref()
                    .map(str::trim)
                    .filter(|dir| !dir.is_empty())
                    .map(str::to_string)
            })
            .flatten();
        match destination {
            Some(folder) => SyncJobOptions {
                save_mode: Some(SaveMode::DestinationFolder),
                destination_folder: Some(folder),
                suffix: Some(SAFE_SYNC_SUFFIX.to_string()),
                add_tool_prefix: Some(false),
                ..Default::default()
            },
            None => SyncJobOptions {
                save_mode: Some(SaveMode::SameFolder),
                suffix: Some(SAFE_SYNC_SUFFIX.to_string()),
                add_tool_prefix: Some(false),
                ..Default::default()
            },
        }
    }
}

fn sync_output_hint(cfg: &AppConfig) -> String {
    let engine = match cfg.sync_tool.trim().to_ascii_lowercase().as_str() {
        "alass" => "alass",
        "ffsubsync" => "ffsubsync",
        _ => "automatic engine",
    };
    format!(
        "Engine: {engine}. Output encoding: {}.",
        settings::output_encoding_label(&cfg.output_encoding)
    )
}

fn friendly_sync_error(err: &JobError) -> String {
    match err {
        JobError::Cancelled => {
            "Sync cancelled. Your files were not changed. Choose Fix subtitles to try again."
                .to_string()
        }
        JobError::NotFound(message) => {
            format!("Could not find a file: {message}. Choose the files again, then try once more.")
        }
        _ => format!("{err}. Try again, or choose a different file."),
    }
}

/// Keep the main-screen state machine in sync with the selected files.
fn refresh_sync_flow(win: &MainWindow) {
    if win.get_is_running() {
        return;
    }
    let ready =
        !win.get_reference_path().trim().is_empty() && !win.get_subtitle_path().trim().is_empty();
    win.set_flow_state(if ready {
        FlowState::FilesReady
    } else {
        FlowState::Empty
    });
    win.set_error_message("".into());
}

fn refresh_preview(win: &MainWindow, state: &UiState) {
    let cfg = lock_state(&state.config).clone();
    win.set_sync_output_hint(sync_output_hint(&cfg).into());

    let shift_path = win.get_shift_subtitle_path().trim().to_string();
    let shift_preview = if shift_path.is_empty() {
        String::new()
    } else {
        match parse_shift_seconds(&win.get_shift_seconds()) {
            Ok(offset_ms) => {
                let output = manual_shift_output_path(
                    &cfg,
                    Path::new(&shift_path),
                    offset_ms,
                    cfg.add_ms_prefix,
                    None,
                    None,
                );
                format!("Shifted copy: {}", output.display())
            }
            Err(message) => format!("Shift: {message}"),
        }
    };
    win.set_shift_output_preview(shift_preview.into());

    let convert_path = win.get_convert_subtitle_path().trim().to_string();
    let convert_preview = if convert_path.is_empty() {
        String::new()
    } else if Path::new(&convert_path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("srt"))
    {
        "This file is already an SRT subtitle; choose another format.".to_string()
    } else {
        let path = Path::new(&convert_path);
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        let stem = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("subtitle");
        format!(
            "Converted file: {}",
            parent.join(format!("{stem}.srt")).display()
        )
    };
    win.set_convert_output_preview(convert_preview.into());
}

fn push_log(win: &MainWindow, line: &str) {
    let mut text = win.get_log_text().to_string();
    if !text.is_empty() {
        text.push('\n');
    }
    text.push_str(line);
    if text.len() > 60_000 {
        let mut cut = text.len() - 40_000;
        while cut < text.len() && !text.is_char_boundary(cut) {
            cut += 1;
        }
        text.drain(..cut);
    }
    win.set_log_text(text.into());
}

fn on_ui(weak: &slint::Weak<MainWindow>, action: impl FnOnce(&MainWindow) + Send + 'static) {
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = weak.upgrade() {
            action(&win);
        }
    });
}

fn engine_override_from_label(label: &str) -> Option<EngineId> {
    match label.trim().to_ascii_lowercase().as_str() {
        "alass" => Some(EngineId::Alass),
        "ffsubsync" => Some(EngineId::Ffsubsync),
        _ => None,
    }
}

fn is_subtitle_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            SUBTITLE_FILTERS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

fn same_file_stem(left: &Path, right: &Path) -> bool {
    let left = left.file_stem().and_then(|s| s.to_str());
    let right = right.file_stem().and_then(|s| s.to_str());
    matches!((left, right), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
}

/// Find a sibling file with the same base name and one of `extensions`.
/// Extension priority follows the order of `extensions`.
fn find_same_stem_with_exts(path: &Path, extensions: &[&str]) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    for ext in extensions {
        let candidate = parent.join(format!("{stem}.{ext}"));
        if candidate.is_file() && candidate != path {
            return Some(candidate);
        }
    }

    // Case-insensitive fallback for case-sensitive filesystems.
    let mut matches: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path();
        if !candidate.is_file() || candidate == path {
            continue;
        }
        let Some(candidate_stem) = candidate.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(candidate_ext) = candidate.extension().and_then(|s| s.to_str()) else {
            continue;
        };
        if candidate_stem.eq_ignore_ascii_case(stem)
            && extensions
                .iter()
                .any(|ext| candidate_ext.eq_ignore_ascii_case(ext))
        {
            matches.push(candidate);
        }
    }
    for ext in extensions {
        if let Some(found) = matches.iter().find(|candidate| {
            candidate
                .extension()
                .and_then(|s| s.to_str())
                .is_some_and(|candidate_ext| candidate_ext.eq_ignore_ascii_case(ext))
        }) {
            return Some(found.clone());
        }
    }
    matches.into_iter().next()
}

fn clear_preview(win: &MainWindow) {
    win.set_preview_available(false);
    win.set_preview_timing("".into());
    win.set_preview_text("".into());
    win.set_preview_image_available(false);
    win.set_preview_image(slint::Image::default());
    win.set_verify_status("".into());
    win.set_match_hint("".into());
    win.set_drift_status("".into());
    win.set_last_output("".into());
}

fn refresh_file_names(win: &MainWindow) {
    win.set_reference_name(display_name(win.get_reference_path().as_ref()));
    win.set_subtitle_name(display_name(win.get_subtitle_path().as_ref()));
}

/// Assign a reference file chosen from the main drop zone / primary picker.
/// A new media file invalidates a previously selected subtitle with another
/// base name, then looks for a same-base `.srt`, `.ass`, or `.vtt` sidecar.
fn assign_primary_reference(win: &MainWindow, path: &Path) {
    let path_string = path.display().to_string();
    win.set_reference_path(path_string.clone().into());
    win.set_reference_name(display_name(&path_string));
    let current_subtitle = PathBuf::from(win.get_subtitle_path().trim());
    let subtitle_matches =
        !current_subtitle.as_os_str().is_empty() && same_file_stem(&current_subtitle, path);
    if !is_subtitle_extension(path) && !subtitle_matches {
        win.set_subtitle_path("".into());
        win.set_subtitle_name("".into());
        win.set_subtitle_found_auto(false);
        if let Some(sidecar) = find_same_stem_with_exts(path, &SIDECAR_SUBTITLE_EXTS) {
            let sidecar_string = sidecar.display().to_string();
            win.set_subtitle_path(sidecar_string.clone().into());
            win.set_subtitle_name(display_name(&sidecar_string));
            win.set_subtitle_found_auto(true);
        }
    }
    clear_preview(win);
}

/// Assign a reference picked manually from Advanced options. Keeps any target
/// subtitle already selected (the reference itself may be a synced subtitle).
fn assign_manual_reference(win: &MainWindow, path: &Path) {
    let path_string = path.display().to_string();
    win.set_reference_path(path_string.clone().into());
    win.set_reference_name(display_name(&path_string));
    if win.get_subtitle_path().trim().is_empty() && !is_subtitle_extension(path) {
        if let Some(sidecar) = find_same_stem_with_exts(path, &SIDECAR_SUBTITLE_EXTS) {
            let sidecar_string = sidecar.display().to_string();
            win.set_subtitle_path(sidecar_string.clone().into());
            win.set_subtitle_name(display_name(&sidecar_string));
            win.set_subtitle_found_auto(true);
        }
    }
    clear_preview(win);
}

/// Assign the subtitle to fix. When no reference is selected yet, pair the
/// subtitle with a same-base video/audio file next to it if one exists.
fn assign_subtitle(win: &MainWindow, path: &Path, auto_found: bool) {
    let path_string = path.display().to_string();
    win.set_subtitle_path(path_string.clone().into());
    win.set_subtitle_name(display_name(&path_string));
    win.set_subtitle_found_auto(auto_found);
    if win.get_reference_path().trim().is_empty()
        && let Some(media) = find_same_stem_with_exts(path, &SIDECAR_MEDIA_EXTS)
    {
        let media_string = media.display().to_string();
        win.set_reference_path(media_string.clone().into());
        win.set_reference_name(display_name(&media_string));
    }
    clear_preview(win);
}

fn outcome_kind(status: SyncStatus) -> StatusKind {
    match status {
        SyncStatus::Success => StatusKind::Ok,
        SyncStatus::NeedsReview => StatusKind::NeedsReview,
        SyncStatus::Failed => StatusKind::Failed,
        SyncStatus::Cancelled => StatusKind::Cancelled,
    }
}

fn outcome_status_text(status: SyncStatus, message: &str) -> String {
    match status {
        SyncStatus::Success => format!("Done: {message}"),
        SyncStatus::NeedsReview => format!("Needs Review: {message}"),
        SyncStatus::Failed => format!("Failed: {message}"),
        SyncStatus::Cancelled => "Cancelled.".to_string(),
    }
}

/// Only surface match quality as plain guidance inside the result card's
/// "Still out of sync?" disclosure.
fn match_quality_hint(status: SyncStatus, subtitle_reference: bool) -> &'static str {
    if status != SyncStatus::NeedsReview {
        return "";
    }
    if subtitle_reference {
        "Low subtitle match—try a different reference file."
    } else {
        "Low audio match—try a different track."
    }
}

fn apply_single_progress(win: &MainWindow, event: ProgressEvent) {
    match event {
        ProgressEvent::Started { label } => push_log(win, &format!("Started: {label}")),
        ProgressEvent::Percent { percent, stage } => {
            win.set_progress(f32::from(percent) / 100.0);
            win.set_status_kind(StatusKind::Info);
            win.set_status_text(stage.into());
        }
        ProgressEvent::Log { line } => push_log(win, &line),
        ProgressEvent::ItemComplete { outcome, .. } => push_log(win, &outcome.message),
        ProgressEvent::Finished {
            total,
            succeeded,
            needs_review,
            failed,
        } => push_log(
            win,
            &format!(
                "Finished {total} item(s): {succeeded} ok, {needs_review} needs review, {failed} failed"
            ),
        ),
    }
}

fn update_batch_row(
    weak: &slint::Weak<MainWindow>,
    index: usize,
    status: &str,
    detail: &str,
    kind: i32,
) {
    let status = status.to_string();
    let detail = detail.to_string();
    let weak = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        let Some(win) = weak.upgrade() else { return };
        let model = win.get_batch_rows();
        if let Some(mut row) = model.row_data(index) {
            row.status = status.into();
            row.detail = detail.into();
            row.kind = kind;
            model.set_row_data(index, row);
        }
    });
}

fn display_name(path: &str) -> SharedString {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(path)
        .into()
}

fn dialog_start_dir(state: &UiState) -> Option<PathBuf> {
    let cfg = lock_state(&state.config);
    cfg.last_used_dir
        .as_deref()
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

fn remember_last_dir(state: &UiState, file: &Path) {
    let Some(parent) = file.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return;
    };
    let remember = {
        let mut cfg = lock_state(&state.config);
        cfg.last_used_dir = Some(parent.to_string_lossy().into_owned());
        cfg.remember_changes
    };
    if remember {
        state.save_if_enabled();
    }
}

fn mark_reference(
    store: &mut DedupStore,
    fingerprint: Option<&PartialFileHash>,
    reference_str: &str,
    reference: &Path,
    weak: &slint::Weak<MainWindow>,
) {
    let Some(hash) = fingerprint else { return };
    if let Err(err) = store.insert(hash, reference_str) {
        let line = format!(
            "warning: could not mark {} as processed: {err}",
            reference.display()
        );
        on_ui(weak, move |win| push_log(win, &line));
    }
}

struct FirstCue {
    start_ms: i64,
    timing: String,
    text: String,
}

/// Read the first cue of a subtitle for the done-state verify preview.
fn load_first_cue(path: &Path) -> Option<FirstCue> {
    let bytes = std::fs::read(path).ok()?;
    let (text, _encoding) = decode_bytes(&bytes, None, None).ok()?;
    let format = SubtitleFormat::from_path(path)?;
    let mut cues = parse_cues(&text, format).ok()?;
    if cues.is_empty() {
        return None;
    }
    let first = cues.remove(0);
    let body = first
        .text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if body.is_empty() {
        return None;
    }
    let mut preview = body;
    if preview.chars().count() > 220 {
        preview = preview.chars().take(219).collect::<String>() + "…";
    }
    let timing = format!(
        "{} → {}",
        format_hms_ms(first.start_ms, ','),
        format_hms_ms(first.end_ms, ',')
    );
    Some(FirstCue {
        start_ms: first.start_ms,
        timing,
        text: preview,
    })
}

struct DriftResult {
    output_path: PathBuf,
    base_bytes: Vec<u8>,
    cue: Option<FirstCue>,
    frame: Option<PathBuf>,
}

fn is_video_reference(path: &Path) -> bool {
    const VIDEO_EXTS: &[&str] = &[
        "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    ];
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            VIDEO_EXTS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// Extract a frame from a video reference at `time_ms` for the verify preview.
fn extract_verify_frame(reference: &Path, time_ms: i64, out_path: &Path) -> bool {
    if !is_video_reference(reference) {
        return false;
    }
    let Some(ffmpeg) = subsync_platform::find_on_path("ffmpeg") else {
        return false;
    };
    let _ = std::fs::remove_file(out_path);
    let timestamp = format!("{:.3}", time_ms.max(0) as f64 / 1000.0);
    let status = subsync_platform::silent_command(ffmpeg)
        .args(["-y", "-v", "error", "-ss", &timestamp, "-i"])
        .arg(reference)
        .args(["-frames:v", "1", "-vf", "scale=640:-2"])
        .arg(out_path)
        .status();
    status.is_ok_and(|status| status.success()) && out_path.is_file()
}

fn verify_frame_path() -> PathBuf {
    std::env::temp_dir().join(format!("subsync-verify-frame-{}.jpg", std::process::id()))
}

fn load_verify_image(path: &Path) -> Option<slint::Image> {
    slint::Image::load_from_path(path).ok()
}

fn scan_issue_summary(report: &RepairReport) -> Vec<String> {
    let mut parts = Vec::new();
    if report.overlaps_fixed > 0 {
        parts.push(format!("{} overlapping cue(s)", report.overlaps_fixed));
    }
    if report.durations_extended > 0 {
        parts.push(format!("{} short cue(s)", report.durations_extended));
    }
    if report.cues_shortened > 0 {
        parts.push(format!(
            "{} cue(s) trimmed to avoid overlap",
            report.cues_shortened
        ));
    }
    if report.cps_exceeded > 0 {
        parts.push(format!("{} very fast line(s)", report.cps_exceeded));
    }
    if report.hi_annotations_removed > 0 {
        parts.push(format!(
            "{} hearing-impaired tag(s)",
            report.hi_annotations_removed
        ));
    }
    if report.empty_cues_removed > 0 {
        parts.push(format!("{} empty cue(s)", report.empty_cues_removed));
    }
    parts
}

fn plural_count(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

fn join_plain(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        many => {
            let (last, rest) = many.split_last().expect("non-empty list");
            format!("{}, and {last}", rest.join(", "))
        }
    }
}

fn plain_issue_summary(report: &RepairReport) -> Vec<String> {
    let mut parts = Vec::new();
    if report.overlaps_fixed > 0 {
        parts.push(plural_count(
            report.overlaps_fixed,
            "overlapping line",
            "overlapping lines",
        ));
    }
    if report.durations_extended > 0 {
        parts.push(plural_count(
            report.durations_extended,
            "very short line",
            "very short lines",
        ));
    }
    if report.cues_shortened > 0 {
        parts.push(plural_count(
            report.cues_shortened,
            "line trimmed to avoid overlap",
            "lines trimmed to avoid overlap",
        ));
    }
    if report.cps_exceeded > 0 {
        parts.push(plural_count(
            report.cps_exceeded,
            "too-fast line",
            "too-fast lines",
        ));
    }
    if report.hi_annotations_removed > 0 {
        parts.push(plural_count(
            report.hi_annotations_removed,
            "accessibility tag",
            "accessibility tags",
        ));
    }
    if report.empty_cues_removed > 0 {
        parts.push(plural_count(
            report.empty_cues_removed,
            "empty line",
            "empty lines",
        ));
    }
    parts
}

fn clear_scan(win: &MainWindow) {
    win.set_scan_visible(false);
    win.set_scan_warning(false);
    win.set_scan_summary("".into());
    win.set_scan_detail("".into());
    win.set_show_scan_details(false);
    win.set_can_fix_issues(false);
    win.set_can_normalize(false);
    win.set_can_undo(false);
}

fn set_scan_problem(win: &MainWindow, summary: String, can_undo: bool) {
    win.set_scan_visible(true);
    win.set_scan_warning(true);
    win.set_scan_summary(summary.into());
    win.set_scan_detail("".into());
    win.set_can_fix_issues(false);
    win.set_can_normalize(false);
    win.set_can_undo(can_undo);
}

/// Keep the cleanup card visible so the user can read the result even when the
/// re-scan found nothing left to fix.
fn show_scan_message(win: &MainWindow, fallback_summary: &str, status: &str, warning: bool) {
    win.set_scan_visible(true);
    if win.get_scan_summary().trim().is_empty() {
        win.set_scan_summary(fallback_summary.into());
        win.set_scan_warning(warning);
    }
    win.set_scan_status(status.into());
}

/// silently inspect the selected subtitle for timing/text and encoding issues.
fn run_preflight_scan(win: &MainWindow, state: &UiState) {
    let path_str = win.get_subtitle_path().trim().to_string();
    win.set_scan_status("".into());
    if path_str.is_empty() {
        clear_scan(win);
        return;
    }
    let path = PathBuf::from(&path_str);
    let can_undo = lock_state(&state.undo)
        .as_ref()
        .is_some_and(|snapshot| snapshot.path == path);
    if is_image_subtitle_file(&path) {
        set_scan_problem(win, image_subtitle_message(&path), false);
        return;
    }
    let cfg = lock_state(&state.config).clone();
    let format = match text_subtitle_format(&path) {
        Ok(format) => format,
        Err(err) => {
            set_scan_problem(
                win,
                format!("Could not inspect this subtitle: {err}"),
                can_undo,
            );
            return;
        }
    };
    let raw = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) => {
            set_scan_problem(
                win,
                format!("Could not read this subtitle: {err}"),
                can_undo,
            );
            return;
        }
    };
    let (text, _encoding) = match decode_bytes(
        &raw,
        cfg.encoding_override.as_deref(),
        cfg.language_hint.as_deref(),
    ) {
        Ok(decoded) => decoded,
        Err(err) => {
            set_scan_problem(
                win,
                format!("Could not decode this subtitle: {err}"),
                can_undo,
            );
            return;
        }
    };
    let cues = match parse_cues(&text, format) {
        Ok(cues) => cues,
        Err(err) => {
            set_scan_problem(
                win,
                format!("Could not parse this subtitle: {err}"),
                can_undo,
            );
            return;
        }
    };
    let report = scan_cues(&cues);
    let issues = scan_issue_summary(&report);
    let plain_issues = plain_issue_summary(&report);
    let issue_present = !issues.is_empty();
    let normalized = normalize_bytes(
        &raw,
        cfg.encoding_override.as_deref(),
        cfg.language_hint.as_deref(),
        false,
    )
    .ok();
    let (encoding_text, encoding_issue) = match normalized {
        Some(norm) => {
            let source = norm.source_encoding.to_string();
            let utf8 = source.eq_ignore_ascii_case("utf-8") || source.eq_ignore_ascii_case("utf8");
            if norm.mojibake_repaired {
                (
                    format!("{source} with mojibake — normalize to clean UTF-8"),
                    true,
                )
            } else if !utf8 {
                (format!("{source} — normalize to clean UTF-8"), true)
            } else {
                (source, false)
            }
        }
        None => ("could not decode".to_string(), false),
    };
    let supports_preserve = subsync_subtitle::repair::repair_preserves_format(format);
    let mut lines = Vec::new();
    if issue_present {
        lines.push(format!("Found: {}", issues.join(", ")));
    } else {
        lines.push("No timing or text issues found.".to_string());
    }
    lines.push(format!("Encoding: {encoding_text}"));
    if issue_present && !supports_preserve {
        lines.push(
            "One-click repair supports SRT, VTT, and SBV; other formats can be repaired with the CLI."
                .to_string(),
        );
    }

    let mut summary_parts = Vec::new();
    if issue_present && supports_preserve {
        summary_parts.push(format!(
            "We can tidy up {} before syncing.",
            join_plain(&plain_issues)
        ));
    } else if issue_present {
        summary_parts.push(
            "Some text issues in this format need the command-line tool to repair.".to_string(),
        );
    }
    if encoding_issue {
        summary_parts.push(
            "We can also fix the text encoding so special characters display correctly."
                .to_string(),
        );
    }

    win.set_scan_visible(issue_present || encoding_issue);
    win.set_scan_warning(issue_present || encoding_issue);
    win.set_scan_summary(summary_parts.join(" ").into());
    win.set_scan_detail(lines.join("\n").into());
    win.set_can_fix_issues(issue_present && supports_preserve);
    win.set_can_normalize(encoding_issue);
    win.set_can_undo(can_undo);
}

fn snapshot_original(state: &UiState, path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("could not read original: {err}"))?;
    *lock_state(&state.undo) = Some(UndoSnapshot {
        path: path.to_path_buf(),
        bytes,
    });
    Ok(())
}

fn valid_recent_items(cfg: &AppConfig) -> Vec<RecentItem> {
    cfg.recent_files
        .iter()
        .filter(|item| !item.subtitle.trim().is_empty() && !item.reference.trim().is_empty())
        .take(6)
        .cloned()
        .collect()
}

fn recent_rows_from(cfg: &AppConfig) -> Vec<RecentRow> {
    valid_recent_items(cfg)
        .into_iter()
        .map(|item| RecentRow {
            name: display_name(&item.subtitle),
            detail: format!("with {}", display_name(&item.reference)).into(),
        })
        .collect()
}

fn refresh_recents(win: &MainWindow, state: &UiState) {
    let rows = recent_rows_from(&lock_state(&state.config));
    win.set_recent_rows(ModelRc::new(VecModel::from(rows)));
}

fn remember_recent_shared(
    config: &Mutex<AppConfig>,
    config_path: Option<&Path>,
    reference: &Path,
    subtitle: &Path,
) -> Vec<RecentRow> {
    let entry = RecentItem {
        reference: reference.display().to_string(),
        subtitle: subtitle.display().to_string(),
    };
    let mut cfg = lock_state(config);
    cfg.recent_files
        .retain(|item| !item.subtitle.eq_ignore_ascii_case(&entry.subtitle));
    cfg.recent_files.insert(0, entry);
    cfg.recent_files.truncate(8);
    let remember = cfg.remember_changes;
    let rows = recent_rows_from(&cfg);
    if remember
        && let Some(path) = config_path
        && let Err(err) = cfg.save_to(path)
    {
        eprintln!("warning: failed to save config: {err}");
    }
    rows
}

fn drift_preset_factor(preset: &str) -> Option<f64> {
    let trimmed = preset.trim();
    let normalized = trimmed
        .strip_prefix("Film speed (")
        .and_then(|value| value.strip_suffix(')'))
        .unwrap_or(trimmed);
    let (from, to) = match normalized {
        "23.976 → 25 fps" => (23.976, 25.0),
        "25 → 23.976 fps" => (25.0, 23.976),
        "23.976 → 24 fps" => (23.976, 24.0),
        "24 → 23.976 fps" => (24.0, 23.976),
        "24 → 25 fps" => (24.0, 25.0),
        "25 → 24 fps" => (25.0, 24.0),
        "29.97 → 23.976 fps" => (29.97, 23.976),
        _ => return None,
    };
    fps_factor(from, to).ok()
}

fn post_sync_repair(path: &Path, enabled: bool, strip_hi: bool) -> (String, Option<String>) {
    if !enabled && !strip_hi {
        return (String::new(), None);
    }
    let opts = if enabled {
        RepairOptions {
            strip_hi,
            ..Default::default()
        }
    } else {
        RepairOptions {
            fix_overlaps: false,
            min_duration_ms: 0,
            min_gap_ms: 0,
            max_cps: 0.0,
            strip_hi: true,
        }
    };
    match repair_subtitle_in_place(path, &opts) {
        Ok(report) if report.changed() => {
            let note = format!(
                " · repaired ({} overlaps, {} durations, {} HI tags)",
                report.overlaps_fixed, report.durations_extended, report.hi_annotations_removed
            );
            (note, None)
        }
        Ok(_) => (String::new(), None),
        Err(err) => (
            String::new(),
            Some(format!(
                "warning: repair failed for {}: {err}",
                path.display()
            )),
        ),
    }
}

#[cfg(windows)]
fn open_url(url: &str) {
    let _ = subsync_platform::silent_command("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}

#[cfg(not(windows))]
fn open_url(url: &str) {
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

#[cfg(windows)]
fn open_file_in_folder(path: &Path) {
    if path.is_file() {
        let _ = subsync_platform::silent_command("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn();
    } else if let Some(parent) = path.parent() {
        let _ = subsync_platform::silent_command("explorer")
            .arg(parent)
            .spawn();
    }
}

#[cfg(not(windows))]
fn open_file_in_folder(path: &Path) {
    let target = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    let _ = std::process::Command::new("xdg-open").arg(target).spawn();
}

/// Handle a file dropped onto the window, classifying it as the subtitle to
/// fix or as the reference (video, audio, or already-synced subtitle).
fn handle_dropped_file(win: &MainWindow, state: &UiState, path: &Path) {
    if win.get_is_running() {
        return;
    }
    if is_subtitle_extension(path) {
        assign_subtitle(win, path, false);
    } else {
        assign_primary_reference(win, path);
    }
    refresh_file_names(win);
    refresh_sync_flow(win);
    run_preflight_scan(win, state);
    remember_last_dir(state, path);
    let ready =
        !win.get_reference_path().trim().is_empty() && !win.get_subtitle_path().trim().is_empty();
    let subtitle_path = PathBuf::from(win.get_subtitle_path().trim());
    if is_image_subtitle_file(&subtitle_path) {
        set_status(
            win,
            StatusKind::Failed,
            "Failed: Image-based subtitles need OCR and are not supported.",
        );
    } else if ready {
        set_status(win, StatusKind::Info, "Files ready. Choose Fix subtitles.");
    } else if win.get_reference_path().trim().is_empty() {
        set_status(
            win,
            StatusKind::Info,
            "Subtitle selected. Add the matching video to continue.",
        );
    } else {
        set_status(
            win,
            StatusKind::Info,
            "Reference selected. Add the subtitle to fix.",
        );
    }
}

/// Register OS drag-and-drop through the winit window event loop.
fn register_file_drop(ui: &MainWindow, state: &Arc<UiState>) {
    let weak = ui.as_weak();
    let state = Arc::clone(state);
    ui.window().on_winit_window_event(move |_window, event| {
        match event {
            winit::event::WindowEvent::HoveredFile(_) => {
                if let Some(win) = weak.upgrade() {
                    win.set_drag_hover(true);
                }
            }
            winit::event::WindowEvent::HoveredFileCancelled => {
                if let Some(win) = weak.upgrade() {
                    win.set_drag_hover(false);
                }
            }
            winit::event::WindowEvent::DroppedFile(path) => {
                if let Some(win) = weak.upgrade() {
                    win.set_drag_hover(false);
                    handle_dropped_file(&win, &state, path);
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

/// Debug-only preview hook used by the screenshot/QA harness. It is compiled
/// out of release builds and does nothing unless `SUBSYNC_QA_STATE` is set.
#[cfg(debug_assertions)]
fn apply_qa_preview(win: &MainWindow) {
    if let Ok(tab) = std::env::var("SUBSYNC_QA_TAB")
        && let Ok(tab) = tab.parse::<i32>()
    {
        win.set_active_tab(tab);
    }
    if std::env::var("SUBSYNC_QA_SETTINGS").is_ok_and(|value| value == "1") {
        win.set_show_settings(true);
    }
    if std::env::var("SUBSYNC_QA_ABOUT").is_ok_and(|value| value == "1") {
        win.set_show_about(true);
    }
    if std::env::var("SUBSYNC_QA_LOG").is_ok_and(|value| value == "1") {
        win.set_show_about(false);
        win.set_show_log(true);
        win.set_log_text(
            "Started: Movie.srt\nReference: Movie.mkv\nMatching subtitle timing...\nDone: Synced with ffsubsync"
                .into(),
        );
    }
    if std::env::var("SUBSYNC_QA_ADVANCED").is_ok_and(|value| value == "1") {
        win.set_show_sync_advanced(true);
    }
    if let Ok(theme) = std::env::var("SUBSYNC_QA_THEME") {
        win.set_theme_mode(theme.into());
    }
    if std::env::var("SUBSYNC_QA_TIMING_HELP").is_ok_and(|value| value == "1") {
        win.set_show_timing_help(true);
    }
    if let Ok(hint) = std::env::var("SUBSYNC_QA_MATCH_HINT") {
        win.set_match_hint(hint.into());
    }
    if std::env::var("SUBSYNC_QA_RECENTS").is_ok_and(|value| value == "1") {
        win.set_recent_rows(ModelRc::new(VecModel::from(vec![
            RecentRow {
                name: "Episode.01.srt".into(),
                detail: "with Episode.01.mkv".into(),
            },
            RecentRow {
                name: "Documentary.en.vtt".into(),
                detail: "with Documentary.mp4".into(),
            },
        ])));
    }
    if std::env::var("SUBSYNC_QA_SCAN").is_ok_and(|value| value == "1") {
        win.set_scan_visible(true);
        win.set_scan_warning(true);
        win.set_scan_summary(
            "We can tidy up 3 overlapping lines, 2 very short lines, and 1 accessibility tag before syncing. We can also fix the text encoding so special characters display correctly."
                .into(),
        );
        win.set_scan_detail(
            "Found: 3 overlapping cue(s), 2 short cue(s), 1 hearing-impaired tag(s)\nEncoding: windows-1252 — normalize to clean UTF-8"
                .into(),
        );
        if std::env::var("SUBSYNC_QA_SCAN_DETAILS").is_ok_and(|value| value == "1") {
            win.set_show_scan_details(true);
        }
        win.set_can_fix_issues(true);
        win.set_can_normalize(true);
        if std::env::var("SUBSYNC_QA_UNDO").is_ok_and(|value| value == "1") {
            win.set_can_undo(true);
        }
    }
    if std::env::var("SUBSYNC_QA_EMBEDDED").is_ok_and(|value| value == "1") {
        win.set_embedded_summary(
            "2 subtitle track(s) found. Extract a text track to use it.".into(),
        );
        win.set_embedded_rows(ModelRc::new(VecModel::from(vec![
            EmbeddedRow {
                label: "Track 1 · eng".into(),
                detail: "English · Stream 2 · subrip · default".into(),
                extractable: true,
            },
            EmbeddedRow {
                label: "Track 2 · jpn".into(),
                detail: "Stream 3 · hdmv_pgs_subtitle · image-based, needs OCR".into(),
                extractable: false,
            },
        ])));
    }
    if std::env::var("SUBSYNC_QA_UPDATE_NOTES").is_ok_and(|value| value == "1") {
        let notes = updates::format_release_notes_sections(
            "## What's new\n- Safer updates with clear progress and retry options\n- Sharper vector brand icon across all display scales\n### Fixes\n- Fixed the app closing without installing updates\n- ci: pin workflow action SHA",
        );
        win.set_update_state(UpdateState::Available);
        win.set_update_available_version("v0.2.0".into());
        win.set_update_status(
            "SubSync v0.2.0 is available. Click Download update to prepare it safely.".into(),
        );
        win.set_update_notes(notes.summary.into());
        win.set_update_technical_notes(notes.technical.into());
    }
    if std::env::var("SUBSYNC_QA_UPDATE_DOWNLOAD").is_ok_and(|value| value == "1") {
        let notes = updates::format_release_notes_sections(
            "## What's new\n- In-app download progress and checksum verification\n- Built-in audio decoding without FFmpeg",
        );
        win.set_show_about(true);
        win.set_update_state(UpdateState::Downloading);
        win.set_update_available_version("v0.2.0".into());
        win.set_update_busy(true);
        win.set_update_progress(0.42);
        win.set_update_status("Downloading SubSync v0.2.0: 4.4 / 10.5 MB (42%)".into());
        win.set_update_notes(notes.summary.into());
        win.set_update_technical_notes(notes.technical.into());
    }
    if std::env::var("SUBSYNC_QA_BATCH_OPTIONS").is_ok_and(|value| value == "1") {
        win.set_batch_repair(true);
        win.set_batch_strip_hi(true);
    }
    let Ok(state) = std::env::var("SUBSYNC_QA_STATE") else {
        return;
    };
    let dir = std::env::var("SUBSYNC_QA_DIR")
        .map_or_else(|_| PathBuf::from(r"C:\Movies\Demo"), PathBuf::from);
    let reference = dir.join("Movie.mkv");
    let subtitle = dir.join("Movie.srt");
    let synced = dir.join("Movie.synced.srt");
    let set_files = |win: &MainWindow, reference_path: &Path, subtitle_path: &Path, auto: bool| {
        win.set_reference_path(reference_path.display().to_string().into());
        win.set_reference_name(display_name(&reference_path.display().to_string()));
        win.set_subtitle_path(subtitle_path.display().to_string().into());
        win.set_subtitle_name(display_name(&subtitle_path.display().to_string()));
        win.set_subtitle_found_auto(auto);
    };
    match state.as_str() {
        "empty" => {
            win.set_reference_path("".into());
            win.set_reference_name("".into());
            win.set_subtitle_path("".into());
            win.set_subtitle_name("".into());
            win.set_flow_state(FlowState::Empty);
        }
        "subtitle_only" => {
            win.set_reference_path("".into());
            win.set_reference_name("".into());
            win.set_subtitle_path(subtitle.display().to_string().into());
            win.set_subtitle_name(display_name(&subtitle.display().to_string()));
            win.set_subtitle_found_auto(false);
            win.set_flow_state(FlowState::Empty);
        }
        "sidecar" => {
            set_files(win, &reference, &subtitle, true);
            win.set_flow_state(FlowState::FilesReady);
        }
        "files_ready" => {
            set_files(win, &reference, &subtitle, false);
            win.set_flow_state(FlowState::FilesReady);
        }
        "syncing" => {
            set_files(win, &reference, &subtitle, false);
            win.set_is_running(true);
            win.set_flow_state(FlowState::Syncing);
            win.set_progress(0.62);
            win.set_status_text("Aligning speech…".into());
        }
        "done" => {
            set_files(win, &reference, &subtitle, true);
            win.set_progress(1.0);
            win.set_last_output(synced.display().to_string().into());
            win.set_preview_available(true);
            win.set_preview_timing("00:00:02,500 → 00:00:05,120".into());
            win.set_preview_text("This is the first synced line.".into());
            if let Ok(frame_path) = std::env::var("SUBSYNC_QA_VERIFY_FRAME")
                && let Some(image) = load_verify_image(Path::new(&frame_path))
            {
                win.set_preview_image(image);
                win.set_preview_image_available(true);
            }
            win.set_flow_state(FlowState::Done);
        }
        "image_sub" => {
            let sup = dir.join("Movie.sup");
            set_files(win, &reference, &sup, false);
            win.set_scan_visible(true);
            win.set_scan_warning(true);
            win.set_scan_summary(image_subtitle_message(&sup).into());
            win.set_scan_detail("".into());
            win.set_can_fix_issues(false);
            win.set_can_normalize(false);
            win.set_can_undo(false);
            win.set_error_message(
                format!(
                    "{}. Use a text subtitle instead.",
                    image_subtitle_message(&sup)
                )
                .into(),
            );
            win.set_flow_state(FlowState::Error);
        }
        "error" => {
            set_files(win, &reference, &subtitle, true);
            win.set_error_message(
                "Could not find the video file. Choose the video again, then try once more.".into(),
            );
            win.set_flow_state(FlowState::Error);
        }
        _ => {}
    }
}

/// Signed distance test for an axis-aligned rounded rectangle inside
/// `[left, left + width] × [top, top + height]` with corner `radius`.
fn in_rounded_rect(
    point_x: f32,
    point_y: f32,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    radius: f32,
) -> bool {
    let center_x = left + width * 0.5;
    let center_y = top + height * 0.5;
    let dx = (point_x - center_x).abs() - (width * 0.5 - radius);
    let dy = (point_y - center_y).abs() - (height * 0.5 - radius);
    let ox = dx.max(0.0);
    let oy = dy.max(0.0);
    (ox * ox + oy * oy).sqrt() + dx.max(dy).min(0.0) <= radius
}

/// Sample the flat `SubSync` mark (`assets/logo/subsync-mark.svg`, `64×64`
/// viewBox) at logical coordinate `(point_x, point_y)`.
fn sample_brand_mark(point_x: f32, point_y: f32) -> [u8; 4] {
    if !in_rounded_rect(point_x, point_y, 0.0, 0.0, 64.0, 64.0, 14.0) {
        return [0, 0, 0, 0];
    }
    if in_rounded_rect(point_x, point_y, 12.0, 15.0, 40.0, 9.0, 4.5) {
        return [0xF8, 0xFA, 0xFC, 0xFF];
    }
    if in_rounded_rect(point_x, point_y, 12.0, 28.0, 28.0, 9.0, 4.5) {
        return [0x94, 0xA3, 0xB8, 0xFF];
    }
    if in_rounded_rect(point_x, point_y, 44.0, 28.0, 8.0, 9.0, 3.0)
        || in_rounded_rect(point_x, point_y, 12.0, 41.0, 20.0, 9.0, 4.5)
    {
        return [0x2D, 0xD4, 0xBF, 0xFF];
    }
    [0x0B, 0x12, 0x20, 0xFF]
}

/// Render the `SubSync` brand mark to an anti-aliased RGBA buffer using 4×4
/// supersampling. Matches `subsync-mark.svg` with zero extra runtime deps.
fn render_brand_icon_rgba(size: u32) -> Vec<u8> {
    const SAMPLES: u32 = 4;
    let mut out = vec![0_u8; (size * size * 4) as usize];
    let inv = 64.0 / (size * SAMPLES) as f32;
    let area = (SAMPLES * SAMPLES) as f32;
    for py in 0..size {
        for px in 0..size {
            let mut red = 0.0_f32;
            let mut green = 0.0_f32;
            let mut blue = 0.0_f32;
            let mut alpha = 0.0_f32;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let sample_x = (px * SAMPLES + sx) as f32 + 0.5;
                    let sample_y = (py * SAMPLES + sy) as f32 + 0.5;
                    let [sr, sg, sb, sa] = sample_brand_mark(sample_x * inv, sample_y * inv);
                    let af = f32::from(sa) / 255.0;
                    red += f32::from(sr) * af;
                    green += f32::from(sg) * af;
                    blue += f32::from(sb) * af;
                    alpha += af;
                }
            }
            let idx = ((py * size + px) * 4) as usize;
            if alpha > 0.0 {
                out[idx] = (red / alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 1] = (green / alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 2] = (blue / alpha).round().clamp(0.0, 255.0) as u8;
                out[idx + 3] = ((alpha / area) * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Configure the native winit window icons so Windows taskbar hover previews,
/// Alt-Tab, and the taskbar button display the `SubSync` mark instead of a
/// generic program icon (`WM_SETICON` for both `ICON_SMALL` and `ICON_BIG`).
fn install_window_icon_hook() {
    let small_icon = winit::window::Icon::from_rgba(render_brand_icon_rgba(32), 32, 32).ok();
    let big_icon = winit::window::Icon::from_rgba(render_brand_icon_rgba(256), 256, 256).ok();
    let _ = slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(move |attrs| {
            let attrs = attrs.with_window_icon(small_icon.clone());
            #[cfg(windows)]
            let attrs = {
                use winit::platform::windows::WindowAttributesExtWindows as _;
                attrs.with_taskbar_icon(big_icon.clone())
            };
            #[cfg(not(windows))]
            let _ = &big_icon;
            attrs
        })
        .select();
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        println!("{VERSION}");
        return Ok(());
    }
    // Check if the updater relaunched us after a failed silent update so the
    // user sees an actionable error instead of a vanished window.
    let update_error_banner = args
        .windows(2)
        .find(|w| w[0] == "--update-error")
        .and_then(|w| {
            let path = PathBuf::from(&w[1]);
            let text = std::fs::read_to_string(&path).ok()?;
            let _ = std::fs::remove_file(&path);
            let trimmed = text.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        });
    let config_path = AppConfig::config_path().ok();
    let config_exists = config_path.as_deref().is_some_and(Path::exists);
    let mut initial_config = config_path
        .as_deref()
        .and_then(|path| AppConfig::load_from(path).ok())
        .unwrap_or_default();
    if !config_exists {
        // Fresh installs present the recommended automatic engine choice.
        initial_config.sync_tool = "auto".into();
    }

    install_window_icon_hook();
    let ui = MainWindow::new()?;
    ui.set_version_text(VERSION.into());
    ui.set_repo_url(REPO_URL.into());
    load_form(&ui, &initial_config);
    let initial_processed =
        DedupStore::open(dedup_store_path(config_path.as_deref())).map_or(0, |store| store.len());
    ui.set_processed_count(initial_processed.to_string().into());

    let state = Arc::new(UiState {
        config: Arc::new(Mutex::new(initial_config.clone())),
        config_path,
        undo: Arc::new(Mutex::new(None)),
        verify: Arc::new(Mutex::new(VerifyState::default())),
        embedded: Arc::new(Mutex::new(Vec::new())),
        staged_update: Arc::new(Mutex::new(None)),
    });
    if let Some(err_text) = update_error_banner {
        ui.set_show_about(true);
        ui.set_update_state(UpdateState::Error);
        ui.set_update_status(format!("The previous update did not finish: {err_text}").into());
        push_log(&ui, &format!("Update error: {err_text}"));
    }
    refresh_preview(&ui, &state);
    refresh_recents(&ui, &state);
    register_file_drop(&ui, &state);
    #[cfg(debug_assertions)]
    apply_qa_preview(&ui);
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let batch_pairs: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(Vec::new()));

    // ---- File / folder pickers ----
    {
        // Primary drop-zone click: accepts a video/audio reference or a
        // subtitle dropped/picked on its own.
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_primary_file(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let mut dialog = rfd::FileDialog::new()
                .add_filter("Video or subtitle", PRIMARY_FILTERS)
                .add_filter("Video and audio", REFERENCE_FILTERS)
                .add_filter("Subtitles", SUBTITLE_FILTERS);
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                handle_dropped_file(&win, &state, &path);
            }
        });
    }
    {
        // Manual reference picker inside Advanced options. Also accepts an
        // already-synced subtitle as the reference.
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_reference(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let mut dialog = rfd::FileDialog::new()
                .add_filter("Media or subtitle", REFERENCE_FILTERS)
                .add_filter("Subtitles", SUBTITLE_FILTERS);
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                assign_manual_reference(&win, &path);
                refresh_file_names(&win);
                refresh_sync_flow(&win);
                run_preflight_scan(&win, &state);
                remember_last_dir(&state, &path);
                let subtitle_path = PathBuf::from(win.get_subtitle_path().trim());
                if is_image_subtitle_file(&subtitle_path) {
                    set_status(
                        &win,
                        StatusKind::Failed,
                        "Failed: Image-based subtitles need OCR and are not supported.",
                    );
                } else {
                    set_status(
                        &win,
                        StatusKind::Info,
                        "Reference selected. Choose Fix subtitles when ready.",
                    );
                }
            }
        });
    }
    {
        // Sidecar chip "Change" and Advanced subtitle picker.
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_subtitle(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let mut dialog = rfd::FileDialog::new().add_filter("Subtitles", SUBTITLE_FILTERS);
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                assign_subtitle(&win, &path, false);
                refresh_file_names(&win);
                refresh_sync_flow(&win);
                run_preflight_scan(&win, &state);
                remember_last_dir(&state, &path);
                if is_image_subtitle_file(&path) {
                    set_status(
                        &win,
                        StatusKind::Failed,
                        "Failed: Image-based subtitles need OCR and are not supported.",
                    );
                } else {
                    set_status(
                        &win,
                        StatusKind::Info,
                        "Subtitle selected. Choose Fix subtitles when ready.",
                    );
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_shift_subtitle(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new().add_filter("Subtitles", SUBTITLE_FILTERS);
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                win.set_shift_subtitle_path(path.display().to_string().into());
                remember_last_dir(&state, &path);
                refresh_preview(&win, &state);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Subtitle selected. Enter an offset to continue.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_convert_subtitle(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new().add_filter("Subtitles", SUBTITLE_FILTERS);
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(path) = dialog.pick_file() {
                win.set_convert_subtitle_path(path.display().to_string().into());
                remember_last_dir(&state, &path);
                refresh_preview(&win, &state);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Subtitle selected. Conversion is ready to start.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_batch_folder(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(dir) = dialog.pick_folder() {
                win.set_batch_folder(dir.display().to_string().into());
                remember_last_dir(&state, &dir);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Folder selected. Load pairs to review the batch.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_batch_video_dir(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(dir) = dialog.pick_folder() {
                win.set_batch_video_dir(dir.display().to_string().into());
                remember_last_dir(&state, &dir);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Video folder selected. Choose the matching subtitle folder.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_batch_subtitle_dir(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(dir) = dialog.pick_folder() {
                win.set_batch_subtitle_dir(dir.display().to_string().into());
                remember_last_dir(&state, &dir);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Subtitle folder selected. Load pairs to review the batch.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_batch_output_dir(move || {
            let Some(win) = weak.upgrade() else { return };
            let mut dialog = rfd::FileDialog::new();
            if let Some(dir) = dialog_start_dir(&state) {
                dialog = dialog.set_directory(dir);
            }
            if let Some(dir) = dialog.pick_folder() {
                win.set_batch_output_dir(dir.display().to_string().into());
                remember_last_dir(&state, &dir);
                set_status(&win, StatusKind::Info, "Batch output folder selected.");
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_destination_folder(move || {
            let Some(win) = weak.upgrade() else { return };
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                win.set_destination_folder(dir.display().to_string().into());
                apply_ui_settings(&win, &state, false);
                refresh_preview(&win, &state);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Automatic sync destination updated.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_pick_manual_destination_folder(move || {
            let Some(win) = weak.upgrade() else { return };
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                win.set_manual_destination_folder(dir.display().to_string().into());
                apply_ui_settings(&win, &state, false);
                refresh_preview(&win, &state);
                set_status(&win, StatusKind::Info, "Manual shift destination updated.");
            }
        });
    }

    // ---- Settings / theme / about ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_settings_changed(move || {
            if let Some(win) = weak.upgrade() {
                apply_ui_settings(&win, &state, false);
                refresh_preview(&win, &state);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_refresh_preview(move || {
            if let Some(win) = weak.upgrade() {
                refresh_preview(&win, &state);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_output_folder(move || {
            let Some(win) = weak.upgrade() else { return };
            let output = win.get_last_output().trim().to_string();
            if output.is_empty() {
                return;
            }
            open_file_in_folder(Path::new(&output));
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_reset_sync(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            win.set_reference_path("".into());
            win.set_reference_name("".into());
            win.set_subtitle_path("".into());
            win.set_subtitle_name("".into());
            win.set_subtitle_found_auto(false);
            win.set_drag_hover(false);
            win.set_error_message("".into());
            win.set_status_text("".into());
            win.set_status_kind(StatusKind::Info);
            win.set_progress(0.0);
            clear_preview(&win);
            clear_scan(&win);
            win.set_scan_status("".into());
            win.set_embedded_summary("".into());
            win.set_embedded_rows(ModelRc::new(VecModel::from(Vec::<EmbeddedRow>::new())));
            lock_state(&state.embedded).clear();
            *lock_state(&state.undo) = None;
            *lock_state(&state.verify) = VerifyState::default();
            refresh_recents(&win, &state);
            win.set_flow_state(FlowState::Empty);
        });
    }
    ui.on_open_releases(move || {
        open_url(updates::RELEASES_PAGE_URL);
    });
    {
        let weak = ui.as_weak();
        ui.on_minimize_window(move || {
            if let Some(win) = weak.upgrade() {
                win.window().set_minimized(true);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_maximize_window(move || {
            if let Some(win) = weak.upgrade() {
                let maximized = win.window().is_maximized();
                win.window().set_maximized(!maximized);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_close_window(move || {
            if let Some(win) = weak.upgrade() {
                let _ = win.hide();
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_check_updates(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_update_busy() {
                return;
            }
            win.set_update_busy(true);
            win.set_update_state(UpdateState::Checking);
            win.set_update_progress(0.0);
            win.set_update_status("Checking GitHub for the latest stable release...".into());
            *lock_state(&state.staged_update) = None;
            let weak = weak.clone();
            let current = VERSION.to_string();
            thread::spawn(move || {
                match updates::fetch_latest_release() {
                    Ok(release) if updates::is_newer(&release.tag, &current) => {
                        let tag = release.tag.clone();
                        let notes = updates::release_notes(&release);
                        let interactive = updates::current_install_kind() != updates::InstallKind::Installed
                            || !updates::is_current_install_writable();
                        on_ui(&weak, move |win| {
                            win.set_update_busy(false);
                            win.set_update_state(UpdateState::Available);
                            win.set_update_available_version(tag.clone().into());
                            win.set_update_interactive(interactive);
                            let hint = if interactive {
                                format!(
                                    "SubSync {tag} is available. Download and verify it here, then launch the setup wizard."
                                )
                            } else {
                                format!(
                                    "SubSync {tag} is available. Click Download update to prepare it safely."
                                )
                            };
                            win.set_update_status(hint.into());
                            win.set_update_notes(notes.summary.into());
                            win.set_update_technical_notes(notes.technical.into());
                            win.set_show_technical_notes(false);
                        });
                    }
                    Ok(_) => {
                        on_ui(&weak, move |win| {
                            win.set_update_busy(false);
                            win.set_update_state(UpdateState::UpToDate);
                            win.set_update_available_version("".into());
                            win.set_update_status(
                                format!("You're on the latest version ({current}).").into(),
                            );
                            win.set_update_notes("".into());
                            win.set_update_technical_notes("".into());
                        });
                    }
                    Err(err) => {
                        let text = format!(
                            "Could not check for updates: {err}. You can retry or download manually from Releases."
                        );
                        updates::append_updater_log(&format!("Check failed: {err}"));
                        on_ui(&weak, move |win| {
                            win.set_update_busy(false);
                            win.set_update_state(UpdateState::Error);
                            win.set_update_status(text.clone().into());
                            push_log(win, &text);
                        });
                    }
                }
            });
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_install_update(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_update_busy() {
                return;
            }

            // Phase 2: If a verified installer is already staged, explicitly hand off now.
            if let Some(staged) = lock_state(&state.staged_update).clone() {
                win.set_update_busy(true);
                win.set_update_state(UpdateState::Installing);
                win.set_update_progress(1.0);
                win.set_update_status(
                    if staged.interactive {
                        format!("Opening the verified SubSync {} setup wizard...", staged.tag)
                    } else {
                        format!(
                            "Starting SubSync {} installer. SubSync will reopen automatically...",
                            staged.tag
                        )
                    }
                    .into(),
                );
                let weak = weak.clone();
                let state_cleanup = Arc::clone(&state);
                let current = VERSION.to_string();
                thread::spawn(move || {
                    match updates::launch_updater(
                        &current,
                        Some(&staged.installer_path),
                        staged.interactive,
                    ) {
                        Ok(()) => {
                            if staged.interactive {
                                *lock_state(&state_cleanup.staged_update) = None;
                                on_ui(&weak, move |win| {
                                    win.set_update_busy(false);
                                    win.set_update_state(UpdateState::Idle);
                                    win.set_update_status(
                                        format!(
                                            "Setup wizard launched for SubSync {}. Close SubSync if Setup asks.",
                                            staged.tag
                                        )
                                        .into(),
                                    );
                                });
                            } else {
                                // Graceful shutdown — never abruptly force-exit before saving state.
                                let _ = slint::invoke_from_event_loop(move || {
                                    state_cleanup.save_if_enabled();
                                    let _ = slint::quit_event_loop();
                                });
                            }
                        }
                        Err(err) => {
                            updates::cleanup_staged_installer(&staged.installer_path);
                            *lock_state(&state_cleanup.staged_update) = None;
                            let text = format!(
                                "Could not start the installer: {err}. Try again or use Manual download."
                            );
                            updates::append_updater_log(&format!("Handoff failed: {err}"));
                            on_ui(&weak, move |win| {
                                win.set_update_busy(false);
                                win.set_update_progress(0.0);
                                win.set_update_state(UpdateState::Error);
                                win.set_update_status(text.clone().into());
                                push_log(win, &text);
                            });
                        }
                    }
                });
                return;
            }

            // Phase 1: Check -> Download (progress %) -> Verify -> Ready to install.
            win.set_update_busy(true);
            win.set_update_state(UpdateState::Checking);
            win.set_update_progress(0.0);
            win.set_update_status("Checking for the latest stable release...".into());
            let weak = weak.clone();
            let state = Arc::clone(&state);
            let current = VERSION.to_string();
            thread::spawn(move || {
                let release = match updates::fetch_latest_release() {
                    Ok(release) => release,
                    Err(err) => {
                        let text = format!(
                            "Could not check for updates: {err}. Retry or use Manual download."
                        );
                        updates::append_updater_log(&format!("Install check failed: {err}"));
                        on_ui(&weak, move |win| {
                            win.set_update_busy(false);
                            win.set_update_progress(0.0);
                            win.set_update_state(UpdateState::Error);
                            win.set_update_status(text.clone().into());
                            push_log(win, &text);
                        });
                        return;
                    }
                };
                if !updates::is_newer(&release.tag, &current) {
                    on_ui(&weak, move |win| {
                        win.set_update_busy(false);
                        win.set_update_progress(0.0);
                        win.set_update_state(UpdateState::UpToDate);
                        win.set_update_status(
                            format!("You're on the latest version ({current}).").into(),
                        );
                    });
                    return;
                }
                let tag = release.tag.clone();
                let notes = updates::release_notes(&release);
                let advertised_total = updates::installer_size(&release);
                on_ui(&weak, {
                    let tag = tag.clone();
                    let summary = notes.summary.clone();
                    let technical = notes.technical.clone();
                    move |win| {
                        win.set_update_state(UpdateState::Downloading);
                        win.set_update_available_version(tag.clone().into());
                        win.set_update_notes(summary.into());
                        win.set_update_technical_notes(technical.into());
                        win.set_update_status(format!("Downloading SubSync {tag}...").into());
                    }
                });
                let weak_progress = weak.clone();
                let tag_progress = tag.clone();
                let installer = match updates::download_update(&release, move |downloaded, asset_total| {
                    let total = if asset_total > 0 {
                        asset_total
                    } else {
                        advertised_total
                    };
                    let fraction = if total > 0 {
                        (downloaded.min(total) as f32 / total as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let megabytes = downloaded as f64 / (1024.0 * 1024.0);
                    let label = if total > 0 {
                        format!(
                            "Downloading SubSync {tag_progress}: {megabytes:.1} / {:.1} MB ({}%)",
                            total as f64 / (1024.0 * 1024.0),
                            (fraction * 100.0).round() as u32
                        )
                    } else {
                        format!("Downloading SubSync {tag_progress}: {megabytes:.1} MB")
                    };
                    on_ui(&weak_progress, move |win| {
                        win.set_update_progress(fraction);
                        win.set_update_status(label.into());
                    });
                }) {
                    Ok(path) => path,
                    Err(err) => {
                        let text = format!(
                            "Download failed: {err}. No files were changed. Retry or use Manual download."
                        );
                        updates::append_updater_log(&format!("Download failed: {err}"));
                        on_ui(&weak, move |win| {
                            win.set_update_busy(false);
                            win.set_update_progress(0.0);
                            win.set_update_state(UpdateState::Error);
                            win.set_update_status(text.clone().into());
                            push_log(win, &text);
                        });
                        return;
                    }
                };
                on_ui(&weak, {
                    let tag = tag.clone();
                    move |win| {
                        win.set_update_state(UpdateState::Verifying);
                        win.set_update_progress(1.0);
                        win.set_update_status(format!("Verifying SubSync {tag} download...").into());
                    }
                });
                if let Err(err) = updates::verify_staged_update(&release, &installer) {
                    updates::cleanup_staged_installer(&installer);
                    let text = format!(
                        "Verification failed: {err}. The download was discarded for your safety."
                    );
                    updates::append_updater_log(&format!("Verify failed: {err}"));
                    on_ui(&weak, move |win| {
                        win.set_update_busy(false);
                        win.set_update_progress(0.0);
                        win.set_update_state(UpdateState::Error);
                        win.set_update_status(text.clone().into());
                        push_log(win, &text);
                    });
                    return;
                }
                let kind = updates::current_install_kind();
                let writable = updates::is_current_install_writable();
                let interactive = kind != updates::InstallKind::Installed || !writable;
                let ready_message = match kind {
                    updates::InstallKind::DevBuild => format!(
                        "SubSync {tag} is verified. You're running a developer build, so click Open setup wizard to install cleanly without overwriting this folder."
                    ),
                    updates::InstallKind::Portable => format!(
                        "SubSync {tag} is verified. This looks like a portable copy — click Open setup wizard, or extract the portable ZIP from Manual download."
                    ),
                    updates::InstallKind::Installed if !writable => format!(
                        "SubSync {tag} is verified. This install folder needs administrator access — click Open setup wizard to complete the update."
                    ),
                    updates::InstallKind::Manual => format!(
                        "SubSync {tag} is verified. Click Open setup wizard to finish updating."
                    ),
                    updates::InstallKind::Installed => format!(
                        "SubSync {tag} is downloaded and verified. Click Restart to finish updating."
                    ),
                };
                *lock_state(&state.staged_update) = Some(StagedUpdate {
                    tag: tag.clone(),
                    installer_path: installer,
                    interactive,
                });
                on_ui(&weak, move |win| {
                    win.set_update_busy(false);
                    win.set_update_progress(1.0);
                    win.set_update_interactive(interactive);
                    win.set_update_state(UpdateState::ReadyToInstall);
                    win.set_update_status(ready_message.into());
                });
            });
        });
    }

    // ---- Recents ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_open_recent(move |index| {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let item = {
                let cfg = lock_state(&state.config);
                valid_recent_items(&cfg).get(index as usize).cloned()
            };
            let Some(item) = item else { return };
            let reference = PathBuf::from(item.reference);
            let subtitle = PathBuf::from(item.subtitle);
            if !reference.exists() || !subtitle.exists() {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: One of those recent files is no longer available.",
                );
                return;
            }
            let reference_string = reference.display().to_string();
            let subtitle_string = subtitle.display().to_string();
            win.set_reference_path(reference_string.clone().into());
            win.set_reference_name(display_name(&reference_string));
            win.set_subtitle_path(subtitle_string.clone().into());
            win.set_subtitle_name(display_name(&subtitle_string));
            win.set_subtitle_found_auto(false);
            clear_preview(&win);
            refresh_sync_flow(&win);
            run_preflight_scan(&win, &state);
            remember_last_dir(&state, &subtitle);
            if is_image_subtitle_file(&subtitle) {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: Image-based subtitles need OCR and are not supported.",
                );
            } else {
                set_status(&win, StatusKind::Info, "Files ready. Choose Fix subtitles.");
            }
        });
    }

    // ---- Pre-flight Review & fix ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_apply_fixes(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let path = PathBuf::from(win.get_subtitle_path().trim());
            if path.as_os_str().is_empty() {
                return;
            }
            let can_fix = win.get_can_fix_issues();
            let can_normalize = win.get_can_normalize();
            if !can_fix && !can_normalize {
                return;
            }
            if let Err(err) = snapshot_original(&state, &path) {
                win.set_scan_status(format!("Could not start cleanup: {err}").into());
                return;
            }
            let mut messages = Vec::new();
            let mut changed = false;
            if can_fix {
                let opts = RepairOptions {
                    strip_hi: true,
                    ..Default::default()
                };
                match repair_subtitle_in_place(&path, &opts) {
                    Ok(report) => {
                        if report.changed() {
                            changed = true;
                            messages.push(format!(
                                "Cleaned up {}.",
                                join_plain(&plain_issue_summary(&report))
                            ));
                        }
                    }
                    Err(err) => {
                        *lock_state(&state.undo) = None;
                        let message = format!("Could not clean up this subtitle: {err}");
                        run_preflight_scan(&win, &state);
                        show_scan_message(
                            &win,
                            "Could not clean up this subtitle.",
                            &message,
                            true,
                        );
                        set_status(&win, StatusKind::Failed, &format!("Failed: {message}"));
                        push_log(&win, &format!("Review & fix failed: {err}"));
                        return;
                    }
                }
            }
            if can_normalize {
                let cfg = lock_state(&state.config).clone();
                match normalize_encoding_file(&cfg, &path, &path, &TextJobOptions::default(), false)
                {
                    Ok(_) => {
                        changed = true;
                        messages.push("Fixed the text encoding.".to_string());
                    }
                    Err(err) => {
                        let message = format!("Could not fix the text encoding: {err}");
                        run_preflight_scan(&win, &state);
                        show_scan_message(&win, "Could not fix the text encoding.", &message, true);
                        set_status(&win, StatusKind::Failed, &format!("Failed: {message}"));
                        push_log(&win, &format!("Encoding normalization failed: {err}"));
                        return;
                    }
                }
            }
            if !changed {
                *lock_state(&state.undo) = None;
            }
            let message = if messages.is_empty() {
                "No changes were needed.".to_string()
            } else {
                messages.join(" ")
            };
            run_preflight_scan(&win, &state);
            if changed {
                win.set_scan_visible(true);
                win.set_scan_warning(false);
                win.set_scan_summary(format!("{message} Ready to sync.").into());
                win.set_scan_status("You can undo this before syncing if needed.".into());
            } else {
                win.set_scan_visible(true);
                win.set_scan_warning(false);
                win.set_scan_summary("No cleanup was needed. Ready to sync.".into());
                win.set_scan_status("".into());
            }
            set_status(&win, StatusKind::Ok, &format!("Done: {message}"));
            push_log(&win, &format!("Review & fix: {message}"));
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_normalize_encoding(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let path = PathBuf::from(win.get_subtitle_path().trim());
            if path.as_os_str().is_empty() {
                return;
            }
            if let Err(err) = snapshot_original(&state, &path) {
                win.set_scan_status(format!("Could not start encoding fix: {err}").into());
                return;
            }
            let cfg = lock_state(&state.config).clone();
            match normalize_encoding_file(&cfg, &path, &path, &TextJobOptions::default(), false) {
                Ok(result) => {
                    run_preflight_scan(&win, &state);
                    win.set_scan_status(result.message.clone().into());
                    set_status(&win, StatusKind::Ok, &format!("Done: {}", result.message));
                    push_log(&win, &format!("Review & fix: {}", result.message));
                }
                Err(err) => {
                    *lock_state(&state.undo) = None;
                    let message = format!("Could not normalize encoding: {err}");
                    run_preflight_scan(&win, &state);
                    win.set_scan_status(message.clone().into());
                    set_status(&win, StatusKind::Failed, &format!("Failed: {message}"));
                    push_log(&win, &format!("Encoding normalization failed: {err}"));
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_undo_fixes(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let path = PathBuf::from(win.get_subtitle_path().trim());
            let snapshot = lock_state(&state.undo).take();
            let Some(snapshot) = snapshot.filter(|snapshot| snapshot.path == path) else {
                win.set_scan_status("Nothing to undo.".into());
                return;
            };
            match std::fs::write(&snapshot.path, &snapshot.bytes) {
                Ok(()) => {
                    run_preflight_scan(&win, &state);
                    let message = "Restored the original subtitle.";
                    show_scan_message(&win, message, message, false);
                    set_status(&win, StatusKind::Ok, &format!("Done: {message}"));
                    push_log(&win, "Review & fix: restored original subtitle bytes.");
                }
                Err(err) => {
                    *lock_state(&state.undo) = Some(snapshot);
                    let message = format!("Could not undo: {err}");
                    win.set_scan_status(message.clone().into());
                    set_status(&win, StatusKind::Failed, &format!("Failed: {message}"));
                }
            }
        });
    }

    // ---- Verify preview nudge ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_nudge_verify(move |delta| {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let output_str = win.get_last_output().trim().to_string();
            if output_str.is_empty() {
                return;
            }
            let target = PathBuf::from(&output_str);
            let reference = PathBuf::from(win.get_reference_path().trim());
            let (total_offset, prev_offset, base_output, base_bytes) = {
                let mut verify = lock_state(&state.verify);
                if verify.base_bytes.is_empty()
                    && let Ok(bytes) = std::fs::read(&target)
                {
                    verify.base_output = Some(target.clone());
                    verify.base_bytes = bytes;
                }
                let prev = verify.offset_ms;
                let base_output = verify.base_output.clone().unwrap_or_else(|| target.clone());
                let base_bytes = verify.base_bytes.clone();
                verify.offset_ms += (f64::from(delta) * 1000.0).round() as i64;
                (verify.offset_ms, prev, base_output, base_bytes)
            };
            let cfg = lock_state(&state.config).clone();
            let ext = base_output
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("srt")
                .to_string();
            let temp_in = std::env::temp_dir().join(format!(
                "subsync-nudge-base-{}-{total_offset}.{ext}",
                std::process::id()
            ));
            let temp_out = std::env::temp_dir().join(format!(
                "subsync-nudge-out-{}-{total_offset}.{ext}",
                std::process::id()
            ));
            win.set_is_running(true);
            set_status(&win, StatusKind::Info, "Adjusting saved subtitle timing...");
            let weak_final = weak.clone();
            let verify_on_err = Arc::clone(&state.verify);
            thread::spawn(move || {
                let outcome = (|| -> Result<(Option<FirstCue>, Option<PathBuf>), String> {
                    std::fs::write(&temp_in, &base_bytes).map_err(|err| err.to_string())?;
                    let opts = TextJobOptions::default();
                    let shift_res = shift_file(&cfg, &temp_in, total_offset, &temp_out, &opts);
                    let _ = std::fs::remove_file(&temp_in);
                    shift_res.map_err(|err| err.to_string())?;
                    let read_res = std::fs::read(&temp_out);
                    let _ = std::fs::remove_file(&temp_out);
                    let bytes = read_res.map_err(|err| err.to_string())?;
                    subsync_platform::atomic_write(&target, &bytes)
                        .map_err(|err| err.to_string())?;
                    let cue = load_first_cue(&target);
                    let frame = cue.as_ref().and_then(|cue| {
                        let frame_path = verify_frame_path();
                        extract_verify_frame(&reference, cue.start_ms, &frame_path)
                            .then_some(frame_path)
                    });
                    Ok((cue, frame))
                })();
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match outcome {
                        Ok((cue, frame)) => {
                            if let Some(cue) = cue {
                                win.set_preview_available(true);
                                win.set_preview_timing(cue.timing.into());
                                win.set_preview_text(cue.text.into());
                            }
                            if let Some(frame) = frame
                                && let Some(image) = load_verify_image(&frame)
                            {
                                win.set_preview_image(image);
                                win.set_preview_image_available(true);
                            }
                            let label = format_shift_human(total_offset);
                            let text = format!("Timing adjusted to {label}.");
                            win.set_verify_status(text.clone().into());
                            set_status(win, StatusKind::Ok, &format!("Done: {text}"));
                            push_log(win, &format!("Verify nudge: {text}"));
                        }
                        Err(err) => {
                            lock_state(&verify_on_err).offset_ms = prev_offset;
                            let text = format!("Failed: could not nudge timing: {err}");
                            win.set_verify_status(text.clone().into());
                            set_status(win, StatusKind::Failed, &text);
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }

    // ---- Drift fix after sync ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_fix_drift(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let preset = win.get_drift_preset().to_string();
            let Some(factor) = drift_preset_factor(&preset) else {
                win.set_drift_status("Choose a frame-rate conversion first.".into());
                return;
            };
            let input = PathBuf::from(win.get_last_output().trim());
            if input.as_os_str().is_empty() {
                win.set_drift_status("Sync a subtitle before fixing drift.".into());
                return;
            }
            let reference = PathBuf::from(win.get_reference_path().trim());
            let parent = input.parent().unwrap_or_else(|| Path::new("."));
            let stem = input
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("subtitle");
            let ext = input
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("srt");
            let output = pick_unique_path(&parent.join(format!("{stem}_retimed.{ext}")));
            let cfg = lock_state(&state.config).clone();
            win.set_is_running(true);
            set_status(&win, StatusKind::Info, "Fixing frame-rate drift...");
            let weak_final = weak.clone();
            let verify_shared = Arc::clone(&state.verify);
            let output_for_state = output.clone();
            thread::spawn(move || {
                let result = (|| -> Result<DriftResult, String> {
                    let job =
                        retime_file(&cfg, &input, factor, &output, &TextJobOptions::default())
                            .map_err(|err| err.to_string())?;
                    let base_bytes = std::fs::read(&job.output_path).unwrap_or_default();
                    let cue = load_first_cue(&job.output_path);
                    let frame = cue.as_ref().and_then(|cue| {
                        let frame_path = verify_frame_path();
                        extract_verify_frame(&reference, cue.start_ms, &frame_path)
                            .then_some(frame_path)
                    });
                    Ok(DriftResult {
                        output_path: job.output_path,
                        base_bytes,
                        cue,
                        frame,
                    })
                })();
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(DriftResult {
                            output_path,
                            base_bytes,
                            cue,
                            frame,
                        }) => {
                            *lock_state(&verify_shared) = VerifyState {
                                base_output: Some(output_for_state.clone()),
                                base_bytes,
                                offset_ms: 0,
                            };
                            win.set_last_output(output_path.display().to_string().into());
                            if let Some(cue) = cue {
                                win.set_preview_available(true);
                                win.set_preview_timing(cue.timing.into());
                                win.set_preview_text(cue.text.into());
                            }
                            if let Some(frame) = frame
                                && let Some(image) = load_verify_image(&frame)
                            {
                                win.set_preview_image(image);
                                win.set_preview_image_available(true);
                            } else {
                                win.set_preview_image_available(false);
                            }
                            let text =
                                format!("Timing corrected. Saved to {}", output_path.display());
                            win.set_drift_status(text.clone().into());
                            win.set_verify_status("".into());
                            set_status(win, StatusKind::Ok, &format!("Done: {text}"));
                            push_log(
                                win,
                                &format!(
                                    "Drift fix: {preset} (factor {factor:.4}) → {}",
                                    output_path.display()
                                ),
                            );
                        }
                        Err(err) => {
                            let text = format!("Failed: could not fix drift: {err}");
                            win.set_drift_status(text.clone().into());
                            set_status(win, StatusKind::Failed, &text);
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }

    // ---- Embedded subtitle extraction ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_probe_embedded(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let reference = PathBuf::from(win.get_reference_path().trim());
            if reference.as_os_str().is_empty() {
                win.set_embedded_summary("Choose a video first.".into());
                return;
            }
            if !is_video_reference(&reference) {
                win.set_embedded_summary(
                    "Embedded subtitle tracks are only found in video files.".into(),
                );
                return;
            }
            win.set_is_running(true);
            win.set_embedded_summary("Looking for embedded subtitles...".into());
            win.set_embedded_rows(ModelRc::new(VecModel::from(Vec::<EmbeddedRow>::new())));
            push_log(
                &win,
                &format!("Scanning for embedded subtitles: {}", reference.display()),
            );
            let weak_final = weak.clone();
            let state_probe = Arc::clone(&state);
            thread::spawn(move || {
                let outcome = match probe_subtitles(&reference) {
                    Ok(probe) => {
                        let streams = probe.streams;
                        let rows: Vec<EmbeddedRow> = streams
                            .iter()
                            .map(|stream| {
                                let lang = if stream.language.trim().is_empty() {
                                    "und"
                                } else {
                                    stream.language.trim()
                                };
                                let mut detail = stream.title.trim().to_string();
                                if detail.is_empty() {
                                    detail = format!(
                                        "Stream {} · {}",
                                        stream.stream_index, stream.codec_name
                                    );
                                } else {
                                    detail = format!(
                                        "{} · Stream {} · {}",
                                        detail, stream.stream_index, stream.codec_name
                                    );
                                }
                                if stream.is_default {
                                    detail.push_str(" · default");
                                }
                                if !stream.is_extractable() {
                                    detail.push_str(" · image-based, needs OCR");
                                }
                                EmbeddedRow {
                                    label: format!("Track {} · {lang}", stream.subtitle_order + 1)
                                        .into(),
                                    detail: detail.into(),
                                    extractable: stream.is_extractable(),
                                }
                            })
                            .collect();
                        let summary = if streams.is_empty() {
                            "No embedded subtitle tracks found in this video.".to_string()
                        } else {
                            format!(
                                "{} subtitle track(s) found. Extract a text track to use it.",
                                streams.len()
                            )
                        };
                        Ok((streams, rows, summary))
                    }
                    Err(err) => Err(err.to_string()),
                };
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match outcome {
                        Ok((streams, rows, summary)) => {
                            *lock_state(&state_probe.embedded) = streams;
                            win.set_embedded_rows(ModelRc::new(VecModel::from(rows)));
                            win.set_embedded_summary(summary.clone().into());
                            push_log(win, &summary);
                        }
                        Err(err) => {
                            let text = format!("Could not scan embedded subtitles: {err}");
                            win.set_embedded_summary(text.clone().into());
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let cancel_flag = Arc::clone(&cancel_flag);
        ui.on_extract_embedded(move |index, as_reference| {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let reference = PathBuf::from(win.get_reference_path().trim());
            let streams = lock_state(&state.embedded).clone();
            let Some(row_stream) = streams.get(index as usize) else {
                return;
            };
            let stream = match select_subtitle_stream(&streams, Some(row_stream.stream_index), None)
            {
                Ok(stream) => stream.clone(),
                Err(err) => {
                    win.set_embedded_summary(err.to_string().into());
                    return;
                }
            };
            let ext = stream.extension.as_deref().unwrap_or("srt");
            let parent = reference
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let stem = reference
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("subtitle");
            let raw_lang = stream.language.trim().to_ascii_lowercase();
            let tag = if raw_lang.is_empty() {
                format!("stream{}", stream.stream_index)
            } else {
                raw_lang
            };
            let output = pick_unique_path(&parent.join(format!("{stem}.{tag}.{ext}")));
            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_embedded_summary(
                format!(
                    "Extracting stream {} → {}",
                    stream.stream_index,
                    output.display()
                )
                .into(),
            );
            push_log(
                &win,
                &format!(
                    "Extracting embedded subtitle stream {} from {}",
                    stream.stream_index,
                    reference.display()
                ),
            );
            let cancel_worker = Arc::clone(&cancel_flag);
            let weak_final = weak.clone();
            let state_ui = Arc::clone(&state);
            thread::spawn(move || {
                let result = extract_subtitle_stream(
                    &reference,
                    stream.stream_index,
                    &stream.codec_name,
                    &output,
                    &cancel_worker,
                );
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(Some(output_path)) => {
                            if as_reference {
                                assign_manual_reference(win, &output_path);
                            } else {
                                assign_subtitle(win, &output_path, false);
                            }
                            refresh_file_names(win);
                            refresh_sync_flow(win);
                            run_preflight_scan(win, &state_ui);
                            remember_last_dir(&state_ui, &output_path);
                            let text = if as_reference {
                                format!(
                                    "Done: Extracted {} and used it as the reference.",
                                    output_path.display()
                                )
                            } else {
                                format!(
                                    "Done: Extracted {} and selected it as the subtitle to fix.",
                                    output_path.display()
                                )
                            };
                            win.set_embedded_summary(text.clone().into());
                            set_status(win, StatusKind::Ok, &text);
                            push_log(win, &text);
                        }
                        Ok(None) => {
                            let text = "Subtitle extraction was cancelled.".to_string();
                            win.set_embedded_summary(text.clone().into());
                            push_log(win, &text);
                        }
                        Err(err) => {
                            let text = format!("Could not extract subtitle: {err}");
                            win.set_embedded_summary(text.clone().into());
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }

    // ---- Cancel ----
    {
        let cancel = Arc::clone(&cancel_flag);
        ui.on_cancel_job(move || {
            cancel.store(true, Ordering::Relaxed);
        });
    }

    // ---- Single automatic sync ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let cancel_flag = Arc::clone(&cancel_flag);
        ui.on_start_sync(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let reference = PathBuf::from(win.get_reference_path().trim());
            let subtitle = PathBuf::from(win.get_subtitle_path().trim());
            if reference.as_os_str().is_empty() || subtitle.as_os_str().is_empty() {
                win.set_flow_state(FlowState::Error);
                win.set_error_message("Choose a video and a subtitle first.".into());
                return;
            }
            if is_image_subtitle_file(&subtitle) {
                win.set_flow_state(FlowState::Error);
                win.set_error_message(
                    format!(
                        "{}. Use a text subtitle instead.",
                        image_subtitle_message(&subtitle)
                    )
                    .into(),
                );
                return;
            }
            apply_ui_settings(&win, &state, false);
            let cfg = lock_state(&state.config).clone();
            let engine_override = engine_override_from_label(&win.get_engine_override());
            let opts = sync_job_options(&cfg, win.get_overwrite_input());
            let subtitle_reference = SubtitleFormat::from_path(&reference).is_some();

            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_flow_state(FlowState::Syncing);
            win.set_error_message("".into());
            win.set_progress(0.05);
            clear_preview(&win);
            set_status(&win, StatusKind::Info, "Preparing…");
            push_log(&win, &format!("Reference: {}", reference.display()));
            push_log(&win, &format!("Subtitle: {}", subtitle.display()));

            let cancel_worker = Arc::clone(&cancel_flag);
            let weak_events = weak.clone();
            let weak_final = weak.clone();
            let config_shared = Arc::clone(&state.config);
            let config_path_worker = state.config_path.clone();
            let verify_shared = Arc::clone(&state.verify);
            thread::spawn(move || {
                let (tx, rx) = mpsc::channel();
                let relay = thread::spawn(move || {
                    while let Ok(event) = rx.recv() {
                        on_ui(&weak_events, move |win| apply_single_progress(win, event));
                    }
                });
                let result = execute_sync(
                    &cfg,
                    &reference,
                    &subtitle,
                    engine_override,
                    &opts,
                    &cancel_worker,
                    Some(&tx),
                );
                drop(tx);
                let _ = relay.join();
                let mut preview: Option<(String, String, Option<PathBuf>)> = None;
                let mut base_bytes = Vec::new();
                if let Ok(job) = &result
                    && job.ok()
                {
                    base_bytes = std::fs::read(&job.output_path).unwrap_or_default();
                    if let Some(cue) = load_first_cue(&job.output_path) {
                        let frame_path = verify_frame_path();
                        let frame = extract_verify_frame(&reference, cue.start_ms, &frame_path);
                        preview = Some((cue.timing, cue.text, frame.then_some(frame_path)));
                    }
                }
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(job) => {
                            let ok = job.ok();
                            let outcome = job.outcome;
                            win.set_match_hint(
                                match_quality_hint(outcome.status, subtitle_reference).into(),
                            );
                            let text = outcome_status_text(outcome.status, &outcome.message);
                            set_status(win, outcome_kind(outcome.status), &text);
                            if ok {
                                win.set_progress(1.0);
                                let output_string = job.output_path.display().to_string();
                                *lock_state(&verify_shared) = VerifyState {
                                    base_output: Some(job.output_path.clone()),
                                    base_bytes,
                                    offset_ms: 0,
                                };
                                let rows = remember_recent_shared(
                                    &config_shared,
                                    config_path_worker.as_deref(),
                                    &reference,
                                    &subtitle,
                                );
                                win.set_recent_rows(ModelRc::new(VecModel::from(rows)));
                                if let Some((timing, preview_text, frame)) = preview {
                                    win.set_preview_available(true);
                                    win.set_preview_timing(timing.into());
                                    win.set_preview_text(preview_text.into());
                                    if let Some(frame) = frame
                                        && let Some(image) = load_verify_image(&frame)
                                    {
                                        win.set_preview_image(image);
                                        win.set_preview_image_available(true);
                                    } else {
                                        win.set_preview_image_available(false);
                                    }
                                } else {
                                    win.set_preview_available(false);
                                    win.set_preview_timing("".into());
                                    win.set_preview_text("".into());
                                    win.set_preview_image_available(false);
                                }
                                win.set_last_output(output_string.into());
                                win.set_error_message("".into());
                                win.set_flow_state(FlowState::Done);
                            } else {
                                win.set_error_message(
                                    format!(
                                        "Could not fix this subtitle: {}. Choose Fix subtitles to try again, or choose another file.",
                                        outcome.message
                                    )
                                    .into(),
                                );
                                win.set_flow_state(FlowState::Error);
                            }
                            push_log(win, &text);
                        }
                        Err(err) => {
                            let friendly = friendly_sync_error(&err);
                            if matches!(err, JobError::Cancelled) {
                                win.set_status_kind(StatusKind::Cancelled);
                                win.set_status_text("Cancelled.".into());
                                push_log(win, "Cancelled.");
                            } else {
                                let text = format!("Failed: {err}");
                                set_status(win, StatusKind::Failed, &text);
                                push_log(win, &text);
                            }
                            win.set_error_message(friendly.into());
                            win.set_flow_state(FlowState::Error);
                        }
                    }
                });
            });
        });
    }

    // ---- Manual shift ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_nudge_shift(move |delta| {
            if let Some(win) = weak.upgrade() {
                let current = win
                    .get_shift_seconds()
                    .trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .unwrap_or(0.0);
                let updated = format_shift_seconds_value(current + f64::from(delta));
                win.set_shift_seconds(updated.into());
                refresh_preview(&win, &state);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let cancel_flag = Arc::clone(&cancel_flag);
        ui.on_start_shift(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let subtitle = PathBuf::from(win.get_shift_subtitle_path().trim());
            if subtitle.as_os_str().is_empty() {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: Choose a subtitle to shift.",
                );
                return;
            }
            let offset_ms = match parse_shift_seconds(&win.get_shift_seconds()) {
                Ok(offset_ms) => offset_ms,
                Err(message) => {
                    set_status(&win, StatusKind::Failed, &format!("Failed: {message}"));
                    return;
                }
            };
            let shift_label = format_shift_human(offset_ms);
            apply_ui_settings(&win, &state, false);
            let cfg = lock_state(&state.config).clone();
            let output =
                manual_shift_output_path(&cfg, &subtitle, offset_ms, cfg.add_ms_prefix, None, None);

            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_progress(0.5);
            set_status(
                &win,
                StatusKind::Info,
                &format!("Shifting by {shift_label}..."),
            );

            let weak_final = weak.clone();
            thread::spawn(move || {
                let opts = TextJobOptions::default();
                let result = shift_file(&cfg, &subtitle, offset_ms, &output, &opts);
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(res) => {
                            win.set_progress(1.0);
                            let text = format!(
                                "Done: Shifted by {shift_label} -> {}",
                                res.output_path.display()
                            );
                            set_status(win, StatusKind::Ok, &text);
                            win.set_last_output(res.output_path.display().to_string().into());
                            push_log(win, &text);
                        }
                        Err(err) => {
                            let text = format!("Failed: {err}");
                            set_status(win, StatusKind::Failed, &text);
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }

    // ---- Convert to SRT ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let cancel_flag = Arc::clone(&cancel_flag);
        ui.on_start_convert(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let subtitle = PathBuf::from(win.get_convert_subtitle_path().trim());
            if subtitle.as_os_str().is_empty() {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: Choose a subtitle to convert.",
                );
                return;
            }
            if subtitle
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("srt"))
            {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: This file is already an SRT subtitle; choose another format.",
                );
                return;
            }
            apply_ui_settings(&win, &state, false);
            let cfg = lock_state(&state.config).clone();
            let parent = subtitle.parent().unwrap_or_else(|| Path::new("."));
            let stem = subtitle
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("subtitle");
            let output = parent.join(format!("{stem}.srt"));

            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_progress(0.5);
            set_status(&win, StatusKind::Info, "Converting to SRT...");

            let weak_final = weak.clone();
            thread::spawn(move || {
                let opts = TextJobOptions::default();
                let result = convert_file(&cfg, &subtitle, &output, &opts);
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(res) => {
                            win.set_progress(1.0);
                            let text = format!("Done: Converted -> {}", res.output_path.display());
                            set_status(win, StatusKind::Ok, &text);
                            win.set_last_output(res.output_path.display().to_string().into());
                            push_log(win, &text);
                        }
                        Err(err) => {
                            let text = format!("Failed: {err}");
                            set_status(win, StatusKind::Failed, &text);
                            push_log(win, &text);
                        }
                    }
                });
            });
        });
    }

    // ---- Batch: load pairs ----
    {
        let weak = ui.as_weak();
        let batch_pairs = Rc::clone(&batch_pairs);
        ui.on_batch_load(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let folder = win.get_batch_folder().trim().to_string();
            let video_dir = win.get_batch_video_dir().trim().to_string();
            let subtitle_dir = win.get_batch_subtitle_dir().trim().to_string();
            let recursive = win.get_batch_recursive();
            let result = if !folder.is_empty() {
                pair_folder(Path::new(&folder), recursive).map_err(|err| err.to_string())
            } else if !video_dir.is_empty() && !subtitle_dir.is_empty() {
                pair_folders(Path::new(&video_dir), Path::new(&subtitle_dir), recursive)
                    .map_err(|err| err.to_string())
            } else {
                Err("Choose a folder or both a video folder and a subtitle folder.".to_string())
            };
            match result {
                Ok(pairs) => {
                    let rows: Vec<BatchRow> = pairs
                        .iter()
                        .map(|(reference, subtitle)| BatchRow {
                            reference: display_name(reference),
                            subtitle: display_name(subtitle),
                            status: "Pending".into(),
                            detail: SharedString::new(),
                            kind: 0,
                        })
                        .collect();
                    let summary = if pairs.is_empty() {
                        "No matching video and subtitle pairs found.".to_string()
                    } else {
                        format!("{} pair(s) loaded.", pairs.len())
                    };
                    win.set_batch_rows(ModelRc::new(VecModel::from(rows)));
                    win.set_batch_summary(summary.into());
                    *batch_pairs.borrow_mut() = pairs;
                    set_status(
                        &win,
                        StatusKind::Info,
                        "Pairs loaded. Choose Start batch to synchronize them.",
                    );
                }
                Err(err) => {
                    batch_pairs.borrow_mut().clear();
                    win.set_batch_rows(ModelRc::new(VecModel::from(Vec::<BatchRow>::new())));
                    win.set_batch_summary("No pairs loaded.".into());
                    set_status(&win, StatusKind::Failed, &format!("Failed: {err}"));
                }
            }
        });
    }

    // ---- Batch: start ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        let cancel_flag = Arc::clone(&cancel_flag);
        let batch_pairs = Rc::clone(&batch_pairs);
        ui.on_batch_start(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let pairs = batch_pairs.borrow().clone();
            if pairs.is_empty() {
                set_status(
                    &win,
                    StatusKind::Failed,
                    "Failed: Load pairs before starting a batch.",
                );
                return;
            }
            apply_ui_settings(&win, &state, false);
            let cfg = lock_state(&state.config).clone();
            let config_path = state.config_path.clone();
            let engine_override = engine_override_from_label(&win.get_engine_override());
            let batch_repair = win.get_batch_repair();
            let batch_strip_hi = win.get_batch_strip_hi();
            let output_dir = {
                let raw = win.get_batch_output_dir().trim().to_string();
                if raw.is_empty() {
                    None
                } else {
                    Some(PathBuf::from(raw))
                }
            };
            let total = pairs.len();

            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_progress(0.0);
            set_status(
                &win,
                StatusKind::Info,
                &format!("Running batch ({total} pair(s))..."),
            );
            push_log(&win, &format!("Starting batch: {total} pair(s)"));

            let cancel_worker = Arc::clone(&cancel_flag);
            let weak_final = weak.clone();
            thread::spawn(move || {
                let (tx, rx) = mpsc::channel();
                let current_index = Arc::new(AtomicUsize::new(0));
                let relay_index = Arc::clone(&current_index);
                let weak_events = weak_final.clone();
                let relay = thread::spawn(move || {
                    while let Ok(event) = rx.recv() {
                        match event {
                            ProgressEvent::Log { line } => {
                                on_ui(&weak_events, move |win| push_log(win, &line));
                            }
                            ProgressEvent::Percent { percent, stage } => {
                                let index = relay_index.load(Ordering::Relaxed);
                                on_ui(&weak_events, move |win| {
                                    let overall = (index as f32
                                        + f32::from(percent) / 100.0)
                                        / total as f32;
                                    win.set_progress(overall.clamp(0.0, 1.0));
                                    win.set_status_kind(StatusKind::Info);
                                    win.set_status_text(stage.into());
                                });
                            }
                            _ => {}
                        }
                    }
                });

                let store_path = dedup_store_path(config_path.as_deref());
                let mut store = match DedupStore::open(store_path) {
                    Ok(store) => store,
                    Err(err) => {
                        drop(tx);
                        let _ = relay.join();
                        let text = format!("Failed: could not open processed history: {err}");
                        on_ui(&weak_final, move |win| {
                            win.set_is_running(false);
                            set_status(win, StatusKind::Failed, &text);
                            push_log(win, &text);
                        });
                        return;
                    }
                };

                let skip = cfg.skip_processed_duplicates;
                let mark = skip;
                let mut ok_count = 0usize;
                let mut failed_count = 0usize;
                let mut skipped_count = 0usize;
                let mut review_count = 0usize;
                let mut cancelled = false;

                for (idx, (reference_str, subtitle_str)) in pairs.iter().enumerate() {
                    if cancel_worker.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                    current_index.store(idx, Ordering::Relaxed);
                    update_batch_row(&weak_final, idx, "Running", "", 1);

                    let reference = PathBuf::from(reference_str);
                    let subtitle = PathBuf::from(subtitle_str);
                    let reference_is_media = !is_subtitle_file(reference_str);
                    let mut fingerprint: Option<PartialFileHash> = None;
                    if (skip || mark) && reference_is_media {
                        match compute_partial_hash(&reference) {
                            Ok(hash) => fingerprint = Some(hash),
                            Err(err) => {
                                let line = format!(
                                    "warning: could not hash {}: {err}",
                                    reference.display()
                                );
                                on_ui(&weak_final, move |win| push_log(win, &line));
                            }
                        }
                    }

                    if skip && reference_is_media
                        && let Some(hash) = fingerprint.as_ref()
                            && store.contains(hash) {
                                skipped_count += 1;
                                update_batch_row(
                                    &weak_final,
                                    idx,
                                    "Skipped",
                                    "Already processed",
                                    5,
                                );
                                let line = format!(
                                    "Skipped (already processed): {}",
                                    reference.display()
                                );
                                on_ui(&weak_final, move |win| push_log(win, &line));
                                let summary = format!(
                                    "{} / {total} processed — {ok_count} done, {review_count} needs review, {failed_count} failed, {skipped_count} skipped",
                                    idx + 1
                                );
                                on_ui(&weak_final, move |win| {
                                    win.set_batch_summary(summary.into());
                                });
                                continue;
                            }

                    let opts = SyncJobOptions {
                        output_dir: output_dir.clone(),
                        ..Default::default()
                    };
                    let result = execute_sync(
                        &cfg,
                        &reference,
                        &subtitle,
                        engine_override,
                        &opts,
                        &cancel_worker,
                        Some(&tx),
                    );
                    let mut stop_batch = false;
                    match result {
                        Ok(job) => {
                            let outcome = &job.outcome;
                            let mut repair_note = String::new();
                            if job.ok() {
                                let (note, warning) =
                                    post_sync_repair(&job.output_path, batch_repair, batch_strip_hi);
                                repair_note = note;
                                if let Some(warning) = warning {
                                    on_ui(&weak_final, move |win| push_log(win, &warning));
                                }
                            }
                            match outcome.status {
                                SyncStatus::Success => {
                                    ok_count += 1;
                                    if mark && reference_is_media {
                                        mark_reference(
                                            &mut store,
                                            fingerprint.as_ref(),
                                            reference_str,
                                            &reference,
                                            &weak_final,
                                        );
                                    }
                                    update_batch_row(
                                        &weak_final,
                                        idx,
                                        "Done",
                                        &format!("{}{repair_note}", outcome.message),
                                        2,
                                    );
                                    let line = format!(
                                        "[{}/{total}] synced -> {}{repair_note}",
                                        idx + 1,
                                        outcome.output_path.as_deref().unwrap_or("<none>")
                                    );
                                    on_ui(&weak_final, move |win| push_log(win, &line));
                                }
                                SyncStatus::NeedsReview => {
                                    ok_count += 1;
                                    review_count += 1;
                                    if mark && reference_is_media {
                                        mark_reference(
                                            &mut store,
                                            fingerprint.as_ref(),
                                            reference_str,
                                            &reference,
                                            &weak_final,
                                        );
                                    }
                                    update_batch_row(
                                        &weak_final,
                                        idx,
                                        "Needs Review",
                                        &format!("{}{repair_note}", outcome.message),
                                        3,
                                    );
                                    let line = format!(
                                        "[{}/{total}] needs review -> {}{repair_note}",
                                        idx + 1,
                                        outcome.output_path.as_deref().unwrap_or("<none>")
                                    );
                                    on_ui(&weak_final, move |win| push_log(win, &line));
                                }
                                SyncStatus::Cancelled => {
                                    cancelled = true;
                                    update_batch_row(
                                        &weak_final,
                                        idx,
                                        "Cancelled",
                                        &outcome.message,
                                        5,
                                    );
                                    stop_batch = true;
                                }
                                SyncStatus::Failed => {
                                    failed_count += 1;
                                    update_batch_row(
                                        &weak_final,
                                        idx,
                                        "Failed",
                                        &outcome.message,
                                        4,
                                    );
                                    let line = format!(
                                        "[{}/{total}] failed: {}",
                                        idx + 1,
                                        outcome.message
                                    );
                                    on_ui(&weak_final, move |win| push_log(win, &line));
                                }
                            }
                        }
                        Err(err) => {
                            if matches!(err, JobError::Cancelled) {
                                cancelled = true;
                                update_batch_row(&weak_final, idx, "Cancelled", "", 5);
                                stop_batch = true;
                            } else {
                                failed_count += 1;
                                let detail = err.to_string();
                                update_batch_row(&weak_final, idx, "Failed", &detail, 4);
                                let line =
                                    format!("[{}/{total}] failed: {detail}", idx + 1);
                                on_ui(&weak_final, move |win| push_log(win, &line));
                            }
                        }
                    }
                    if stop_batch {
                        break;
                    }
                    let summary = format!(
                        "{} / {total} processed — {ok_count} done, {review_count} needs review, {failed_count} failed, {skipped_count} skipped",
                        idx + 1
                    );
                    on_ui(&weak_final, move |win| {
                        win.set_batch_summary(summary.into());
                    });
                }

                drop(tx);
                let _ = relay.join();
                let store_len = store.len();
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    win.set_processed_count(store_len.to_string().into());
                    if cancelled {
                        set_status(win, StatusKind::Cancelled, "Cancelled.");
                        push_log(win, "Cancelled.");
                        win.set_batch_summary(
                            format!(
                                "Cancelled — {ok_count} done, {review_count} needs review, {failed_count} failed, {skipped_count} skipped"
                            )
                            .into(),
                        );
                    } else {
                        win.set_progress(1.0);
                        let kind = if failed_count > 0 {
                            StatusKind::Failed
                        } else if review_count > 0 {
                            StatusKind::NeedsReview
                        } else {
                            StatusKind::Ok
                        };
                        let prefix = match kind {
                            StatusKind::Failed => "Failed:",
                            StatusKind::NeedsReview => "Needs Review:",
                            _ => "Done:",
                        };
                        let text = format!(
                            "{prefix} Batch complete — {ok_count} done, {review_count} needs review, {failed_count} failed, {skipped_count} skipped"
                        );
                        set_status(win, kind, &text);
                        push_log(win, &text);
                        win.set_batch_summary(
                            format!(
                                "{ok_count} / {total} processed — {review_count} needs review, {failed_count} failed, {skipped_count} skipped"
                            )
                            .into(),
                        );
                    }
                });
            });
        });
    }

    // ---- Batch: clear processed history ----
    {
        let weak = ui.as_weak();
        let state = Arc::clone(&state);
        ui.on_clear_processed(move || {
            let Some(win) = weak.upgrade() else { return };
            if win.get_is_running() {
                return;
            }
            let answer = rfd::MessageDialog::new()
                .set_title("Clear processed history")
                .set_description(
                    "Remove all recorded processed videos? Batch mode will treat them as new again.",
                )
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if !matches!(answer, rfd::MessageDialogResult::Yes) {
                return;
            }
            let path = dedup_store_path(state.config_path.as_deref());
            let result = DedupStore::open(path).and_then(|mut store| store.clear().map(|_| ()));
            match result {
                Ok(()) => {
                    win.set_processed_count("0".into());
                    set_status(&win, StatusKind::Ok, "Done: Cleared processed history.");
                    push_log(&win, "Cleared processed history.");
                }
                Err(err) => {
                    let text = format!("Failed: could not clear processed history: {err}");
                    set_status(&win, StatusKind::Failed, &text);
                    push_log(&win, &text);
                }
            }
        });
    }

    // ---- Session log ----
    {
        let weak = ui.as_weak();
        ui.on_clear_log(move || {
            if let Some(win) = weak.upgrade() {
                win.set_log_text("".into());
                set_status(&win, StatusKind::Info, "Log cleared for this session.");
            }
        });
    }

    // Startup update notification; installation remains an explicit user action.
    if initial_config.check_updates_startup {
        let weak = ui.as_weak();
        let current = VERSION.to_string();
        thread::spawn(move || {
            if let Ok(release) = updates::fetch_latest_release()
                && updates::is_newer(&release.tag, &current)
            {
                let tag = release.tag.clone();
                let status_line =
                    format!("Update available: {tag}. Open About to download and install it.");
                let notes = updates::release_notes(&release);
                let interactive = updates::current_install_kind()
                    != updates::InstallKind::Installed
                    || !updates::is_current_install_writable();
                on_ui(&weak, move |win| {
                    let update_line = format!(
                        "SubSync {tag} is available. Click Download update to prepare it safely."
                    );
                    win.set_update_state(UpdateState::Available);
                    win.set_update_available_version(tag.clone().into());
                    win.set_update_interactive(interactive);
                    win.set_update_status(update_line.into());
                    win.set_update_notes(notes.summary.into());
                    win.set_update_technical_notes(notes.technical.into());
                    if !win.get_is_running() {
                        win.set_status_kind(StatusKind::Info);
                        win.set_status_text(status_line.into());
                        push_log(win, &format!("Update available: {tag}"));
                    }
                });
            }
        });
    }

    let _ = &cancel_flag;
    ui.run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_seconds_parser_accepts_fractional_and_rejects_bad_input() {
        assert_eq!(parse_shift_seconds("1.5"), Ok(1500));
        assert_eq!(parse_shift_seconds("-0.25"), Ok(-250));
        assert_eq!(parse_shift_seconds(" 0.125 "), Ok(125));
        assert_eq!(parse_shift_seconds("1,5"), Ok(1500));
        assert_eq!(parse_shift_seconds("0"), Ok(0));
        assert!(parse_shift_seconds("").is_err());
        assert!(parse_shift_seconds("abc").is_err());
        assert!(parse_shift_seconds("NaN").is_err());
        assert!(parse_shift_seconds("inf").is_err());
        assert!(parse_shift_seconds("999999999999").is_err());
    }

    #[test]
    fn shift_nudge_formatting_is_clean() {
        assert_eq!(format_shift_seconds_value(0.5), "0.5");
        assert_eq!(format_shift_seconds_value(-0.5), "-0.5");
        assert_eq!(format_shift_seconds_value(0.1 + 0.2), "0.3");
        assert_eq!(format_shift_seconds_value(0.0), "0");
        assert_eq!(format_shift_seconds_value(-0.0001), "0");
        assert_eq!(format_shift_human(1500), "+1.5 s (+1500 ms)");
        assert_eq!(format_shift_human(-250), "-0.25 s (-250 ms)");
        assert_eq!(format_shift_human(2000), "+2 s");
        assert_eq!(format_shift_human(0), "0 s");
    }

    #[test]
    fn sync_output_hint_describes_saved_settings() {
        let cfg = AppConfig::default();
        let hint = sync_output_hint(&cfg);
        assert!(hint.contains("ffsubsync"));
        assert!(hint.contains("UTF-8 with BOM"));
        assert!(!hint.contains('|'));

        let cfg = AppConfig {
            sync_tool: "auto".into(),
            output_encoding: subsync_core::OutputEncoding::Utf8,
            ..Default::default()
        };
        let hint = sync_output_hint(&cfg);
        assert!(hint.contains("automatic engine"));
        assert!(hint.contains("UTF-8"));
    }

    #[test]
    fn safe_sync_options_never_overwrite_by_default() {
        let cfg = AppConfig::default();
        let safe = sync_job_options(&cfg, false);
        assert_eq!(safe.save_mode, Some(SaveMode::SameFolder));
        assert_eq!(safe.suffix.as_deref(), Some(".synced"));
        assert_eq!(safe.add_tool_prefix, Some(false));
        assert!(safe.explicit_output.is_none());

        let overwrite = sync_job_options(&cfg, true);
        assert_eq!(overwrite.save_mode, Some(SaveMode::OverwriteInput));
        assert_eq!(overwrite.suffix.as_deref(), Some(""));
        assert_eq!(overwrite.add_tool_prefix, Some(false));

        let remembered = AppConfig {
            save_mode: SaveMode::DestinationFolder,
            destination_folder: Some("D:\\Subtitles".into()),
            ..Default::default()
        };
        let destination = sync_job_options(&remembered, false);
        assert_eq!(destination.save_mode, Some(SaveMode::DestinationFolder));
        assert_eq!(
            destination.destination_folder.as_deref(),
            Some("D:\\Subtitles")
        );
        assert_eq!(destination.suffix.as_deref(), Some(".synced"));

        let blank = AppConfig {
            save_mode: SaveMode::DestinationFolder,
            destination_folder: Some("   ".into()),
            ..Default::default()
        };
        assert_eq!(
            sync_job_options(&blank, false).save_mode,
            Some(SaveMode::SameFolder)
        );
    }

    #[test]
    fn default_sync_creates_synced_copy_and_keeps_input_byte_identical() {
        let dir =
            std::env::temp_dir().join(format!("subsync-desktop-safe-sync-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let reference = dir.join("episode.srt");
        let subtitle = dir.join("episode.bad.srt");
        let reference_text = "1\n00:00:02,000 --> 00:00:03,000\nref one\n\n2\n00:00:05,000 --> 00:00:06,000\nref two\n";
        let subtitle_text = "1\n00:00:01,000 --> 00:00:02,000\nsub one\n\n2\n00:00:04,000 --> 00:00:05,000\nsub two\n";
        std::fs::write(&reference, reference_text).unwrap();
        std::fs::write(&subtitle, subtitle_text).unwrap();
        let before = std::fs::read(&subtitle).unwrap();

        let cfg = AppConfig {
            sync_tool: "ffsubsync".into(),
            ..Default::default()
        };
        let cancel = AtomicBool::new(false);
        let result = execute_sync(
            &cfg,
            &reference,
            &subtitle,
            None,
            &sync_job_options(&AppConfig::default(), false),
            &cancel,
            None,
        );

        // The input subtitle must stay byte-identical no matter what the engine does.
        assert_eq!(std::fs::read(&subtitle).unwrap(), before);

        if let Ok(job) = result {
            assert_eq!(job.output_path, dir.join("episode.bad.synced.srt"));
            assert!(job.output_path.exists());
            assert_ne!(job.output_path, subtitle);
            assert_eq!(std::fs::read(&subtitle).unwrap(), before);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recognizes_sup_as_subtitle_extension() {
        assert!(is_subtitle_extension(Path::new("movie.sup")));
        assert!(is_subtitle_extension(Path::new("movie.IDX")));
        assert!(is_subtitle_extension(Path::new("movie.srt")));
        assert!(!is_subtitle_extension(Path::new("movie.mkv")));
    }

    #[test]
    fn drift_presets_cover_common_fps_pairs() {
        let f_23976_to_25 = drift_preset_factor("23.976 → 25 fps").unwrap();
        assert!((f_23976_to_25 - 23.976 / 25.0).abs() < 1e-6);
        let f_23976_to_24 = drift_preset_factor("23.976 → 24 fps").unwrap();
        assert!((f_23976_to_24 - 23.976 / 24.0).abs() < 1e-6);
        let friendly = drift_preset_factor("Film speed (23.976 → 25 fps)").unwrap();
        assert!((friendly - f_23976_to_25).abs() < 1e-9);
        assert!(drift_preset_factor("24 → 23.976 fps").is_some());
        assert!(drift_preset_factor("unknown").is_none());
    }

    #[test]
    fn match_quality_hint_only_appears_for_needs_review() {
        assert_eq!(
            match_quality_hint(SyncStatus::NeedsReview, false),
            "Low audio match—try a different track."
        );
        assert_eq!(
            match_quality_hint(SyncStatus::NeedsReview, true),
            "Low subtitle match—try a different reference file."
        );
        assert_eq!(match_quality_hint(SyncStatus::Success, false), "");
        assert_eq!(match_quality_hint(SyncStatus::Failed, false), "");
    }

    #[test]
    fn plain_scan_summary_uses_everyday_language() {
        let report = RepairReport {
            overlaps_fixed: 3,
            durations_extended: 2,
            hi_annotations_removed: 1,
            ..Default::default()
        };
        let parts = plain_issue_summary(&report);
        assert_eq!(
            join_plain(&parts),
            "3 overlapping lines, 2 very short lines, and 1 accessibility tag"
        );
        assert!(!join_plain(&parts).contains("cue"));
        assert!(!join_plain(&parts).contains("hearing-impaired"));
    }

    #[test]
    fn valid_recent_items_skips_incomplete_entries() {
        let cfg = AppConfig {
            recent_files: vec![
                RecentItem {
                    reference: String::new(),
                    subtitle: "bad.srt".into(),
                },
                RecentItem {
                    reference: "movie.mkv".into(),
                    subtitle: "movie.srt".into(),
                },
            ],
            ..Default::default()
        };
        let valid = valid_recent_items(&cfg);
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].subtitle, "movie.srt");
        assert_eq!(recent_rows_from(&cfg).len(), 1);
    }

    #[test]
    fn post_sync_repair_supports_strip_hi_without_full_repair() {
        let dir =
            std::env::temp_dir().join(format!("subsync-desktop-strip-hi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.srt");
        std::fs::write(&path, "1\n00:00:01,000 --> 00:00:01,200\n[music] Hello\n").unwrap();

        let (note, warning) = post_sync_repair(&path, false, true);
        assert!(warning.is_none());
        assert!(note.contains("1 HI tags"));
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(!content.contains("[music]"));
        assert!(content.contains("Hello"));
        // Short duration was left alone since full repair was disabled.
        assert!(content.contains("00:00:01,000 --> 00:00:01,200"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_brand_window_icon_with_transparent_corners_and_opaque_mark() {
        let rgba = render_brand_icon_rgba(32);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        // Top-left corner outside rx=14 rounded rect must be transparent.
        assert_eq!(rgba[3], 0);
        // Center area must be fully opaque and valid for winit Icon::from_rgba.
        let center_alpha = rgba[(16 * 32 + 16) * 4 + 3];
        assert_eq!(center_alpha, 255);
        assert!(winit::window::Icon::from_rgba(rgba, 32, 32).is_ok());
    }
}
