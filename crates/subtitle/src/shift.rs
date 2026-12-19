// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/sync_manual.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure-Rust millisecond subtitle shifting across SRT, VTT (short & long), MicroDVD `.sub`, ASS/SSA, and TTML/DFXP.

use crate::SubtitleError;
use autosubsync_core::SubtitleFormat;
use regex::{Captures, Regex};
use std::sync::OnceLock;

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

/// Parse SRT/VTT timestamp (`HH:MM:SS,mmm`, `HH:MM:SS.mmm`, or short VTT `MM:SS.mmm`).
#[must_use]
pub fn parse_hms_ms(s: &str) -> Option<i64> {
    let normalized = s.trim().replace(',', ".");
    let (main, ms_part) = match normalized.split_once('.') {
        Some((a, b)) => (a, b),
        None => (normalized.as_str(), "0"),
    };
    let ms_str = format!("{:0<3}", &ms_part[..ms_part.len().min(3)]);
    let ms: i64 = ms_str.parse().ok()?;
    let parts: Vec<&str> = main.split(':').collect();
    match parts.as_slice() {
        [h, m, sec] => {
            let h: i64 = h.parse().ok()?;
            let m: i64 = m.parse().ok()?;
            let sec: i64 = sec.parse().ok()?;
            Some(h * 3_600_000 + m * 60_000 + sec * 1_000 + ms)
        }
        [m, sec] => {
            let m: i64 = m.parse().ok()?;
            let sec: i64 = sec.parse().ok()?;
            Some(m * 60_000 + sec * 1_000 + ms)
        }
        _ => None,
    }
}

/// Parse ASS/SSA timestamp `H:MM:SS.cc`.
#[must_use]
pub fn parse_ass_time(s: &str) -> Option<i64> {
    let (main, cs_part) = s.trim().split_once('.')?;
    let mut parts = main.split(':');
    let h: i64 = parts.next()?.parse().ok()?;
    let m: i64 = parts.next()?.parse().ok()?;
    let sec: i64 = parts.next()?.parse().ok()?;
    let cs: i64 = format!("{:0<2}", &cs_part[..cs_part.len().min(2)])
        .parse()
        .ok()?;
    Some(h * 3_600_000 + m * 60_000 + sec * 1_000 + cs * 10)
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
            Ok(shift_ttml_clock_times(text, offset_ms))
        }
        SubtitleFormat::Sbv => Ok(shift_sbv(text, offset_ms)),
        other => Err(SubtitleError::UnsupportedFormat(
            other.extension().to_string(),
        )),
    }
}

fn shift_arrow_times(text: &str, offset_ms: i64, sep: char) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(\d{1,2}:\d{2}(?::\d{2})?[.,]\d{1,3})(\s*-->\s*)(\d{1,2}:\d{2}(?::\d{2})?[.,]\d{1,3})")
            .expect("valid arrow regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_hms_ms(&caps[1]).unwrap_or(0) + offset_ms;
        let end = parse_hms_ms(&caps[3]).unwrap_or(0) + offset_ms;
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
        Regex::new(r"(?m)^((?:Dialogue|Comment):[^,]*,)(\d+:\d{2}:\d{2}\.\d{2})(,)(\d+:\d{2}:\d{2}\.\d{2})")
            .expect("valid ass regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_ass_time(&caps[2]).unwrap_or(0) + offset_ms;
        let end = parse_ass_time(&caps[4]).unwrap_or(0) + offset_ms;
        format!(
            "{}{}{}{}",
            &caps[1],
            format_ass_time(start),
            &caps[3],
            format_ass_time(end)
        )
    })
    .into_owned()
}

fn shift_microdvd(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\{(\d+)\}\{(\d+)\}(.*)$").expect("valid sub regex"));

    let mut fps = 23.976_f64;
    let mut out = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if let Some(caps) = re.captures(line) {
            let start: i64 = caps[1].parse().unwrap_or(0);
            let end: i64 = caps[2].parse().unwrap_or(0);
            let body = &caps[3];
            // First line "{1}{1}25.000" specifies framerate header.
            if idx == 0 && start == end && (start == 0 || start == 1) {
                if let Ok(parsed_fps) = body.trim().parse::<f64>() {
                    if parsed_fps > 0.0 {
                        fps = parsed_fps;
                    }
                    out.push(line.to_string());
                    continue;
                }
            }
            let frame_delta = (offset_ms as f64 * fps / 1000.0).round() as i64;
            let new_start = (start + frame_delta).max(0);
            let new_end = (end + frame_delta).max(0);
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

fn shift_ttml_clock_times(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r#"(begin|end)="(\d{1,2}:\d{2}:\d{2}[.,]\d{1,3})""#).expect("valid ttml regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let shifted = parse_hms_ms(&caps[2]).unwrap_or(0) + offset_ms;
        format!("{}=\"{}\"", &caps[1], format_hms_ms(shifted, '.'))
    })
    .into_owned()
}

fn shift_sbv(text: &str, offset_ms: i64) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"(?m)^(\d+:\d{2}:\d{2}\.\d{3}),(\d+:\d{2}:\d{2}\.\d{3})$")
            .expect("valid sbv regex")
    });
    re.replace_all(text, |caps: &Captures<'_>| {
        let start = parse_hms_ms(&caps[1]).unwrap_or(0) + offset_ms;
        let end = parse_hms_ms(&caps[2]).unwrap_or(0) + offset_ms;
        format!("{},{}", format_hms_ms(start, '.'), format_hms_ms(end, '.'))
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
        let src = include_str!("../../../tests/fixtures/sample.vtt");
        let shifted = shift_subtitle_text(src, SubtitleFormat::Vtt, 2000).unwrap();
        assert!(shifted.contains("00:00:03.000 --> 00:00:06.500"));
        assert!(shifted.contains("01:02:05.456 --> 01:02:08.789"));
    }

    #[test]
    fn shifts_microdvd_frames_using_header_fps() {
        let src = include_str!("../../../tests/fixtures/sample_microdvd.sub");
        // At 25.000 fps, +1000 ms == +25 frames.
        let shifted = shift_subtitle_text(src, SubtitleFormat::Sub, 1000).unwrap();
        assert!(shifted.contains("{1}{1}25.000"));
        assert!(shifted.contains("{50}{125}First line|Second line"));
        assert!(shifted.contains("{175}{275}Another cue"));
    }

    #[test]
    fn shifts_ass_dialogue_timestamps() {
        let src = include_str!("../../../tests/fixtures/sample.ass");
        let shifted = shift_subtitle_text(src, SubtitleFormat::Ass, 1250).unwrap();
        assert!(shifted.contains("Dialogue: 0,0:00:02.25,0:00:05.75,Default"));
    }

    proptest! {
        #[test]
        fn format_parse_hms_roundtrip(ms in 0i64..359_999_999i64) {
            let formatted = format_hms_ms(ms, ',');
            prop_assert_eq!(parse_hms_ms(&formatted), Some(ms));
        }
    }
}
