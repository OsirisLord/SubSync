// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/sync_core.py `_append_opts` / `build_cmd`
// (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Legacy-compatible engine argument builder.
//!
//! Mirrors upstream `_append_opts` semantics exactly:
//!
//! * Options are emitted only when their configured value differs from the
//!   option default (checkboxes emit their flag, value options emit
//!   `flag value`).
//! * Extra `<tool>_arguments` tokens always win: an option whose flag (or any
//!   of its aliases / `no_split` counterpart) appears in the extra tokens is
//!   skipped entirely, and extras are appended after all built-in options.
//! * `_is_flag_in_extra` compares the whole cleaned token (`token.split("=")[0]`)
//!   against the flag — there is no prefix or base-flag matching.
//! * Dropdown options are validated against their allowed values; an invalid
//!   value falls back to the default and produces a warning.
//! * Special cases: `alass` `split_penalty` (`-1` → `--no-split`, flags
//!   `-p/--split-penalty/-l/--no-split` detect an override), `ffsubsync`
//!   `audio_track` (→ `--reference-stream a:N`), `max_duration_seconds` and
//!   `use_pgs_subtitles`.

/// Built engine arguments plus non-fatal validation warnings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuiltArgs {
    pub args: Vec<String>,
    pub warnings: Vec<String>,
}

/// Split a legacy `<tool>_arguments` string into tokens.
///
/// Mirrors upstream `shlex.split` with a whitespace fallback: quoted segments
/// are kept together and escapes are honored; an unterminated quote makes the
/// whole string fall back to plain whitespace splitting.
#[must_use]
pub fn split_extra_tokens(extra: &str) -> Vec<String> {
    match shlex_split(extra) {
        Some(tokens) => tokens,
        None => extra.split_whitespace().map(str::to_string).collect(),
    }
}

/// Minimal `shlex.split`-style tokenizer. Returns `None` on unterminated quotes.
fn shlex_split(input: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut has_token = false;
    let mut chars = input.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            ' ' | '\t' | '\r' | '\n' => {
                chars.next();
                if has_token {
                    tokens.push(std::mem::take(&mut current));
                    has_token = false;
                }
            }
            '\'' => {
                chars.next();
                has_token = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        ch => current.push(ch),
                    }
                }
            }
            '"' => {
                chars.next();
                has_token = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => {
                            let next = chars.next()?;
                            if next == '"' || next == '\\' {
                                current.push(next);
                            } else {
                                current.push('\\');
                                current.push(next);
                            }
                        }
                        ch => current.push(ch),
                    }
                }
            }
            '\\' => {
                chars.next();
                has_token = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            }
            _ => {
                chars.next();
                has_token = true;
                current.push(c);
            }
        }
    }
    if has_token {
        tokens.push(current);
    }
    Some(tokens)
}

/// Upstream `_is_flag_in_extra`: true when any extra token, stripped of a
/// `=value` suffix, equals one of `flags` exactly.
#[must_use]
pub fn is_flag_in_extra(flags: &[&str], extra_tokens: &[String]) -> bool {
    if flags.is_empty() || extra_tokens.is_empty() {
        return false;
    }
    extra_tokens.iter().any(|token| {
        let cleaned = token.split('=').next().unwrap_or_default().trim();
        flags.contains(&cleaned)
    })
}

/// Push `flag value` unless the user already supplied the flag in extras.
fn emit_value_option(
    args: &mut Vec<String>,
    extra: &[String],
    flag: &str,
    value: &str,
    no_split_flag: Option<&str>,
) {
    let mut flags = vec![flag];
    if let Some(no_split) = no_split_flag {
        flags.push(no_split);
    }
    if is_flag_in_extra(&flags, extra) {
        return;
    }
    args.push(flag.to_string());
    args.push(value.to_string());
}

/// Push a bare flag unless the user already supplied it in extras.
fn emit_flag_option(
    args: &mut Vec<String>,
    extra: &[String],
    flag: &str,
    no_split_flag: Option<&str>,
) {
    let mut flags = vec![flag];
    if let Some(no_split) = no_split_flag {
        flags.push(no_split);
    }
    if is_flag_in_extra(&flags, extra) {
        return;
    }
    args.push(flag.to_string());
}

/// Validate a dropdown value against its allowed list, falling back to the
/// default with a warning (upstream behavior).
fn validated_dropdown(
    value: &str,
    default: &str,
    allowed: &[&str],
    name: &str,
    warnings: &mut Vec<String>,
) -> String {
    if allowed.is_empty() || allowed.contains(&value) {
        return value.to_string();
    }
    warnings.push(format!(
        "Invalid value {value:?} for {name} (expected one of {allowed:?}). Falling back to default {default:?}."
    ));
    default.to_string()
}

/// Legacy `alass` option values (defaults match upstream `constants.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct AlassOptions {
    pub disable_fps_guessing: bool,
    pub disable_speed_optimization: bool,
    /// Upstream default `7`; `-1` means `--no-split`.
    pub split_penalty: i64,
    pub allow_negative_timestamps: bool,
    pub interval: i64,
    /// Dropdown: `30.0`, `23.976`, `24.0`, `25.0`, `29.97`.
    pub sub_fps_inc: String,
}

impl Default for AlassOptions {
    fn default() -> Self {
        Self {
            disable_fps_guessing: false,
            disable_speed_optimization: false,
            split_penalty: 7,
            allow_negative_timestamps: false,
            interval: 1,
            sub_fps_inc: "30.0".to_string(),
        }
    }
}

/// Build the `alass` option arguments (`check_video_for_subtitles` is a
/// GUI-only option upstream and never produces a CLI flag).
#[must_use]
pub fn build_alass_args(opts: &AlassOptions, extra_tokens: &[String]) -> BuiltArgs {
    let mut built = BuiltArgs::default();
    let mut args = Vec::new();

    if opts.disable_fps_guessing {
        emit_flag_option(&mut args, extra_tokens, "--disable-fps-guessing", None);
    }
    // Upstream declares this flag with an embedded value: `--speed-optimization=0`.
    if opts.disable_speed_optimization {
        emit_flag_option(&mut args, extra_tokens, "--speed-optimization=0", None);
    }
    // Special case: split penalty override detection covers the short flags too.
    if !is_flag_in_extra(&["-p", "--split-penalty", "-l", "--no-split"], extra_tokens) {
        if opts.split_penalty == -1 {
            args.push("--no-split".to_string());
        } else if opts.split_penalty != 7 {
            args.push("--split-penalty".to_string());
            args.push(opts.split_penalty.to_string());
        }
    }
    if opts.allow_negative_timestamps {
        emit_flag_option(&mut args, extra_tokens, "--allow-negative-timestamps", None);
    }
    if opts.interval != 1 {
        emit_value_option(
            &mut args,
            extra_tokens,
            "--interval",
            &opts.interval.to_string(),
            None,
        );
    }
    let fps = validated_dropdown(
        &opts.sub_fps_inc,
        "30.0",
        &["30.0", "23.976", "24.0", "25.0", "29.97"],
        "alass_sub_fps_inc",
        &mut built.warnings,
    );
    if fps != "30.0" {
        emit_value_option(&mut args, extra_tokens, "--sub-fps-inc", &fps, None);
    }

    args.extend(extra_tokens.iter().cloned());
    built.args = args;
    built
}

/// Legacy `ffsubsync` option values (defaults match upstream `constants.py`).
#[derive(Debug, Clone, PartialEq)]
pub struct FfsubsyncOptions {
    pub dont_fix_framerate: bool,
    pub use_golden_section: bool,
    /// Upstream default `true`; the flag is emitted whenever truthy.
    pub use_pgs_subtitles: bool,
    pub multi_segment_sync: bool,
    /// Upstream default `-1` (disabled).
    pub split_penalty: i64,
    /// Dropdown with `default` plus named VAD backends.
    pub vad: String,
    pub skip_sync_on_low_quality: bool,
    pub quality_max_offset_seconds: i64,
    pub max_offset_seconds: i64,
    pub segment_count: i64,
    pub skip_intro_outro: bool,
    /// `-1` = auto; `>= 0` selects `--reference-stream a:N`.
    pub audio_track: i64,
    /// `0` = unlimited.
    pub max_duration_seconds: i64,
    pub strict: bool,
}

impl Default for FfsubsyncOptions {
    fn default() -> Self {
        Self {
            dont_fix_framerate: false,
            use_golden_section: false,
            use_pgs_subtitles: true,
            multi_segment_sync: false,
            split_penalty: -1,
            vad: "default".to_string(),
            skip_sync_on_low_quality: false,
            quality_max_offset_seconds: 30,
            max_offset_seconds: 60,
            segment_count: 8,
            skip_intro_outro: false,
            audio_track: -1,
            max_duration_seconds: 0,
            strict: false,
        }
    }
}

/// Build the `ffsubsync` option arguments, mirroring upstream declaration
/// order (`options` first, then `other_options`).
#[must_use]
pub fn build_ffsubsync_args(opts: &FfsubsyncOptions, extra_tokens: &[String]) -> BuiltArgs {
    let mut built = BuiltArgs::default();
    let mut args = Vec::new();

    if opts.dont_fix_framerate {
        emit_flag_option(&mut args, extra_tokens, "--no-fix-framerate", None);
    }
    if opts.use_golden_section {
        emit_flag_option(&mut args, extra_tokens, "--gss", None);
    }
    // Special case: emitted whenever truthy (upstream ignores the default here).
    if !is_flag_in_extra(&["--pgs-ref-stream", "--pgsstream"], extra_tokens)
        && opts.use_pgs_subtitles
    {
        args.push("--pgs-ref-stream".to_string());
    }
    if opts.multi_segment_sync {
        emit_flag_option(&mut args, extra_tokens, "--multi-segment-sync", None);
    }
    if opts.split_penalty != -1 {
        emit_value_option(
            &mut args,
            extra_tokens,
            "--split-penalty",
            &opts.split_penalty.to_string(),
            None,
        );
    }
    let vad = validated_dropdown(
        &opts.vad,
        "default",
        &[
            "default",
            "subs_then_webrtc",
            "subs_then_auditok",
            "subs_then_silero",
            "webrtc",
            "auditok",
            "silero",
        ],
        "ffsubsync_vad",
        &mut built.warnings,
    );
    if vad != "default" {
        emit_value_option(&mut args, extra_tokens, "--vad", &vad, None);
    }
    if opts.skip_sync_on_low_quality {
        emit_flag_option(&mut args, extra_tokens, "--skip-sync-on-low-quality", None);
    }
    if opts.quality_max_offset_seconds != 30 {
        emit_value_option(
            &mut args,
            extra_tokens,
            "--quality-max-offset-seconds",
            &opts.quality_max_offset_seconds.to_string(),
            None,
        );
    }
    if opts.max_offset_seconds != 60 {
        emit_value_option(
            &mut args,
            extra_tokens,
            "--max-offset-seconds",
            &opts.max_offset_seconds.to_string(),
            None,
        );
    }
    if opts.segment_count != 8 {
        emit_value_option(
            &mut args,
            extra_tokens,
            "--segment-count",
            &opts.segment_count.to_string(),
            None,
        );
    }
    if opts.skip_intro_outro {
        emit_flag_option(&mut args, extra_tokens, "--skip-intro-outro", None);
    }
    // Special case: audio track selection aliases.
    if !is_flag_in_extra(
        &[
            "--reference-stream",
            "--refstream",
            "--reference-track",
            "--reftrack",
        ],
        extra_tokens,
    ) && opts.audio_track >= 0
    {
        args.push("--reference-stream".to_string());
        args.push(format!("a:{}", opts.audio_track));
    }
    // Special case: max duration.
    if !is_flag_in_extra(&["--max-duration-seconds"], extra_tokens) && opts.max_duration_seconds > 0
    {
        args.push("--max-duration-seconds".to_string());
        args.push(opts.max_duration_seconds.to_string());
    }
    if opts.strict {
        emit_flag_option(&mut args, extra_tokens, "--strict", None);
    }

    args.extend(extra_tokens.iter().cloned());
    built.args = args;
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shlex_splits_quoted_tokens_with_fallback() {
        assert_eq!(
            split_extra_tokens("--max-offset-seconds 120"),
            vec!["--max-offset-seconds", "120"]
        );
        assert_eq!(
            split_extra_tokens("--vad \"subs_then_webrtc\" --strict"),
            vec!["--vad", "subs_then_webrtc", "--strict"]
        );
        // Unterminated quote falls back to whitespace splitting (upstream behavior).
        assert_eq!(
            split_extra_tokens("--vad 'webrtc --strict"),
            vec!["--vad", "'webrtc", "--strict"]
        );
    }

    #[test]
    fn flag_detection_uses_exact_cleaned_token() {
        let extra = vec!["--split-penalty=5".to_string(), "--strict".to_string()];
        assert!(is_flag_in_extra(&["--split-penalty"], &extra));
        assert!(is_flag_in_extra(&["--strict"], &extra));
        // No base-flag splitting: "-p" alone must not match "--split-penalty".
        assert!(!is_flag_in_extra(&["--max-offset-seconds"], &extra));
        assert!(!is_flag_in_extra(&["-p"], &extra));
        assert!(!is_flag_in_extra(&[], &extra));
        assert!(!is_flag_in_extra(&["--strict"], &[]));
    }

    #[test]
    fn alass_defaults_produce_no_arguments() {
        let built = build_alass_args(&AlassOptions::default(), &[]);
        assert!(built.args.is_empty());
        assert!(built.warnings.is_empty());
    }

    #[test]
    fn alass_boolean_and_value_options_emit_in_declaration_order() {
        let opts = AlassOptions {
            disable_fps_guessing: true,
            disable_speed_optimization: true,
            split_penalty: 5,
            allow_negative_timestamps: true,
            interval: 2,
            sub_fps_inc: "23.976".to_string(),
        };
        let built = build_alass_args(&opts, &[]);
        assert_eq!(
            built.args,
            vec![
                "--disable-fps-guessing",
                "--speed-optimization=0",
                "--split-penalty",
                "5",
                "--allow-negative-timestamps",
                "--interval",
                "2",
                "--sub-fps-inc",
                "23.976",
            ]
        );
    }

    #[test]
    fn alass_split_penalty_no_split_and_extra_override() {
        let opts = AlassOptions {
            split_penalty: -1,
            ..AlassOptions::default()
        };
        let built = build_alass_args(&opts, &[]);
        assert_eq!(built.args, vec!["--no-split"]);

        // User-supplied -p/--split-penalty/-l/--no-split suppresses the built-in
        // while the extra tokens themselves still pass through.
        let opts = AlassOptions {
            split_penalty: 3,
            ..AlassOptions::default()
        };
        let built = build_alass_args(&opts, &["-p".to_string()]);
        assert_eq!(built.args, vec!["-p"]);

        let built = build_alass_args(&opts, &["--no-split".to_string()]);
        assert_eq!(built.args, vec!["--no-split"]);

        // Non-overridden extras are appended after built-in options.
        let built = build_alass_args(&opts, &["--some-future-flag".to_string()]);
        assert_eq!(
            built.args,
            vec!["--split-penalty", "3", "--some-future-flag"]
        );
    }

    #[test]
    fn alass_invalid_dropdown_falls_back_with_warning() {
        let opts = AlassOptions {
            sub_fps_inc: "59.94".to_string(),
            ..AlassOptions::default()
        };
        let built = build_alass_args(&opts, &[]);
        assert!(built.args.is_empty());
        assert_eq!(built.warnings.len(), 1);
        assert!(built.warnings[0].contains("alass_sub_fps_inc"));
    }

    #[test]
    fn ffsubsync_defaults_emit_only_pgs_flag() {
        let built = build_ffsubsync_args(&FfsubsyncOptions::default(), &[]);
        // Upstream emits --pgs-ref-stream whenever the option is truthy (default true).
        assert_eq!(built.args, vec!["--pgs-ref-stream"]);
    }

    #[test]
    fn ffsubsync_value_options_and_audio_track_special_case() {
        let opts = FfsubsyncOptions {
            split_penalty: 3,
            vad: "webrtc".to_string(),
            max_offset_seconds: 120,
            audio_track: 2,
            max_duration_seconds: 90,
            strict: true,
            ..FfsubsyncOptions::default()
        };
        let built = build_ffsubsync_args(&opts, &[]);
        assert_eq!(
            built.args,
            vec![
                "--pgs-ref-stream",
                "--split-penalty",
                "3",
                "--vad",
                "webrtc",
                "--max-offset-seconds",
                "120",
                "--reference-stream",
                "a:2",
                "--max-duration-seconds",
                "90",
                "--strict",
            ]
        );
    }

    #[test]
    fn ffsubsync_extra_overrides_win() {
        let opts = FfsubsyncOptions {
            audio_track: 1,
            max_duration_seconds: 60,
            use_pgs_subtitles: true,
            strict: true,
            ..FfsubsyncOptions::default()
        };
        let extra = vec![
            "--refstream".to_string(),
            "--max-duration-seconds=30".to_string(),
            "--pgsstream".to_string(),
        ];
        let built = build_ffsubsync_args(&opts, &extra);
        assert!(!built.args.contains(&"--reference-stream".to_string()));
        assert!(!built.args.contains(&"--max-duration-seconds".to_string()));
        assert!(!built.args.contains(&"--pgs-ref-stream".to_string()));
        // Extras are appended last, in their original form.
        assert!(built.args.ends_with(&extra));
        assert!(built.args.contains(&"--strict".to_string()));
    }

    #[test]
    fn ffsubsync_audio_track_negative_and_zero_handling() {
        let opts = FfsubsyncOptions {
            audio_track: -1,
            ..FfsubsyncOptions::default()
        };
        let built = build_ffsubsync_args(&opts, &[]);
        assert!(!built.args.contains(&"--reference-stream".to_string()));

        let opts = FfsubsyncOptions {
            audio_track: 0,
            ..FfsubsyncOptions::default()
        };
        let built = build_ffsubsync_args(&opts, &[]);
        assert!(built
            .args
            .windows(2)
            .any(|w| w == ["--reference-stream", "a:0"]));
    }

    #[test]
    fn ffsubsync_invalid_vad_falls_back_with_warning() {
        let opts = FfsubsyncOptions {
            vad: "bogus".to_string(),
            ..FfsubsyncOptions::default()
        };
        let built = build_ffsubsync_args(&opts, &[]);
        assert!(!built.args.contains(&"--vad".to_string()));
        assert_eq!(built.warnings.len(), 1);
        assert!(built.warnings[0].contains("ffsubsync_vad"));
    }

    #[test]
    fn ffsubsync_disabled_pgs_omits_flag() {
        let opts = FfsubsyncOptions {
            use_pgs_subtitles: false,
            ..FfsubsyncOptions::default()
        };
        let built = build_ffsubsync_args(&opts, &[]);
        assert!(built.args.is_empty());
    }
}
