// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/sync_manual.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure-Rust millisecond subtitle shifting across SRT, VTT (short & long), `MicroDVD` `.sub`, ASS/SSA,
//! TTML/DFXP/ITT, SBV, STL, and SMI.

use crate::SubtitleError;
use regex::{Captures, Regex};
use std::sync::OnceLock;
use subsync_core::SubtitleFormat;

/// Format milliseconds as `HH:MM:SS,mmm` (SRT) or `HH:MM:SS.mmm` (VTT).
#[must_use]
pub fn format_hms_ms(total_ms: i64, sep: char) -> String {
    let clamped = total_ms.max(0);
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1_000;
    let ms = clamped % 1_000;
    format!("{h:02}:{m:02}:{s:02}{sep}{ms:03}")
}

/// Format milliseconds as ASS/SSA `H:MM:SS.cc` (centiseconds).
#[must_use]
pub fn format_ass_time(total_ms: i64) -> String {
    let clamped = total_ms.max(0);
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1_000;
    let cs = (clamped % 1_000) / 10;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

/// Combine timestamp components into milliseconds using checked arithmetic.
///
/// Returns `None` when any component is negative or the total would overflow
/// `i64`, so malformed/crafted subtitles can never panic the parser.
fn checked_ms(hours: i64, minutes: i64, seconds: i64, millis: i64) -> Option<i64> {
    if hours < 0 || minutes < 0 || seconds < 0 || millis < 0 {
        return None;
    }
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)
}

/// Parse SRT/VTT timestamp (`HH:MM:SS,mmm`, `HH:MM:SS.mmm`, or short VTT `MM:SS.mmm`).
#[must_use]
pub fn parse_hms_ms(s: &str) -> Option<i64> {
    let normalized = s.trim().replace(',', ".");
    let (main, ms_part) = match normalized.split_once('.') {
        Some((a, b)) => (a, b),
        None => (normalized.as_str(), "0"),
    };
    if !ms_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms_str: String = format!("{:0<3}", &ms_part[..ms_part.len().min(3)]);
    let ms: i64 = ms_str.parse().ok()?;
    let parts: Vec<&str> = main.split(':').collect();
    match parts.as_slice() {
        [h, m, sec] => {
            let h: i64 = h.parse().ok()?;
            let m: i64 = m.parse().ok()?;
            let sec: i64 = sec.parse().ok()?;
            checked_ms(h, m, sec, ms)
        }
        [m, sec] => {
            let m: i64 = m.parse().ok()?;
            let sec: i64 = sec.parse().ok()?;
            checked_ms(0, m, sec, ms)
        }
        _ => None,
    }
}

/// Parse ASS/SSA timestamp `H:MM:SS.cc`.
#[must_use]
pub fn parse_ass_time(s: &str) -> Option<i64> {
    let normalized = s.trim().replace(',', ".");
    let (main, frac_part) = match normalized.split_once('.') {
        Some((a, b)) => (a, b),
        None => (normalized.as_str(), "0"),
    };
    if !frac_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut parts = main.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let sec: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let ms = match frac_part.len() {
        0 => 0,
        1 => frac_part.parse::<i64>().ok()? * 100,
        2 => frac_part.parse::<i64>().ok()? * 10,
        _ => {
            // Three or more digits: keep millisecond precision (first three digits).
            frac_part[..3].parse::<i64>().ok()?
        }
    };
    checked_ms(h, m, sec, ms)
}

/// Shift subtitle content by `offset_ms` milliseconds.
pub fn shift_subtitle_text(
    text: &str,
    format: SubtitleFormat,
    offset_ms: i64,
) -> Result<String, SubtitleError> {
    match format {
        SubtitleFormat::Srt => Ok(shift_arrow_times(text, offset_ms, ',')),
        SubtitleFormat::Vtt => Ok(shift_arrow_times(text, offset_ms, '.')),
        SubtitleFormat::Ass | SubtitleFormat::Ssa => Ok(shift_ass(text, offset_ms)),
        SubtitleFormat::Sub => Ok(shift_microdvd(text, offset_ms)),
        SubtitleFormat::Ttml | SubtitleFormat::Dfxp | SubtitleFormat::Itt => {
            Ok(shift_ttml_times(text, offset_ms))
        }
        SubtitleFormat::Sbv => Ok(shift_sbv(text, offset_ms)),
        SubtitleFormat::Stl => Ok(shift_stl(text, offset_ms)),
        SubtitleFormat::Smi => Ok(shift_smi(text, offset_ms)),
    }
}

fn shift_arrow_times(text: &str, offset_ms: i64, sep: char) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d+:\d{2}(?::\d{2})?[.,]\d{1,3})(\s*-->\s*)(\d+:\d{2}(?::\d{2})?[.,]\d{1,3})")
            .expect("valid arrow regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_hms_ms(&caps[1])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        let end = parse_hms_ms(&caps[3])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        format!(
            "{}{}{}",
            format_hms_ms(start, sep),
            &caps[2],
            format_hms_ms(end, sep)
        )
    })
    .into_owned()
}

fn shift_ass(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d{1,3}:\d{2}:\d{2}\.\d{2,3}),(\d{1,3}:\d{2}:\d{2}\.\d{2,3})")
            .expect("valid ass regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_ass_time(&caps[1])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        let end = parse_ass_time(&caps[2])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        format!("{},{}", format_ass_time(start), format_ass_time(end))
    })
    .into_owned()
}

fn microdvd_header_fps(text: &str) -> Option<f64> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^\{[01]\}\{[01]\}(\d+(?:\.\d+)?)\s*$").expect("valid microdvd header regex")
    });
    for line in text.lines() {
        if let Some(caps) = re.captures(line.trim())
            && let Ok(fps) = caps[1].parse::<f64>()
            && fps.is_finite()
            && fps > 0.0
            && fps <= 10_000.0
        {
            return Some(fps);
        }
    }
    None
}

fn shift_microdvd(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    static HEADER_RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\{(\d+)\}\{(\d+)\}(.*)$").expect("valid sub regex"));
    let header_re = HEADER_RE.get_or_init(|| {
        Regex::new(r"^\{[01]\}\{[01]\}(\d+(?:\.\d+)?)\s*$").expect("valid microdvd header regex")
    });

    let fps = microdvd_header_fps(text).unwrap_or(23.976);
    let frame_delta = (offset_ms as f64 * fps / 1000.0).round() as i64;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if header_re.is_match(trimmed) {
            out.push(line.to_string());
            continue;
        }
        if let Some(caps) = re.captures(trimmed)
            && let (Ok(start), Ok(end)) = (caps[1].parse::<i64>(), caps[2].parse::<i64>())
        {
            let body = &caps[3];
            let new_start = start.saturating_add(frame_delta).max(0);
            let new_end = end.saturating_add(frame_delta).max(0);
            out.push(format!("{{{new_start}}}{{{new_end}}}{body}"));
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

fn shift_sbv(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d+:\d{2}:\d{2}\.\d{3}),\s*(\d+:\d{2}:\d{2}\.\d{3})")
            .expect("valid sbv regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_hms_ms(&caps[1])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        let end = parse_hms_ms(&caps[2])
            .unwrap_or(0)
            .saturating_add(offset_ms);
        format!("{},{}", format_sbv_time(start), format_sbv_time(end))
    })
    .into_owned()
}

fn format_sbv_time(total_ms: i64) -> String {
    let clamped = total_ms.max(0);
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1_000;
    let ms = clamped % 1_000;
    format!("{h}:{m:02}:{s:02}.{ms:03}")
}

fn shift_stl(text: &str, offset_ms: i64) -> String {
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
        checked_ms(h, m, s, f.saturating_mul(40)).unwrap_or(0)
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
        let start = parse(&caps[1]).saturating_add(offset_ms).max(0);
        let end = parse(&caps[2]).saturating_add(offset_ms).max(0);
        format!("{} , {}{}", format(start), format(end), &caps[3])
    })
    .into_owned()
}

fn shift_smi(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r"(?i)<SYNC\s+Start=(\d+)").expect("valid smi sync regex"));
    re.replace_all(text, |caps: &Captures<'_>| {
        let start: i64 = caps[1].parse().unwrap_or(0);
        format!("<SYNC Start={}>", start.saturating_add(offset_ms).max(0))
    })
    .into_owned()
}

pub(crate) fn ttml_tick_rate(text: &str) -> f64 {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re =
        RE.get_or_init(|| Regex::new(r#"tickRate\s*=\s*"([^"]+)""#).expect("valid tickRate regex"));
    re.captures(text)
        .and_then(|c| c[1].trim().parse::<f64>().ok())
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0)
}

/// Convert a finite floating-point millisecond value into a saturated `i64`.
fn f64_ms(value: f64) -> Option<i64> {
    if !value.is_finite() {
        return None;
    }
    Some(value.round() as i64)
}

fn parse_f64_ms(raw: &str, scale: f64) -> Option<i64> {
    let value = raw.trim().parse::<f64>().ok()?;
    f64_ms(value * scale)
}

pub(crate) fn parse_ttml_value(value: &str, tick_rate: f64) -> Option<i64> {
    let v = value.trim();
    if let Some(rest) = v.strip_suffix("ms") {
        return parse_f64_ms(rest, 1.0);
    }
    if let Some(rest) = v.strip_suffix('s') {
        return parse_f64_ms(rest, 1_000.0);
    }
    if let Some(rest) = v.strip_suffix('m') {
        return parse_f64_ms(rest, 60_000.0);
    }
    if let Some(rest) = v.strip_suffix('h') {
        return parse_f64_ms(rest, 3_600_000.0);
    }
    if let Some(rest) = v.strip_suffix('t') {
        let ticks = rest.trim().parse::<f64>().ok()?;
        return f64_ms(ticks * 1_000.0 / tick_rate);
    }
    if v.matches(':').count() == 3 {
        let parts: Vec<&str> = v.split(':').collect();
        if parts.len() == 4 {
            let h: i64 = parts[0].parse().ok()?;
            let m: i64 = parts[1].parse().ok()?;
            let s: i64 = parts[2].parse().ok()?;
            let frames: f64 = parts[3].parse().ok()?;
            let frame_ms = f64_ms(frames / 25.0 * 1000.0)?;
            return checked_ms(h, m, s, frame_ms);
        }
    }
    if v.contains(':') {
        return parse_hms_ms(v);
    }
    parse_f64_ms(v, 1_000.0)
}

fn format_seconds_trimmed(ms: i64) -> String {
    let seconds = ms.max(0) as f64 / 1000.0;
    let text = format!("{seconds:.3}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    trimmed.to_string()
}

pub(crate) fn format_ttml_shifted(original: &str, shifted_ms: i64, tick_rate: f64) -> String {
    let v = original.trim();
    if let Some(rest) = v.strip_suffix("ms")
        && rest.trim().parse::<f64>().is_ok()
    {
        return format!("{}ms", shifted_ms.max(0));
    }
    if let Some(rest) = v.strip_suffix('s')
        && rest.trim().parse::<f64>().is_ok()
    {
        return format!("{}s", format_seconds_trimmed(shifted_ms));
    }
    if let Some(rest) = v.strip_suffix('t')
        && rest.trim().parse::<f64>().is_ok()
    {
        let ticks = (shifted_ms.max(0) as f64 * tick_rate / 1000.0).round() as i64;
        return format!("{ticks}t");
    }
    if let Some(rest) = v.strip_suffix('m')
        && rest.trim().parse::<f64>().is_ok()
    {
        return format!(
            "{}m",
            format_seconds_trimmed(shifted_ms.max(0).saturating_mul(60))
        );
    }
    if let Some(rest) = v.strip_suffix('h')
        && rest.trim().parse::<f64>().is_ok()
    {
        return format!(
            "{}h",
            format_seconds_trimmed(shifted_ms.max(0).saturating_mul(3600))
        );
    }
    if v.matches(':').count() == 3 && !v.contains('.') && !v.contains(',') {
        let clamped = shifted_ms.max(0);
        let h = clamped / 3_600_000;
        let m = (clamped % 3_600_000) / 60_000;
        let s = (clamped % 60_000) / 1_000;
        let frames = ((clamped % 1_000) as f64 / 1000.0 * 25.0).round() as i64;
        return format!("{h:02}:{m:02}:{s:02}:{frames:02}");
    }
    if v.contains(':') {
        return format_hms_ms(shifted_ms, '.');
    }
    // Plain seconds (no suffix) becomes an explicit seconds offset per legacy behavior.
    format!("{}s", format_seconds_trimmed(shifted_ms))
}

fn shift_ttml_times(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE
        .get_or_init(|| Regex::new(r#"\b(begin|end)="([^"]+)""#).expect("valid ttml shift regex"));
    let tick_rate = ttml_tick_rate(text);
    re.replace_all(text, |caps: &Captures<'_>| {
        let original = &caps[2];
        let Some(ms) = parse_ttml_value(original, tick_rate) else {
            return caps[0].to_string();
        };
        let shifted = ms.saturating_add(offset_ms).max(0);
        format!(
            "{}=\"{}\"",
            &caps[1],
            format_ttml_shifted(original, shifted, tick_rate)
        )
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn shifts_srt_positive_and_negative_clamped_to_zero() {
        let src = include_str!("../../../tests/fixtures/sample.srt");
        let plus = shift_subtitle_text(src, SubtitleFormat::Srt, 1500).unwrap();
        assert!(plus.contains("00:00:02,500 --> 00:00:06,000"));
        let minus = shift_subtitle_text(src, SubtitleFormat::Srt, -5000).unwrap();
        assert!(minus.contains("00:00:00,000 --> 00:00:00,000"));
    }

    #[test]
    fn shifts_short_vtt_timestamps() {
        let src = "WEBVTT\n\n00:01.000 --> 00:04.000\nHello\n";
        let shifted = shift_subtitle_text(src, SubtitleFormat::Vtt, 2000).unwrap();
        assert!(shifted.contains("00:00:03.000 --> 00:00:06.000"));
    }

    #[test]
    fn shifts_microdvd_frames_using_header_fps() {
        let src = include_str!("../../../tests/fixtures/sample_microdvd.sub");
        // At 25.000 fps, +1000 ms == +25 frames.
        let shifted = shift_subtitle_text(src, SubtitleFormat::Sub, 1000).unwrap();
        assert!(shifted.contains("{1}{1}25.000"));
        assert!(shifted.contains("{50}{125}First line|Second line"));
        assert!(shifted.contains("{175}{275}Another cue"));

        let src = "{1}{1}25.000\n{25}{75}Hello there\n";
        let shifted = shift_subtitle_text(src, SubtitleFormat::Sub, 2000).unwrap();
        assert_eq!(
            shifted.lines().collect::<Vec<_>>(),
            vec!["{1}{1}25.000", "{75}{125}Hello there"]
        );
    }

    #[test]
    fn shifts_ass_dialogue_timestamps() {
        let src = include_str!("../../../tests/fixtures/sample.ass");
        let shifted = shift_subtitle_text(src, SubtitleFormat::Ass, 1250).unwrap();
        assert!(shifted.contains("Dialogue: 0,0:00:02.25,0:00:05.75,Default"));
    }

    #[test]
    fn shifts_sbv_stl_and_smi() {
        let sbv = "0:00:01.000,0:00:04.000\nHi\n";
        let shifted = shift_subtitle_text(sbv, SubtitleFormat::Sbv, 2000).unwrap();
        assert!(shifted.contains("0:00:03.000,0:00:06.000"));

        let stl = "00:00:01:00,00:00:04:00,Hello\n";
        let shifted = shift_subtitle_text(stl, SubtitleFormat::Stl, 2000).unwrap();
        assert!(shifted.contains("00:00:03:00 , 00:00:06:00,Hello"));

        let smi = "<SAMI><BODY><SYNC Start=1000><P>Hi</P></SYNC></BODY></SAMI>";
        let shifted = shift_subtitle_text(smi, SubtitleFormat::Smi, 1500).unwrap();
        assert!(shifted.contains("<SYNC Start=2500>"));
    }

    #[test]
    fn shifts_ttml_styles_and_clamps_negative() {
        let dfxp = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="00:00:03.000" end="00:00:04.5">Line</p><p begin="00:00:01.000" end="00:00:02.000">Neg</p></div></body></tt>"#;
        let shifted = shift_subtitle_text(dfxp, SubtitleFormat::Dfxp, 2000).unwrap();
        assert!(shifted.contains("begin=\"00:00:05.000\""));
        assert!(shifted.contains("end=\"00:00:06.500\""));
        let negative = shift_subtitle_text(dfxp, SubtitleFormat::Dfxp, -5000).unwrap();
        assert!(negative.contains("begin=\"00:00:00.000\""));
        assert!(negative.contains("end=\"00:00:00.000\""));

        let ticks = r#"<tt xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:tickRate="10000000"><body><div><p begin="10010000t" end="30030000t">Ticks</p><p begin="4500ms" end="5.25s">Offsets</p></div></body></tt>"#;
        let shifted = shift_subtitle_text(ticks, SubtitleFormat::Ttml, 1000).unwrap();
        assert!(shifted.contains("begin=\"20010000t\""));
        assert!(shifted.contains("end=\"40030000t\""));
        assert!(shifted.contains("begin=\"5500ms\""));
        assert!(shifted.contains("end=\"6.25s\""));
    }

    #[test]
    fn malformed_timestamps_and_extreme_offsets_do_not_panic() {
        assert_eq!(parse_hms_ms("999999999999999999:00:00,000"), None);
        // Long fractional parts truncate to the first three digits (ms precision).
        assert_eq!(parse_hms_ms("00:00:00,999999999999999999999"), Some(999));
        assert_eq!(parse_ass_time("999999999999999999:00:00.00"), None);
        assert_eq!(parse_ass_time("1:2:3:4.00"), None);

        // Extreme offsets saturate rather than overflowing in debug or release.
        for offset in [i64::MAX, i64::MIN] {
            let srt = "1\n00:00:01,000 --> 00:00:02,000\nHi\n";
            let shifted = shift_subtitle_text(srt, SubtitleFormat::Srt, offset).unwrap();
            assert!(shifted.contains("-->"));
            let ass = "[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n";
            let shifted = shift_subtitle_text(ass, SubtitleFormat::Ass, offset).unwrap();
            assert!(shifted.contains("Dialogue:"));
            let sbv = "0:00:01.000,0:00:02.000\nHi\n";
            let shifted = shift_subtitle_text(sbv, SubtitleFormat::Sbv, offset).unwrap();
            assert!(shifted.contains(','));
            let stl = "00:00:01:00,00:00:02:00,Hi\n";
            let shifted = shift_subtitle_text(stl, SubtitleFormat::Stl, offset).unwrap();
            assert!(shifted.contains(','));
            let smi = "<SAMI><SYNC Start=9223372036854775807><P>Hi</P></SYNC></SAMI>";
            let shifted = shift_subtitle_text(smi, SubtitleFormat::Smi, offset).unwrap();
            assert!(shifted.contains("<SYNC Start="));
            let sub = "{1}{1}25.000\n{9223372036854775807}{9223372036854775807}Hi\n";
            let shifted = shift_subtitle_text(sub, SubtitleFormat::Sub, offset).unwrap();
            assert!(shifted.contains("Hi"));
            let ttml = r#"<tt xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:tickRate="1000"><body><div><p begin="1e30m" end="1e30h">X</p></div></body></tt>"#;
            let shifted = shift_subtitle_text(ttml, SubtitleFormat::Ttml, offset).unwrap();
            assert!(shifted.contains("begin="));
        }
    }

    proptest! {
        #[test]
        fn format_parse_hms_roundtrip(ms in 0i64..359_999_999i64) {
            let formatted = format_hms_ms(ms, ',');
            prop_assert_eq!(parse_hms_ms(&formatted), Some(ms));
        }

        #[test]
        fn arbitrary_shift_never_panics(text in ".*", offset in any::<i64>()) {
            for format in [
                SubtitleFormat::Srt,
                SubtitleFormat::Vtt,
                SubtitleFormat::Ass,
                SubtitleFormat::Sub,
                SubtitleFormat::Ttml,
                SubtitleFormat::Sbv,
                SubtitleFormat::Stl,
                SubtitleFormat::Smi,
            ] {
                let _ = shift_subtitle_text(&text, format, offset);
            }
        }
    }
}
