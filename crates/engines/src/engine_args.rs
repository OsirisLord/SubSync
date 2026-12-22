// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/sync_core.py `_append_opts` / `build_cmd`
// (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Legacy-compatible engine argument builder.
//!
//! Mirrors upstream `_append_opts` semantics exactly, driven by per-tool
//! option tables (`ALASS_SPECS`, `FFSUBSYNC_SPECS`) that mirror the upstream
//! `constants.py` declaration order (`options` merged before
//! `other_options`):
//!
//! * One generic loop emits every option: the runtime value falls back to the
//!   spec default when unset (`config.get(f"{tool}_{name}", default)`), and a
//!   value that differs from the default emits its flag — checkboxes emit the
//!   bare flag, sliders/dropdowns emit `flag value`.
//! * Dropdown options are validated against their allowed `values`; an
//!   invalid value falls back to the default and produces a warning.
//! * Extra `<tool>_arguments` tokens always win: an option whose flag (or its
//!   `no_split` counterpart) appears in the extras is skipped entirely, and
//!   extras are appended after all built-in options.
//! * `_is_flag_in_extra` compares the whole cleaned token
//!   (`token.split("=")[0]`) against the flag — there is no prefix or
//!   base-flag matching. Consequence preserved as a quirk: a flag declared
//!   with an embedded value (`--speed-optimization=0`) can never be
//!   suppressed by extras, because the cleaned token strips the `=` part.
//! * Special cases keyed by tool+option, mirroring the upstream if/elif
//!   chain: `alass` `split_penalty` (`-1` → `--no-split`, override detection
//!   covers `-p/--split-penalty/-l/--no-split`), `ffsubsync` `audio_track`
//!   (→ `--reference-stream a:N`), `max_duration_seconds` and
//!   `use_pgs_subtitles`.

use std::borrow::Cow;
use std::fmt;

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

/// A single option value, mirroring the dynamic values upstream stores in
/// `constants.py` and the user config (bool, int, or string).
///
/// `Cow` lets the static spec tables borrow their defaults while runtime
/// config values stay owned; comparison is by content either way.
#[derive(Debug, Clone, PartialEq)]
pub enum OptionValue {
    Bool(bool),
    Int(i64),
    Str(Cow<'static, str>),
}

impl fmt::Display for OptionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OptionValue::Bool(b) => write!(f, "{b}"),
            OptionValue::Int(i) => write!(f, "{i}"),
            OptionValue::Str(s) => write!(f, "{s}"),
        }
    }
}

impl OptionValue {
    /// Python-style truthiness (`if val:`), used by the special cases.
    fn is_truthy(&self) -> bool {
        match self {
            OptionValue::Bool(b) => *b,
            OptionValue::Int(i) => *i != 0,
            OptionValue::Str(s) => !s.is_empty(),
        }
    }

    /// `%r`-style rendering for warning messages (`Str` keeps its quotes).
    fn repr(&self) -> String {
        match self {
            OptionValue::Str(s) => format!("{s:?}"),
            other => other.to_string(),
        }
    }
}

/// How an option is presented upstream; only `Dropdown` triggers validation
/// (mirrors the `opt.get("type") == "dropdown"` check).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OptionKind {
    Checkbox,
    Slider,
    Dropdown,
}

/// Tool-specific special handling, mirroring the upstream if/elif chain in
/// `_append_opts` (each special case `continue`s past the general path).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialCase {
    /// `alass` `split_penalty`: `-1` → `--no-split`, `-p/--split-penalty/
    /// -l/--no-split` detect an extras override.
    AlassSplitPenalty,
    /// `ffsubsync` `audio_track`: `>= 0` → `--reference-stream a:N`, four
    /// alias flags detect an extras override.
    FfsubsyncAudioTrack,
    /// `ffsubsync` `max_duration_seconds`: `> 0` emits the value.
    FfsubsyncMaxDuration,
    /// `ffsubsync` `use_pgs_subtitles`: emitted whenever truthy, regardless
    /// of its `true` default.
    FfsubsyncPgs,
}

/// Static description of one sync-tool option, mirroring an upstream
/// `constants.py` option entry (declaration order preserved: `options`
/// merged before `other_options`).
#[derive(Debug, Clone, PartialEq)]
pub struct OptionSpec {
    pub name: &'static str,
    pub kind: OptionKind,
    /// CLI flag; `None` for GUI-only options (nothing is ever emitted).
    pub argument: Option<&'static str>,
    pub default: OptionValue,
    /// Allowed values for `Dropdown` options.
    pub values: &'static [&'static str],
    /// Counterpart flag emitted for `-1` (`alass` `--no-split`).
    pub no_split_argument: Option<&'static str>,
    pub special: Option<SpecialCase>,
}

/// `alass` option table, mirroring upstream `constants.py` exactly
/// (`check_video_for_subtitles` is a GUI-only checkbox with no CLI flag).
pub const ALASS_SPECS: &[OptionSpec] = &[
    OptionSpec {
        name: "check_video_for_subtitles",
        kind: OptionKind::Checkbox,
        argument: None,
        default: OptionValue::Bool(true),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "disable_fps_guessing",
        kind: OptionKind::Checkbox,
        argument: Some("--disable-fps-guessing"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    // Upstream declares this flag with an embedded value: `--speed-optimization=0`.
    OptionSpec {
        name: "disable_speed_optimization",
        kind: OptionKind::Checkbox,
        argument: Some("--speed-optimization=0"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "split_penalty",
        kind: OptionKind::Slider,
        argument: Some("--split-penalty"),
        default: OptionValue::Int(7),
        values: &[],
        no_split_argument: Some("--no-split"),
        special: Some(SpecialCase::AlassSplitPenalty),
    },
    // Upstream `other_options` follow.
    OptionSpec {
        name: "allow_negative_timestamps",
        kind: OptionKind::Checkbox,
        argument: Some("--allow-negative-timestamps"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "interval",
        kind: OptionKind::Slider,
        argument: Some("--interval"),
        default: OptionValue::Int(1),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "sub_fps_inc",
        kind: OptionKind::Dropdown,
        argument: Some("--sub-fps-inc"),
        default: OptionValue::Str(Cow::Borrowed("30.0")),
        values: &["30.0", "23.976", "24.0", "25.0", "29.97"],
        no_split_argument: None,
        special: None,
    },
];

/// `ffsubsync` option table, mirroring upstream `constants.py` exactly
/// (`audio_track` / `max_duration_seconds` are GUI-only upstream: no
/// `argument`, handled by special cases).
pub const FFSUBSYNC_SPECS: &[OptionSpec] = &[
    OptionSpec {
        name: "dont_fix_framerate",
        kind: OptionKind::Checkbox,
        argument: Some("--no-fix-framerate"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "use_golden_section",
        kind: OptionKind::Checkbox,
        argument: Some("--gss"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "use_pgs_subtitles",
        kind: OptionKind::Checkbox,
        argument: Some("--pgs-ref-stream"),
        default: OptionValue::Bool(true),
        values: &[],
        no_split_argument: None,
        special: Some(SpecialCase::FfsubsyncPgs),
    },
    OptionSpec {
        name: "multi_segment_sync",
        kind: OptionKind::Checkbox,
        argument: Some("--multi-segment-sync"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "split_penalty",
        kind: OptionKind::Slider,
        argument: Some("--split-penalty"),
        default: OptionValue::Int(-1),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "vad",
        kind: OptionKind::Dropdown,
        argument: Some("--vad"),
        default: OptionValue::Str(Cow::Borrowed("default")),
        values: &[
            "default",
            "subs_then_webrtc",
            "subs_then_auditok",
            "subs_then_silero",
            "webrtc",
            "auditok",
            "silero",
        ],
        no_split_argument: None,
        special: None,
    },
    // Upstream `other_options` follow.
    OptionSpec {
        name: "skip_sync_on_low_quality",
        kind: OptionKind::Checkbox,
        argument: Some("--skip-sync-on-low-quality"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "quality_max_offset_seconds",
        kind: OptionKind::Slider,
        argument: Some("--quality-max-offset-seconds"),
        default: OptionValue::Int(30),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "max_offset_seconds",
        kind: OptionKind::Slider,
        argument: Some("--max-offset-seconds"),
        default: OptionValue::Int(60),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "segment_count",
        kind: OptionKind::Slider,
        argument: Some("--segment-count"),
        default: OptionValue::Int(8),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "skip_intro_outro",
        kind: OptionKind::Checkbox,
        argument: Some("--skip-intro-outro"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
    OptionSpec {
        name: "audio_track",
        kind: OptionKind::Slider,
        argument: None,
        default: OptionValue::Int(-1),
        values: &[],
        no_split_argument: None,
        special: Some(SpecialCase::FfsubsyncAudioTrack),
    },
    OptionSpec {
        name: "max_duration_seconds",
        kind: OptionKind::Slider,
        argument: None,
        default: OptionValue::Int(0),
        values: &[],
        no_split_argument: None,
        special: Some(SpecialCase::FfsubsyncMaxDuration),
    },
    OptionSpec {
        name: "strict",
        kind: OptionKind::Checkbox,
        argument: Some("--strict"),
        default: OptionValue::Bool(false),
        values: &[],
        no_split_argument: None,
        special: None,
    },
];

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

impl AlassOptions {
    /// Resolve a spec name to its runtime value; `None` falls back to the
    /// spec default (mirrors `config.get(f"alass_{name}", default)`).
    fn resolve(&self, name: &str) -> Option<OptionValue> {
        match name {
            "disable_fps_guessing" => Some(OptionValue::Bool(self.disable_fps_guessing)),
            "disable_speed_optimization" => {
                Some(OptionValue::Bool(self.disable_speed_optimization))
            }
            "split_penalty" => Some(OptionValue::Int(self.split_penalty)),
            "allow_negative_timestamps" => Some(OptionValue::Bool(self.allow_negative_timestamps)),
            "interval" => Some(OptionValue::Int(self.interval)),
            "sub_fps_inc" => Some(OptionValue::Str(Cow::Owned(self.sub_fps_inc.clone()))),
            // GUI-only upstream: no config value reaches the builder.
            _ => None,
        }
    }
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

impl FfsubsyncOptions {
    /// Resolve a spec name to its runtime value; `None` falls back to the
    /// spec default (mirrors `config.get(f"ffsubsync_{name}", default)`).
    fn resolve(&self, name: &str) -> Option<OptionValue> {
        match name {
            "dont_fix_framerate" => Some(OptionValue::Bool(self.dont_fix_framerate)),
            "use_golden_section" => Some(OptionValue::Bool(self.use_golden_section)),
            "use_pgs_subtitles" => Some(OptionValue::Bool(self.use_pgs_subtitles)),
            "multi_segment_sync" => Some(OptionValue::Bool(self.multi_segment_sync)),
            "split_penalty" => Some(OptionValue::Int(self.split_penalty)),
            "vad" => Some(OptionValue::Str(Cow::Owned(self.vad.clone()))),
            "skip_sync_on_low_quality" => Some(OptionValue::Bool(self.skip_sync_on_low_quality)),
            "quality_max_offset_seconds" => Some(OptionValue::Int(self.quality_max_offset_seconds)),
            "max_offset_seconds" => Some(OptionValue::Int(self.max_offset_seconds)),
            "segment_count" => Some(OptionValue::Int(self.segment_count)),
            "skip_intro_outro" => Some(OptionValue::Bool(self.skip_intro_outro)),
            "audio_track" => Some(OptionValue::Int(self.audio_track)),
            "max_duration_seconds" => Some(OptionValue::Int(self.max_duration_seconds)),
            "strict" => Some(OptionValue::Bool(self.strict)),
            _ => None,
        }
    }
}

/// Generic `_append_opts` port: emit every option in table order, then the
/// extra tokens. `resolve_value` supplies per-option runtime values; `None`
/// falls back to the spec default.
#[must_use]
pub fn build_tool_args(
    tool: &str,
    specs: &[OptionSpec],
    resolve_value: impl Fn(&str) -> Option<OptionValue>,
    extra_tokens: &[String],
) -> BuiltArgs {
    let mut built = BuiltArgs::default();
    let mut args = Vec::new();

    for spec in specs {
        // Upstream: `val = config.get(f"{tool}_{name}", default)`.
        let mut val = resolve_value(spec.name).unwrap_or_else(|| spec.default.clone());

        // Upstream dropdown validation: warn and fall back to the default.
        if spec.kind == OptionKind::Dropdown
            && !spec.values.is_empty()
            && !dropdown_value_is_allowed(&val, spec.values)
        {
            built.warnings.push(format!(
                "Invalid value {} for {tool}_{} (expected one of {:?}). \
                 Falling back to default {}.",
                val.repr(),
                spec.name,
                spec.values,
                spec.default.repr()
            ));
            val = spec.default.clone();
        }

        if emit_special_case(spec, &val, extra_tokens, &mut args) {
            continue;
        }
        emit_general(spec, &val, extra_tokens, &mut args);
    }

    args.extend(extra_tokens.iter().cloned());
    built.args = args;
    built
}

/// Upstream dropdown membership: only an exact string match counts
/// (mirrors `val not in allowed_values` for string-valued options).
fn dropdown_value_is_allowed(val: &OptionValue, values: &[&str]) -> bool {
    match val {
        OptionValue::Str(s) => values.contains(&s.as_ref()),
        _ => false,
    }
}

/// Emit a tool-specific special case; returns `true` when handled (the
/// general path is then skipped, mirroring the upstream `continue`s).
fn emit_special_case(
    spec: &OptionSpec,
    val: &OptionValue,
    extra_tokens: &[String],
    args: &mut Vec<String>,
) -> bool {
    match spec.special {
        None => false,
        Some(SpecialCase::AlassSplitPenalty) => {
            if !is_flag_in_extra(&["-p", "--split-penalty", "-l", "--no-split"], extra_tokens) {
                if matches!(val, OptionValue::Int(-1)) {
                    args.push("--no-split".to_string());
                } else if *val != spec.default {
                    let arg = spec
                        .argument
                        .expect("alass split_penalty declares --split-penalty");
                    args.push(arg.to_string());
                    args.push(val.to_string());
                }
            }
            true
        }
        Some(SpecialCase::FfsubsyncAudioTrack) => {
            if !is_flag_in_extra(
                &[
                    "--reference-stream",
                    "--refstream",
                    "--reference-track",
                    "--reftrack",
                ],
                extra_tokens,
            ) {
                if let OptionValue::Int(track) = val {
                    if *track >= 0 {
                        args.push("--reference-stream".to_string());
                        args.push(format!("a:{track}"));
                    }
                }
            }
            true
        }
        Some(SpecialCase::FfsubsyncMaxDuration) => {
            if !is_flag_in_extra(&["--max-duration-seconds"], extra_tokens) {
                if let OptionValue::Int(seconds) = val {
                    if *seconds > 0 {
                        args.push("--max-duration-seconds".to_string());
                        args.push(seconds.to_string());
                    }
                }
            }
            true
        }
        Some(SpecialCase::FfsubsyncPgs) => {
            if !is_flag_in_extra(&["--pgs-ref-stream", "--pgsstream"], extra_tokens)
                && val.is_truthy()
            {
                if let Some(arg) = spec.argument {
                    args.push(arg.to_string());
                }
            }
            true
        }
    }
}

/// Emit an option through the upstream general path: extras override, then
/// non-default values emit their flag (bare for bool defaults, `flag value`
/// otherwise).
fn emit_general(
    spec: &OptionSpec,
    val: &OptionValue,
    extra_tokens: &[String],
    args: &mut Vec<String>,
) {
    // Upstream: `flags_to_check = [arg]` plus the `no_split_argument`.
    let flags_to_check: Vec<&str> = spec
        .argument
        .into_iter()
        .chain(spec.no_split_argument)
        .collect();
    if is_flag_in_extra(&flags_to_check, extra_tokens) {
        return;
    }
    let Some(arg) = spec.argument else {
        return;
    };
    if *val == spec.default {
        return;
    }
    // Upstream: `split_penalty == -1` emits its `no_split_argument` when the
    // option reaches the general path (dead for the current tools, kept for
    // exact parity with future tool tables such as lapse).
    if spec.name == "split_penalty" && matches!(val, OptionValue::Int(-1)) {
        if let Some(no_split) = spec.no_split_argument {
            args.push(no_split.to_string());
        }
        return;
    }
    if matches!(spec.default, OptionValue::Bool(_)) {
        args.push(arg.to_string());
    } else {
        args.push(arg.to_string());
        args.push(val.to_string());
    }
}

/// Build the `alass` option arguments.
#[must_use]
pub fn build_alass_args(opts: &AlassOptions, extra_tokens: &[String]) -> BuiltArgs {
    build_tool_args(
        "alass",
        ALASS_SPECS,
        |name| opts.resolve(name),
        extra_tokens,
    )
}

/// Build the `ffsubsync` option arguments.
#[must_use]
pub fn build_ffsubsync_args(opts: &FfsubsyncOptions, extra_tokens: &[String]) -> BuiltArgs {
    build_tool_args(
        "ffsubsync",
        FFSUBSYNC_SPECS,
        |name| opts.resolve(name),
        extra_tokens,
    )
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
    fn spec_tables_match_resolved_defaults() {
        // Every spec default must equal the value the default options struct
        // resolves (upstream `config.get(..., default)` with a fresh config).
        let alass = AlassOptions::default();
        for spec in ALASS_SPECS {
            let resolved = alass
                .resolve(spec.name)
                .unwrap_or_else(|| spec.default.clone());
            assert_eq!(resolved, spec.default, "alass spec {}", spec.name);
        }
        let ffsubsync = FfsubsyncOptions::default();
        for spec in FFSUBSYNC_SPECS {
            let resolved = ffsubsync
                .resolve(spec.name)
                .unwrap_or_else(|| spec.default.clone());
            assert_eq!(resolved, spec.default, "ffsubsync spec {}", spec.name);
        }
    }

    #[test]
    fn alass_resolver_covers_every_option_except_gui_only() {
        let alass = AlassOptions::default();
        for spec in ALASS_SPECS {
            let resolved = alass.resolve(spec.name);
            if spec.name == "check_video_for_subtitles" {
                assert!(resolved.is_none(), "GUI-only option must not resolve");
            } else {
                assert!(resolved.is_some(), "missing resolver for {}", spec.name);
            }
        }
        let ffsubsync = FfsubsyncOptions::default();
        for spec in FFSUBSYNC_SPECS {
            assert!(
                ffsubsync.resolve(spec.name).is_some(),
                "missing resolver for {}",
                spec.name
            );
        }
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
    fn speed_optimization_extra_cannot_suppress_builtin() {
        // Upstream quirk preserved: `_is_flag_in_extra` cleans extra tokens by
        // splitting on `=`, so no extra token can equal the flag
        // `--speed-optimization=0`; the built-in flag is always emitted and the
        // extra passes through (duplicated), exactly like upstream.
        let opts = AlassOptions {
            disable_speed_optimization: true,
            ..AlassOptions::default()
        };
        let built = build_alass_args(&opts, &["--speed-optimization=0".to_string()]);
        assert_eq!(
            built.args,
            vec!["--speed-optimization=0", "--speed-optimization=0"]
        );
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
        assert!(
            built
                .args
                .windows(2)
                .any(|w| w == ["--reference-stream", "a:0"])
        );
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
