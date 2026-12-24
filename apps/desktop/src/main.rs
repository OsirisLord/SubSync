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
use std::sync::{Arc, mpsc};
use std::thread;
use subsync_config::{AppConfig, DedupStore};
use subsync_core::{
    EngineId, PartialFileHash, ProgressEvent, SaveMode, SubtitleFormat, SyncStatus,
    compute_partial_hash, is_subtitle_file, pair_folder, pair_folders,
};
use subsync_jobs::{
    JobError, SyncJobOptions, TextJobOptions, convert_file, execute_sync, manual_shift_output_path,
    shift_file,
};
use subsync_subtitle::convert::parse_cues;
use subsync_subtitle::encoding::decode_bytes;
use subsync_subtitle::shift::format_hms_ms;
use ui::{BatchRow, FlowState, MainWindow, StatusKind};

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
    "srt", "vtt", "ass", "ssa", "sub", "ttml", "dfxp", "sbv", "smi", "itt", "stl", "idx",
];
const PRIMARY_FILTERS: &[&str] = &[
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "srt", "ass", "vtt", "sub", "ssa",
    "ttml", "dfxp", "sbv", "smi", "itt", "stl", "idx",
];
/// Sidecar subtitle files auto-detected for a video with the same base name.
const SIDECAR_SUBTITLE_EXTS: [&str; 3] = ["srt", "ass", "vtt"];
/// Media files auto-detected when a subtitle is dropped on its own.
const SIDECAR_MEDIA_EXTS: [&str; 21] = [
    "mkv", "mp4", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "ts", "m2ts", "ogv",
    "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma",
];

/// UI-thread state shared by the Slint callbacks.
struct UiState {
    config: RefCell<AppConfig>,
    config_path: Option<PathBuf>,
}

impl UiState {
    fn save_if_enabled(&self) {
        if let Some(path) = self.config_path.as_deref()
            && let Err(err) = self.config.borrow().save_to(path)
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
    let mut cfg = state.config.borrow_mut();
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
fn sync_job_options(overwrite_input: bool) -> SyncJobOptions {
    if overwrite_input {
        SyncJobOptions {
            save_mode: Some(SaveMode::OverwriteInput),
            suffix: Some(String::new()),
            add_tool_prefix: Some(false),
            ..Default::default()
        }
    } else {
        SyncJobOptions {
            save_mode: Some(SaveMode::SameFolder),
            suffix: Some(SAFE_SYNC_SUFFIX.to_string()),
            add_tool_prefix: Some(false),
            ..Default::default()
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
    let cfg = state.config.borrow().clone();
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
    let cfg = state.config.borrow();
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
        let mut cfg = state.config.borrow_mut();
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

/// Read the first cue of a saved subtitle for the done-state preview.
fn load_subtitle_preview(path: &Path) -> Option<(String, String)> {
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
    Some((timing, preview))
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
    remember_last_dir(state, path);
    let ready =
        !win.get_reference_path().trim().is_empty() && !win.get_subtitle_path().trim().is_empty();
    if ready {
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
fn register_file_drop(ui: &MainWindow, state: &Rc<UiState>) {
    let weak = ui.as_weak();
    let state = Rc::clone(state);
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
            win.set_progress(0.45);
            win.set_status_text("Matching subtitle timing...".into());
        }
        "done" => {
            set_files(win, &reference, &subtitle, true);
            win.set_progress(1.0);
            win.set_last_output(synced.display().to_string().into());
            win.set_preview_available(true);
            win.set_preview_timing("00:00:02,500 → 00:00:05,120".into());
            win.set_preview_text("This is the first synced line.".into());
            win.set_flow_state(FlowState::Done);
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

fn main() -> Result<(), slint::PlatformError> {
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

    let ui = MainWindow::new()?;
    ui.set_version_text(VERSION.into());
    ui.set_repo_url(REPO_URL.into());
    load_form(&ui, &initial_config);
    let initial_processed =
        DedupStore::open(dedup_store_path(config_path.as_deref())).map_or(0, |store| store.len());
    ui.set_processed_count(initial_processed.to_string().into());

    let state = Rc::new(UiState {
        config: RefCell::new(initial_config.clone()),
        config_path,
    });
    refresh_preview(&ui, &state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
                remember_last_dir(&state, &path);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Reference selected. Choose Fix subtitles when ready.",
                );
            }
        });
    }
    {
        // Sidecar chip "Change" and Advanced subtitle picker.
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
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
                remember_last_dir(&state, &path);
                set_status(
                    &win,
                    StatusKind::Info,
                    "Subtitle selected. Choose Fix subtitles when ready.",
                );
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
        ui.on_settings_changed(move || {
            if let Some(win) = weak.upgrade() {
                apply_ui_settings(&win, &state, false);
                refresh_preview(&win, &state);
            }
        });
    }
    {
        let weak = ui.as_weak();
        let state = Rc::clone(&state);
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
        ui.on_check_updates(move || {
            let Some(win) = weak.upgrade() else { return };
            win.set_update_status("Checking for updates...".into());
            let weak = weak.clone();
            let current = VERSION.to_string();
            thread::spawn(move || {
                let message = match updates::fetch_latest_release() {
                    Ok(release) if updates::is_newer(&release.tag, &current) => format!(
                        "Update available: {}. Open About and choose Install update to verify and install it.",
                        release.tag
                    ),
                    Ok(_) => format!("You are up to date ({current})."),
                    Err(err) => format!("Could not check for updates: {err}"),
                };
                on_ui(&weak, move |win| win.set_update_status(message.into()));
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_install_update(move || {
            let Some(win) = weak.upgrade() else { return };
            match updates::launch_updater(VERSION) {
                Ok(()) => {
                    set_status(
                        &win,
                        StatusKind::Info,
                        "Starting the verified installer. SubSync will restart after installation...",
                    );
                    push_log(
                        &win,
                        "The updater will download and verify the installer before replacing the application.",
                    );
                    std::process::exit(0);
                }
                Err(err) => {
                    let text = format!("Could not start update: {err}");
                    win.set_update_status(text.clone().into());
                    push_log(&win, &text);
                }
            }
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
        let state = Rc::clone(&state);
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
            apply_ui_settings(&win, &state, false);
            let cfg = state.config.borrow().clone();
            let engine_override = engine_override_from_label(&win.get_engine_override());
            let opts = sync_job_options(win.get_overwrite_input());

            cancel_flag.store(false, Ordering::Relaxed);
            win.set_is_running(true);
            win.set_flow_state(FlowState::Syncing);
            win.set_error_message("".into());
            win.set_progress(0.05);
            clear_preview(&win);
            set_status(&win, StatusKind::Info, "Preparing synchronization...");
            push_log(&win, &format!("Reference: {}", reference.display()));
            push_log(&win, &format!("Subtitle: {}", subtitle.display()));

            let cancel_worker = Arc::clone(&cancel_flag);
            let weak_events = weak.clone();
            let weak_final = weak.clone();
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
                on_ui(&weak_final, move |win| {
                    win.set_is_running(false);
                    match result {
                        Ok(job) => {
                            let ok = job.ok();
                            let outcome = job.outcome;
                            let text = outcome_status_text(outcome.status, &outcome.message);
                            set_status(win, outcome_kind(outcome.status), &text);
                            if ok {
                                win.set_progress(1.0);
                                win.set_last_output(
                                    job.output_path.display().to_string().into(),
                                );
                                if let Some((timing, preview)) =
                                    load_subtitle_preview(&job.output_path)
                                {
                                    win.set_preview_available(true);
                                    win.set_preview_timing(timing.into());
                                    win.set_preview_text(preview.into());
                                } else {
                                    clear_preview(win);
                                    win.set_last_output(
                                        job.output_path.display().to_string().into(),
                                    );
                                    win.set_preview_available(false);
                                }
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
        let state = Rc::clone(&state);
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
        let state = Rc::clone(&state);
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
            let cfg = state.config.borrow().clone();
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
        let state = Rc::clone(&state);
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
            let cfg = state.config.borrow().clone();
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
        let state = Rc::clone(&state);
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
            let cfg = state.config.borrow().clone();
            let config_path = state.config_path.clone();
            let engine_override = engine_override_from_label(&win.get_engine_override());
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
                                        &outcome.message,
                                        2,
                                    );
                                    let line = format!(
                                        "[{}/{total}] synced -> {}",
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
                                        &outcome.message,
                                        3,
                                    );
                                    let line = format!(
                                        "[{}/{total}] needs review -> {}",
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
        let state = Rc::clone(&state);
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
                let status_line = format!(
                    "Update available: {}. Open About to download and install it.",
                    release.tag
                );
                on_ui(&weak, move |win| {
                    let update_line = format!(
                        "Update available: {}. The installer is checksum-verified before it runs.",
                        release.tag
                    );
                    win.set_update_status(update_line.into());
                    if !win.get_is_running() {
                        win.set_status_kind(StatusKind::Info);
                        win.set_status_text(status_line.into());
                        push_log(win, &format!("Update available: {}", release.tag));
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
        let safe = sync_job_options(false);
        assert_eq!(safe.save_mode, Some(SaveMode::SameFolder));
        assert_eq!(safe.suffix.as_deref(), Some(".synced"));
        assert_eq!(safe.add_tool_prefix, Some(false));
        assert!(safe.explicit_output.is_none());

        let overwrite = sync_job_options(true);
        assert_eq!(overwrite.save_mode, Some(SaveMode::OverwriteInput));
        assert_eq!(overwrite.suffix.as_deref(), Some(""));
        assert_eq!(overwrite.add_tool_prefix, Some(false));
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
            &sync_job_options(false),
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
}
