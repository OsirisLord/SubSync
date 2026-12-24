// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original - linear subtitle retiming for wrong-FPS drift repair

//! Linear subtitle retiming (time scaling) for wrong-FPS drift.
//!
//! Timestamps are multiplied by a factor while preserving each format's syntax,
//! styling, and non-dialogue lines.

use crate::SubtitleError;
use crate::shift::{
    format_ass_time, format_hms_ms, format_ttml_shifted, parse_ass_time, parse_hms_ms,
    parse_ttml_value, ttml_tick_rate,
};
use regex::{Captures, Regex};
use std::sync::OnceLock;
use subsync_core::SubtitleFormat;

/// Compute the time-scaling factor when converting subtitles timed for one
/// frame rate to another.
///
/// For example, a subtitle made for 23.976 fps shown on a 25 fps timeline uses
/// `fps_factor(23.976, 25.0)` which is approximately `0.959`.
pub fn fps_factor(from_fps: f64, to_fps: f64) -> Result<f64, SubtitleError> {
    validate_fps(from_fps, "source")?;
    validate_fps(to_fps, "target")?;
    let factor = from_fps / to_fps;
    validate_factor(factor)
}

fn validate_fps(fps: f64, label: &str) -> Result<(), SubtitleError> {
    if !fps.is_finite() || fps <= 0.0 || fps > 10_000.0 {
        return Err(SubtitleError::Parse(format!(
            "Invalid {label} frame rate: {fps} (expected greater than 0 and at most 10000)"
        )));
    }
    Ok(())
}

/// Validate a linear retime factor.
pub fn validate_factor(factor: f64) -> Result<f64, SubtitleError> {
    if !factor.is_finite() || factor <= 0.0 || factor > 10_000.0 {
        return Err(SubtitleError::Parse(format!(
            "Invalid retime factor: {factor} (expected greater than 0 and at most 10000)"
        )));
    }
    Ok(factor)
}

/// Scale a millisecond timestamp by `factor`, saturating instead of panicking.
#[must_use]
pub fn scale_ms(ms: i64, factor: f64) -> i64 {
    let scaled = (ms.max(0) as f64 * factor).round();
    if !scaled.is_finite() || scaled <= 0.0 {
        0
    } else if scaled >= i64::MAX as f64 {
        i64::MAX
    } else {
        scaled as i64
    }
}

/// Scale every timestamp in subtitle `text` by `factor`, preserving format syntax.
pub fn retime_subtitle_text(
    text: &str,
    format: SubtitleFormat,
    factor: f64,
) -> Result<String, SubtitleError> {
    let factor = validate_factor(factor)?;
    match format {
        SubtitleFormat::Srt => Ok(retime_arrow_times(text, factor, ',')),
        SubtitleFormat::Vtt => Ok(retime_arrow_times(text, factor, '.')),
        SubtitleFormat::Ass | SubtitleFormat::Ssa => Ok(retime_ass(text, factor)),
        SubtitleFormat::Sub => Ok(retime_microdvd(text, factor)),
        SubtitleFormat::Ttml | SubtitleFormat::Dfxp | SubtitleFormat::Itt => {
            Ok(retime_ttml_times(text, factor))
        }
        SubtitleFormat::Sbv => Ok(retime_sbv(text, factor)),
        SubtitleFormat::Stl => Ok(retime_stl(text, factor)),
        SubtitleFormat::Smi => Ok(retime_smi(text, factor)),
    }
}

fn retime_arrow_times(text: &str, factor: f64, sep: char) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d+:\d{2}(?::\d{2})?[.,]\d{1,3})(\s*-->\s*)(\d+:\d{2}(?::\d{2})?[.,]\d{1,3})")
            .expect("valid arrow regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = scale_ms(parse_hms_ms(&caps[1]).unwrap_or(0), factor);
        let end = scale_ms(parse_hms_ms(&caps[3]).unwrap_or(0), factor);
        format!(
            "{}{}{}",
            format_hms_ms(start, sep),
            &caps[2],
            format_hms_ms(end, sep)
        )
    })
    .into_owned()
}

fn retime_ass(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d{1,3}:\d{2}:\d{2}\.\d{2,3}),(\d{1,3}:\d{2}:\d{2}\.\d{2,3})")
            .expect("valid ass regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = scale_ms(parse_ass_time(&caps[1]).unwrap_or(0), factor);
        let end = scale_ms(parse_ass_time(&caps[2]).unwrap_or(0), factor);
        format!("{},{}", format_ass_time(start), format_ass_time(end))
    })
    .into_owned()
}

fn retime_microdvd(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\{(\d+)\}\{(\d+)\}(.*)$").expect("valid sub regex"));
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(caps) = re.captures(trimmed)
            && let (Ok(start), Ok(end)) = (caps[1].parse::<i64>(), caps[2].parse::<i64>())
        {
            let new_start = scale_ms(start, factor);
            let new_end = scale_ms(end, factor);
            out.push(format!("{{{new_start}}}{{{new_end}}}{}", &caps[3]));
        } else {
            out.push(line.to_string());
        }
    }
    let mut joined = out.join("\n");
    if text.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

fn retime_sbv(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d+:\d{2}:\d{2}\.\d{3}),\s*(\d+:\d{2}:\d{2}\.\d{3})")
            .expect("valid sbv regex")
    });
    let format_sbv = |total_ms: i64| -> String {
        let clamped = total_ms.max(0);
        let h = clamped / 3_600_000;
        let m = (clamped % 3_600_000) / 60_000;
        let s = (clamped % 60_000) / 1_000;
        let ms = clamped % 1_000;
        format!("{h}:{m:02}:{s:02}.{ms:03}")
    };
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = scale_ms(parse_hms_ms(&caps[1]).unwrap_or(0), factor);
        let end = scale_ms(parse_hms_ms(&caps[2]).unwrap_or(0), factor);
        format!("{},{}", format_sbv(start), format_sbv(end))
    })
    .into_owned()
}

fn retime_stl(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d{1,2}:\d{2}:\d{2}:\d{2})\s*,\s*(\d{1,2}:\d{2}:\d{2}:\d{2})(.*)")
            .expect("valid stl regex")
    });
    let parse = |value: &str| -> i64 {
        let parts: Vec<&str> = value.split(':').collect();
        if parts.len() != 4 {
            return 0;
        }
        let (Ok(h), Ok(m), Ok(s), Ok(f)) = (
            parts[0].parse::<i64>(),
            parts[1].parse::<i64>(),
            parts[2].parse::<i64>(),
            parts[3].parse::<i64>(),
        ) else {
            return 0;
        };
        h.saturating_mul(3_600_000)
            .saturating_add(m.saturating_mul(60_000))
            .saturating_add(s.saturating_mul(1_000))
            .saturating_add(f.saturating_mul(40))
    };
    let format = |total_ms: i64| -> String {
        let clamped = total_ms.max(0);
        let h = clamped / 3_600_000;
        let m = (clamped % 3_600_000) / 60_000;
        let s = (clamped % 60_000) / 1_000;
        let f = (clamped % 1_000) / 40;
        format!("{h:02}:{m:02}:{s:02}:{f:02}")
    };
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = scale_ms(parse(&caps[1]), factor);
        let end = scale_ms(parse(&caps[2]), factor);
        format!("{} , {}{}", format(start), format(end), &caps[3])
    })
    .into_owned()
}

fn retime_smi(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"(?i)<SYNC\s+Start=(\d+)").expect("valid smi sync regex"));
    re.replace_all(text, |caps: &Captures<'_>| {
        let start: i64 = caps[1].parse().unwrap_or(0);
        format!("<SYNC Start={}>", scale_ms(start, factor))
    })
    .into_owned()
}

fn retime_ttml_times(text: &str, factor: f64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE
        .get_or_init(|| Regex::new(r#"\b(begin|end)="([^"]+)""#).expect("valid ttml retime regex"));
    let tick_rate = ttml_tick_rate(text);
    re.replace_all(text, |caps: &Captures<'_>| {
        let original = &caps[2];
        let Some(ms) = parse_ttml_value(original, tick_rate) else {
            return caps[0].to_string();
        };
        let scaled = scale_ms(ms, factor);
        format!(
            "{}=\"{}\"",
            &caps[1],
            format_ttml_shifted(original, scaled, tick_rate)
        )
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fps_factor_matches_common_rate_conversions() {
        let f = fps_factor(23.976, 25.0).unwrap();
        assert!((f - 0.95904).abs() < 0.0001);
        let g = fps_factor(25.0, 23.976).unwrap();
        assert!((g - 1.04271).abs() < 0.0001);
    }

    #[test]
    fn rejects_invalid_factors_and_fps() {
        assert!(fps_factor(0.0, 25.0).is_err());
        assert!(fps_factor(23.976, f64::NAN).is_err());
        assert!(validate_factor(-1.0).is_err());
        assert!(validate_factor(f64::INFINITY).is_err());
    }

    #[test]
    fn retimes_srt_and_vtt_proportionally() {
        let srt = "1\n00:00:10,000 --> 00:00:20,000\nHello\n";
        let out = retime_subtitle_text(srt, SubtitleFormat::Srt, 0.8).unwrap();
        assert!(out.contains("00:00:08,000 --> 00:00:16,000"));

        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n";
        let out = retime_subtitle_text(vtt, SubtitleFormat::Vtt, 2.0).unwrap();
        assert!(out.contains("00:00:02.000 --> 00:00:04.000"));
    }

    #[test]
    fn retimes_ass_microdvd_sbv_stl_smi_and_ttml() {
        let ass = include_str!("../../../tests/fixtures/sample.ass");
        let out = retime_subtitle_text(ass, SubtitleFormat::Ass, 0.5).unwrap();
        assert!(out.contains("0:00:00.50,0:00:02.25"));

        let sub = "{1}{1}25.000\n{25}{75}Hello\n";
        let out = retime_subtitle_text(sub, SubtitleFormat::Sub, 2.0).unwrap();
        assert!(out.contains("{50}{150}Hello"));

        let sbv = "0:00:01.000,0:00:04.000\nHi\n";
        let out = retime_subtitle_text(sbv, SubtitleFormat::Sbv, 2.0).unwrap();
        assert!(out.contains("0:00:02.000,0:00:08.000"));

        let stl = "00:00:01:00,00:00:04:00,Hello\n";
        let out = retime_subtitle_text(stl, SubtitleFormat::Stl, 2.0).unwrap();
        assert!(out.contains("00:00:02:00 , 00:00:08:00,Hello"));

        let smi = "<SAMI><BODY><SYNC Start=1000><P>Hi</P></SYNC></BODY></SAMI>";
        let out = retime_subtitle_text(smi, SubtitleFormat::Smi, 2.0).unwrap();
        assert!(out.contains("<SYNC Start=2000>"));

        let dfxp = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="00:00:03.000" end="00:00:04.500">Line</p></div></body></tt>"#;
        let out = retime_subtitle_text(dfxp, SubtitleFormat::Dfxp, 2.0).unwrap();
        assert!(out.contains("begin=\"00:00:06.000\""));
        assert!(out.contains("end=\"00:00:09.000\""));
    }

    #[test]
    fn extreme_factors_saturate_without_panicking() {
        let srt = "1\n00:00:10,000 --> 00:00:20,000\nHello\n";
        let out = retime_subtitle_text(srt, SubtitleFormat::Srt, 10_000.0).unwrap();
        assert!(out.contains("-->"));
    }

    #[test]
    fn fps_drift_is_reversible_round_trip() {
        let srt = "1\n00:01:00,000 --> 00:01:05,000\nLine\n";
        let down =
            retime_subtitle_text(srt, SubtitleFormat::Srt, fps_factor(23.976, 25.0).unwrap())
                .unwrap();
        let up = retime_subtitle_text(
            &down,
            SubtitleFormat::Srt,
            fps_factor(25.0, 23.976).unwrap(),
        )
        .unwrap();
        // Round-trip is within a few milliseconds due to rounding at each step.
        assert!(up.contains("00:01:00,0"));
    }
}
