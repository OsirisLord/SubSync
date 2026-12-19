// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/subtitle_converter.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure-Rust subtitle format conversion to SRT and parsed cue representation.

use crate::shift::{format_hms_ms, parse_ass_time, parse_hms_ms};
use crate::SubtitleError;
use autosubsync_core::SubtitleFormat;
use regex::Regex;
use std::sync::OnceLock;

/// Normalized subtitle cue in milliseconds (shared by converters & sync engines).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// Convert subtitle text from `format` into SRT text.
pub fn convert_to_srt(text: &str, format: SubtitleFormat) -> Result<String, SubtitleError> {
    let cues = parse_cues(text, format)?;
    Ok(render_srt(&cues))
}

/// Parse subtitle text into a sequence of [`SubtitleCue`] spans.
pub fn parse_cues(text: &str, format: SubtitleFormat) -> Result<Vec<SubtitleCue>, SubtitleError> {
    match format {
        SubtitleFormat::Srt | SubtitleFormat::Vtt => Ok(parse_arrow_cues(text)),
        SubtitleFormat::Ass | SubtitleFormat::Ssa => Ok(parse_ass_cues(text)),
        SubtitleFormat::Sub => Ok(parse_microdvd_cues(text)),
        SubtitleFormat::Ttml | SubtitleFormat::Dfxp | SubtitleFormat::Itt => parse_ttml_cues(text),
        other => Err(SubtitleError::UnsupportedFormat(
            other.extension().to_string(),
        )),
    }
}

/// Render cues to canonical SRT format with `\n` line endings.
#[must_use]
pub fn render_srt(cues: &[SubtitleCue]) -> String {
    let mut out = String::new();
    for (idx, cue) in cues.iter().enumerate() {
        out.push_str(&format!(
            "{}\n{} --> {}\n{}\n\n",
            idx + 1,
            format_hms_ms(cue.start_ms, ','),
            format_hms_ms(cue.end_ms, ','),
            cue.text.trim()
        ));
    }
    out
}

fn parse_arrow_cues(text: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        let Some(ts_pos) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let ts_line = lines[ts_pos];
        let Some((left, right)) = ts_line.split_once("-->") else {
            continue;
        };
        let right_clean = right.split_whitespace().next().unwrap_or(right);
        if let (Some(start_ms), Some(end_ms)) = (parse_hms_ms(left), parse_hms_ms(right_clean)) {
            let body = lines[ts_pos + 1..].join("\n");
            if !body.trim().is_empty() {
                cues.push(SubtitleCue {
                    start_ms,
                    end_ms,
                    text: body,
                });
            }
        }
    }
    cues
}

fn strip_ass_overrides(text: &str) -> String {
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"\{[^}]*\}").expect("valid ass tag regex"));
    let without_tags = tag_re.replace_all(text, "");
    without_tags
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ")
}

fn parse_ass_cues(text: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("Dialogue:") {
            continue;
        }
        let rest = trimmed.trim_start_matches("Dialogue:").trim_start();
        let fields: Vec<&str> = rest.splitn(10, ',').collect();
        if fields.len() < 10 {
            continue;
        }
        if let (Some(start_ms), Some(end_ms)) =
            (parse_ass_time(fields[1]), parse_ass_time(fields[2]))
        {
            let body = strip_ass_overrides(fields[9]);
            if !body.trim().is_empty() {
                cues.push(SubtitleCue {
                    start_ms,
                    end_ms,
                    text: body,
                });
            }
        }
    }
    cues
}

fn parse_microdvd_cues(text: &str) -> Vec<SubtitleCue> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"^\{(\d+)\}\{(\d+)\}(.*)$").expect("valid sub regex"));
    let mut fps = 23.976_f64;
    let mut cues = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let Some(caps) = re.captures(line.trim()) else {
            continue;
        };
        let start_f: i64 = caps[1].parse().unwrap_or(0);
        let end_f: i64 = caps[2].parse().unwrap_or(0);
        let body = &caps[3];
        if idx == 0 && start_f == end_f && (start_f == 0 || start_f == 1) {
            if let Ok(parsed) = body.trim().parse::<f64>() {
                if parsed > 0.0 {
                    fps = parsed;
                    continue;
                }
            }
        }
        let start_ms = (start_f as f64 * 1000.0 / fps).round() as i64;
        let end_ms = (end_f as f64 * 1000.0 / fps).round() as i64;
        cues.push(SubtitleCue {
            start_ms,
            end_ms,
            text: body.replace('|', "\n"),
        });
    }
    cues
}

fn parse_ttml_time(val: &str) -> Option<i64> {
    let v = val.trim();
    if let Some(num) = v.strip_suffix("ms") {
        return num.trim().parse::<f64>().ok().map(|x| x.round() as i64);
    }
    if let Some(num) = v.strip_suffix('s') {
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .map(|x| (x * 1000.0).round() as i64);
    }
    if let Some(num) = v.strip_suffix('t') {
        // Default TTML tickRate = 10_000_000 ticks/sec.
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .map(|x| (x / 10_000.0).round() as i64);
    }
    parse_hms_ms(v)
}

fn parse_ttml_cues(text: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let doc = roxmltree::Document::parse(text)
        .map_err(|e| SubtitleError::Parse(format!("Invalid TTML/DFXP XML: {e}")))?;
    let mut cues = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let Some(begin) = node.attribute("begin").and_then(parse_ttml_time) else {
            continue;
        };
        let end = node
            .attribute("end")
            .and_then(parse_ttml_time)
            .or_else(|| {
                node.attribute("dur")
                    .and_then(parse_ttml_time)
                    .map(|d| begin + d)
            })
            .unwrap_or(begin + 2000);
        let mut body = String::new();
        for child in node.descendants() {
            if child.is_text() {
                if let Some(t) = child.text() {
                    body.push_str(t);
                }
            } else if child.is_element() && child.tag_name().name() == "br" {
                body.push('\n');
            }
        }
        let cleaned = body.trim().to_string();
        if !cleaned.is_empty() {
            cues.push(SubtitleCue {
                start_ms: begin,
                end_ms: end,
                text: cleaned,
            });
        }
    }
    Ok(cues)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_ass_skipping_comments_and_override_tags() {
        let src = include_str!("../../../tests/fixtures/sample.ass");
        let srt = convert_to_srt(src, SubtitleFormat::Ass).unwrap();
        assert!(!srt.contains("Skip this comment"));
        assert!(!srt.contains("\\i1"));
        assert!(srt.contains("00:00:01,000 --> 00:00:04,500"));
        assert!(srt.contains("Italic line\nNext line"));
    }

    #[test]
    fn converts_microdvd_respecting_fps_header() {
        let src = include_str!("../../../tests/fixtures/sample_microdvd.sub");
        let srt = convert_to_srt(src, SubtitleFormat::Sub).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:04,000"));
        assert!(srt.contains("First line\nSecond line"));
    }

    #[test]
    fn converts_vtt_short_and_long_timestamps() {
        let src = include_str!("../../../tests/fixtures/sample.vtt");
        let srt = convert_to_srt(src, SubtitleFormat::Vtt).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:04,500"));
        assert!(srt.contains("01:02:03,456 --> 01:02:06,789"));
    }

    #[test]
    fn converts_ttml_clock_ms_and_ticks() {
        let xml = r#"<tt><body><div>
            <p begin="00:00:01.000" end="00:00:03.500">Clock</p>
            <p begin="5000ms" end="7500ms">Millis</p>
            <p begin="100000000t" end="120000000t">Ticks</p>
        </div></body></tt>"#;
        let srt = convert_to_srt(xml, SubtitleFormat::Ttml).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:03,500\nClock"));
        assert!(srt.contains("00:00:05,000 --> 00:00:07,500\nMillis"));
        assert!(srt.contains("00:00:10,000 --> 00:00:12,000\nTicks"));
    }
}
