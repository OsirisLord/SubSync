// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — desktop settings form mapping between Slint labels and AppConfig

//! Mapping between the Slint settings controls and [`AppConfig`].

use subsync_config::AppConfig;
use subsync_core::{OutputEncoding, SaveMode};

/// Labels offered for the automatic sync save location.
pub const SAVE_MODE_LABELS: [&str; 6] = [
    "Next to input subtitle",
    "Overwrite input subtitle",
    "Next to video",
    "Next to video with video filename",
    "Desktop",
    "Destination folder",
];

/// Labels offered for the manual shift save location.
pub const MANUAL_SAVE_MODE_LABELS: [&str; 4] = [
    "Next to input subtitle",
    "Overwrite input subtitle",
    "Desktop",
    "Destination folder",
];

/// Labels offered for the output subtitle encoding policy.
pub const OUTPUT_ENCODING_LABELS: [&str; 4] =
    ["UTF-8 with BOM", "UTF-8", "Same as input", "Disabled"];

/// Labels offered for the engine override (kept in sync with the Slint model).
pub const ENGINE_LABELS: [&str; 3] = ["Automatic (best match)", "alass", "ffsubsync"];

/// Labels offered for the desktop appearance preference.
pub const THEME_LABELS: [&str; 3] = ["Follows system", "Light", "Dark"];

/// Human label for an automatic-save [`SaveMode`].
#[must_use]
pub fn save_mode_label(mode: SaveMode) -> &'static str {
    match mode {
        SaveMode::SameFolder => SAVE_MODE_LABELS[0],
        SaveMode::OverwriteInput => SAVE_MODE_LABELS[1],
        SaveMode::NextToVideo => SAVE_MODE_LABELS[2],
        SaveMode::NextToVideoSameName => SAVE_MODE_LABELS[3],
        SaveMode::Desktop => SAVE_MODE_LABELS[4],
        SaveMode::DestinationFolder => SAVE_MODE_LABELS[5],
    }
}

/// Parse an automatic-save label back to [`SaveMode`].
#[must_use]
pub fn parse_save_mode(label: &str) -> SaveMode {
    match label.trim() {
        "Overwrite input subtitle" => SaveMode::OverwriteInput,
        "Next to video" => SaveMode::NextToVideo,
        "Next to video with video filename" => SaveMode::NextToVideoSameName,
        "Desktop" => SaveMode::Desktop,
        "Destination folder" => SaveMode::DestinationFolder,
        _ => SaveMode::SameFolder,
    }
}

/// Human label for a manual-shift [`SaveMode`].
#[must_use]
pub fn manual_save_mode_label(mode: SaveMode) -> &'static str {
    match mode {
        SaveMode::OverwriteInput => MANUAL_SAVE_MODE_LABELS[1],
        SaveMode::Desktop => MANUAL_SAVE_MODE_LABELS[2],
        SaveMode::DestinationFolder => MANUAL_SAVE_MODE_LABELS[3],
        SaveMode::SameFolder | SaveMode::NextToVideo | SaveMode::NextToVideoSameName => {
            MANUAL_SAVE_MODE_LABELS[0]
        }
    }
}

/// Parse a manual-shift save label back to [`SaveMode`].
#[must_use]
pub fn parse_manual_save_mode(label: &str) -> SaveMode {
    match label.trim() {
        "Overwrite input subtitle" => SaveMode::OverwriteInput,
        "Desktop" => SaveMode::Desktop,
        "Destination folder" => SaveMode::DestinationFolder,
        _ => SaveMode::SameFolder,
    }
}

/// Human label for an [`OutputEncoding`] policy.
#[must_use]
pub fn output_encoding_label(mode: &OutputEncoding) -> &'static str {
    match mode {
        OutputEncoding::Utf8Bom => OUTPUT_ENCODING_LABELS[0],
        OutputEncoding::Utf8 => OUTPUT_ENCODING_LABELS[1],
        OutputEncoding::SameAsInput => OUTPUT_ENCODING_LABELS[2],
        OutputEncoding::Disabled => OUTPUT_ENCODING_LABELS[3],
    }
}

/// Parse an output-encoding label back to [`OutputEncoding`].
#[must_use]
pub fn parse_output_encoding(label: &str) -> OutputEncoding {
    match label.trim() {
        "UTF-8" => OutputEncoding::Utf8,
        "Same as input" => OutputEncoding::SameAsInput,
        "Disabled" => OutputEncoding::Disabled,
        _ => OutputEncoding::Utf8Bom,
    }
}

/// Label shown in the engine dropdown for a configured `sync_tool`.
#[must_use]
pub fn engine_label(sync_tool: &str) -> &'static str {
    match sync_tool.trim().to_ascii_lowercase().as_str() {
        "alass" => ENGINE_LABELS[1],
        "ffsubsync" => ENGINE_LABELS[2],
        _ => ENGINE_LABELS[0],
    }
}

/// Config value stored for an engine dropdown label.
#[must_use]
pub fn engine_config_value(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "alass" => "alass",
        "ffsubsync" => "ffsubsync",
        _ => "auto",
    }
}

/// Label shown in the appearance dropdown for a persisted `theme` value.
#[must_use]
pub fn theme_label(theme: &str) -> &'static str {
    match theme.trim().to_ascii_lowercase().as_str() {
        "light" => THEME_LABELS[1],
        "dark" => THEME_LABELS[2],
        _ => THEME_LABELS[0],
    }
}

/// Persisted `theme` value for an appearance dropdown label.
#[must_use]
pub fn theme_config_value(label: &str) -> &'static str {
    match label.trim().to_ascii_lowercase().as_str() {
        "light" => "light",
        "dark" => "dark",
        _ => "system",
    }
}

fn trimmed_option(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Values mirrored by the desktop settings controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsForm {
    pub engine: String,
    pub output_encoding: String,
    pub encoding_override: String,
    pub language_hint: String,
    pub save_mode: String,
    pub destination_folder: String,
    pub custom_suffix: String,
    pub add_tool_prefix: bool,
    pub backup_before_overwrite: bool,
    pub embedded_subtitles: bool,
    pub keep_extracted: bool,
    pub keep_converted_subtitles: bool,
    pub keep_converted_audio: bool,
    pub skip_processed: bool,
    pub alass_arguments: String,
    pub ffsubsync_arguments: String,
    pub manual_save_mode: String,
    pub manual_destination_folder: String,
    pub add_ms_prefix: bool,
    pub check_updates_startup: bool,
    pub sync_extracted_tracks_against_audio: bool,
    pub always_on_top: bool,
    pub theme_mode: String,
    pub overwrite_input: bool,
    pub remember_changes: bool,
}

impl SettingsForm {
    /// Build the form state from a persisted [`AppConfig`].
    #[must_use]
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self {
            engine: engine_label(&cfg.sync_tool).to_string(),
            output_encoding: output_encoding_label(&cfg.output_encoding).to_string(),
            encoding_override: cfg.encoding_override.clone().unwrap_or_default(),
            language_hint: cfg.language_hint.clone().unwrap_or_default(),
            save_mode: save_mode_label(cfg.save_mode).to_string(),
            destination_folder: cfg.destination_folder.clone().unwrap_or_default(),
            custom_suffix: cfg.custom_suffix.clone(),
            add_tool_prefix: cfg.add_tool_prefix,
            backup_before_overwrite: cfg.backup_before_overwrite,
            embedded_subtitles: cfg.alass_check_video_for_subtitles
                || cfg.autosubsync_check_video_for_subtitles
                || cfg.lapse_check_video_for_subtitles,
            keep_extracted: cfg.keep_extracted_subtitles,
            keep_converted_subtitles: cfg.keep_converted_subtitles,
            keep_converted_audio: cfg.keep_converted_audio_files,
            skip_processed: cfg.skip_processed_duplicates,
            alass_arguments: cfg.alass_arguments.clone(),
            ffsubsync_arguments: cfg.ffsubsync_arguments.clone(),
            manual_save_mode: manual_save_mode_label(cfg.manual_save_mode).to_string(),
            manual_destination_folder: cfg.manual_destination_folder.clone().unwrap_or_default(),
            add_ms_prefix: cfg.add_ms_prefix,
            check_updates_startup: cfg.check_updates_startup,
            sync_extracted_tracks_against_audio: cfg.sync_extracted_tracks_against_audio,
            always_on_top: cfg.always_on_top,
            theme_mode: theme_label(&cfg.theme).to_string(),
            overwrite_input: cfg.save_mode == SaveMode::OverwriteInput,
            remember_changes: cfg.remember_changes,
        }
    }

    /// Apply the form state onto a persisted [`AppConfig`].
    pub fn apply_to_config(&self, cfg: &mut AppConfig) {
        cfg.sync_tool = engine_config_value(&self.engine).to_string();
        cfg.output_encoding = parse_output_encoding(&self.output_encoding);
        cfg.encoding_override = trimmed_option(&self.encoding_override);
        cfg.language_hint = trimmed_option(&self.language_hint);
        cfg.save_mode = if self.overwrite_input {
            SaveMode::OverwriteInput
        } else {
            match parse_save_mode(&self.save_mode) {
                SaveMode::OverwriteInput => SaveMode::SameFolder,
                mode => mode,
            }
        };
        cfg.destination_folder = trimmed_option(&self.destination_folder);
        cfg.custom_suffix.clone_from(&self.custom_suffix);
        cfg.add_tool_prefix = self.add_tool_prefix;
        cfg.backup_before_overwrite = self.backup_before_overwrite;
        cfg.alass_check_video_for_subtitles = self.embedded_subtitles;
        cfg.autosubsync_check_video_for_subtitles = self.embedded_subtitles;
        cfg.lapse_check_video_for_subtitles = self.embedded_subtitles;
        cfg.auto_extract_embedded_subtitles = self.embedded_subtitles;
        cfg.keep_extracted_subtitles = self.keep_extracted;
        cfg.keep_converted_subtitles = self.keep_converted_subtitles;
        cfg.keep_converted_audio_files = self.keep_converted_audio;
        cfg.skip_processed_duplicates = self.skip_processed;
        cfg.alass_arguments = self.alass_arguments.trim().to_string();
        cfg.ffsubsync_arguments = self.ffsubsync_arguments.trim().to_string();
        cfg.manual_save_mode = parse_manual_save_mode(&self.manual_save_mode);
        cfg.manual_destination_folder = trimmed_option(&self.manual_destination_folder);
        cfg.add_ms_prefix = self.add_ms_prefix;
        cfg.check_updates_startup = self.check_updates_startup;
        cfg.sync_extracted_tracks_against_audio = self.sync_extracted_tracks_against_audio;
        cfg.always_on_top = self.always_on_top;
        cfg.theme = theme_config_value(&self.theme_mode).to_string();
        // Keep the legacy boolean key meaningful for older builds/config readers.
        cfg.dark_theme = cfg.theme == "dark";
        cfg.remember_changes = self.remember_changes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_round_trip() {
        for label in SAVE_MODE_LABELS {
            assert_eq!(save_mode_label(parse_save_mode(label)), label);
        }
        for label in MANUAL_SAVE_MODE_LABELS {
            assert_eq!(manual_save_mode_label(parse_manual_save_mode(label)), label);
        }
        for label in OUTPUT_ENCODING_LABELS {
            assert_eq!(output_encoding_label(&parse_output_encoding(label)), label);
        }
        for label in ENGINE_LABELS {
            assert_eq!(engine_label(engine_config_value(label)), label);
        }
        for label in THEME_LABELS {
            assert_eq!(theme_label(theme_config_value(label)), label);
        }
    }

    #[test]
    fn theme_mode_round_trips_system_light_and_dark() {
        for (label, stored) in [
            ("Follows system", "system"),
            ("Light", "light"),
            ("Dark", "dark"),
        ] {
            let cfg = AppConfig {
                theme: stored.into(),
                ..Default::default()
            };
            let form = SettingsForm::from_config(&cfg);
            assert_eq!(form.theme_mode, label);
            let mut applied = AppConfig::default();
            form.apply_to_config(&mut applied);
            assert_eq!(applied.theme, stored);
            assert_eq!(applied.dark_theme, stored == "dark");
        }
    }

    #[test]
    fn form_round_trips_config_fields() {
        let cfg = AppConfig {
            sync_tool: "alass".into(),
            output_encoding: OutputEncoding::Utf8,
            encoding_override: Some("windows-1254".into()),
            language_hint: Some("tr".into()),
            save_mode: SaveMode::DestinationFolder,
            destination_folder: Some("C:/Out".into()),
            custom_suffix: "_sync".into(),
            add_tool_prefix: true,
            backup_before_overwrite: false,
            alass_check_video_for_subtitles: false,
            autosubsync_check_video_for_subtitles: false,
            lapse_check_video_for_subtitles: false,
            keep_extracted_subtitles: true,
            keep_converted_subtitles: true,
            keep_converted_audio_files: true,
            skip_processed_duplicates: false,
            alass_arguments: "--split-penalty 3".into(),
            ffsubsync_arguments: "--gss".into(),
            manual_save_mode: SaveMode::Desktop,
            manual_destination_folder: Some("C:/Manual".into()),
            add_ms_prefix: false,
            check_updates_startup: false,
            sync_extracted_tracks_against_audio: false,
            always_on_top: true,
            theme: "light".into(),
            remember_changes: false,
            ..Default::default()
        };
        // Non-overwrite save modes round-trip; overwrite is driven by the opt-in flag.
        let form = SettingsForm::from_config(&cfg);
        let mut applied = AppConfig::default();
        form.apply_to_config(&mut applied);
        assert_eq!(applied.sync_tool, "alass");
        assert_eq!(applied.output_encoding, OutputEncoding::Utf8);
        assert_eq!(applied.encoding_override.as_deref(), Some("windows-1254"));
        assert_eq!(applied.language_hint.as_deref(), Some("tr"));
        assert_eq!(applied.save_mode, SaveMode::DestinationFolder);
        assert_eq!(applied.destination_folder.as_deref(), Some("C:/Out"));
        assert_eq!(applied.custom_suffix, "_sync");
        assert!(applied.add_tool_prefix);
        assert!(!applied.backup_before_overwrite);
        assert!(!applied.alass_check_video_for_subtitles);
        assert!(!applied.autosubsync_check_video_for_subtitles);
        assert!(!applied.lapse_check_video_for_subtitles);
        assert!(applied.keep_extracted_subtitles);
        assert!(applied.keep_converted_subtitles);
        assert!(applied.keep_converted_audio_files);
        assert!(!applied.skip_processed_duplicates);
        assert_eq!(applied.alass_arguments, "--split-penalty 3");
        assert_eq!(applied.ffsubsync_arguments, "--gss");
        assert_eq!(applied.manual_save_mode, SaveMode::Desktop);
        assert_eq!(
            applied.manual_destination_folder.as_deref(),
            Some("C:/Manual")
        );
        assert!(!applied.add_ms_prefix);
        assert!(!applied.check_updates_startup);
        assert!(!applied.sync_extracted_tracks_against_audio);
        assert!(applied.always_on_top);
        assert!(!applied.dark_theme);
        assert_eq!(applied.theme, "light");
        assert!(!applied.remember_changes);
    }

    #[test]
    fn overwrite_input_is_explicit_opt_in() {
        let base = AppConfig {
            save_mode: SaveMode::OverwriteInput,
            ..Default::default()
        };
        let form = SettingsForm::from_config(&base);
        assert!(form.overwrite_input);

        let plain = AppConfig {
            save_mode: SaveMode::SameFolder,
            ..Default::default()
        };
        let mut applied = plain.clone();
        SettingsForm::from_config(&plain).apply_to_config(&mut applied);
        assert_eq!(applied.save_mode, SaveMode::SameFolder);

        let mut overwritten = plain;
        let mut form = SettingsForm::from_config(&overwritten);
        form.overwrite_input = true;
        form.apply_to_config(&mut overwritten);
        assert_eq!(overwritten.save_mode, SaveMode::OverwriteInput);
    }

    #[test]
    fn blank_optional_fields_clear_values() {
        let form = SettingsForm::from_config(&AppConfig {
            sync_tool: "auto".into(),
            output_encoding: OutputEncoding::Disabled,
            ..Default::default()
        });
        assert_eq!(form.engine, "Automatic (best match)");
        let mut cfg = AppConfig {
            encoding_override: Some("windows-1252".into()),
            language_hint: Some("en".into()),
            destination_folder: Some("C:/x".into()),
            ..Default::default()
        };
        form.apply_to_config(&mut cfg);
        assert_eq!(cfg.sync_tool, "auto");
        assert_eq!(cfg.output_encoding, OutputEncoding::Disabled);
        assert!(cfg.encoding_override.is_none());
        assert!(cfg.language_hint.is_none());
        assert!(cfg.destination_folder.is_none());
    }
}
