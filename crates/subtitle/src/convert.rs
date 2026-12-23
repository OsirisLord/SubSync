// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/subtitle_converter.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Pure-Rust subtitle format conversion to SRT and parsed cue representation.

use crate::SubtitleError;
use crate::shift::{format_hms_ms, parse_hms_ms};
use regex::Regex;
use std::fmt::Write as _;
use std::sync::OnceLock;
use subsync_core::SubtitleFormat;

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
        SubtitleFormat::Srt | SubtitleFormat::Vtt => Ok(parse_arrow_cues(text, format)),
        SubtitleFormat::Ass | SubtitleFormat::Ssa => Ok(parse_ass_cues(text)),
        SubtitleFormat::Sub => Ok(parse_microdvd_cues(text)),
        SubtitleFormat::Sbv => Ok(parse_sbv_cues(text)),
        SubtitleFormat::Stl => Ok(parse_stl_cues(text)),
        SubtitleFormat::Smi => parse_smi_cues(text),
        SubtitleFormat::Ttml | SubtitleFormat::Dfxp | SubtitleFormat::Itt => parse_ttml_cues(text),
    }
}

/// Render cues to canonical SRT format with `\n` line endings.
#[must_use]
pub fn render_srt(cues: &[SubtitleCue]) -> String {
    let mut out = String::new();
    for (idx, cue) in cues.iter().enumerate() {
        // Writing to a `String` cannot fail, so `expect` is justified here.
        write!(
            out,
            "{}\n{} --> {}\n{}\n\n",
            idx + 1,
            format_hms_ms(cue.start_ms, ','),
            format_hms_ms(cue.end_ms, ','),
            cue.text.trim()
        )
        .expect("writing to a String is infallible");
    }
    out
}

fn parse_arrow_cues(text: &str, format: SubtitleFormat) -> Vec<SubtitleCue> {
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
            let body = if format == SubtitleFormat::Vtt {
                strip_disallowed_tags(&body)
            } else {
                body
            };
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

fn strip_disallowed_tags(text: &str) -> String {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"</?[A-Za-z][^>]*>").expect("valid tag regex"));
    re.replace_all(text, |caps: &regex::Captures<'_>| {
        let tag = caps[0]
            .trim_start_matches('<')
            .trim_start_matches('/')
            .trim();
        let name = tag
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(name.as_str(), "b" | "i" | "u" | "font") {
            caps[0].to_string()
        } else {
            String::new()
        }
    })
    .into_owned()
}

fn strip_ass_overrides(text: &str) -> String {
    static BLOCK_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    // Legacy files sometimes use literal `{i}`/`{b}`/`{u}` markers rather than
    // backslash override blocks. Translate those before stripping override blocks.
    let text = text
        .replace("{i}", "<i>")
        .replace("{/i}", "</i>")
        .replace("{u}", "<u>")
        .replace("{/u}", "</u>")
        .replace("{b}", "<b>")
        .replace("{/b}", "</b>");
    let block_re =
        BLOCK_RE.get_or_init(|| Regex::new(r"\{([^}]*)\}").expect("valid ass tag regex"));
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"\\[a-z]+\d*").expect("valid ass tag regex"));
    let replaced = block_re.replace_all(&text, |caps: &regex::Captures<'_>| {
        let mut out = String::new();
        for m in tag_re.find_iter(&caps[1]) {
            match m.as_str() {
                "\\i1" => out.push_str("<i>"),
                "\\i0" => out.push_str("</i>"),
                "\\b1" => out.push_str("<b>"),
                "\\b0" => out.push_str("</b>"),
                "\\u1" => out.push_str("<u>"),
                "\\u0" => out.push_str("</u>"),
                _ => {}
            }
        }
        out
    });
    replaced
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ")
}

fn parse_ass_cues(text: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if !trimmed.starts_with("Dialogue:") && !trimmed.starts_with("Dialogue :") {
            continue;
        }
        let Some((_, rest)) = trimmed.split_once(':') else {
            continue;
        };
        // The Text field may contain commas, so split into at most 10 fields.
        let fields: Vec<&str> = rest.trim_start().splitn(10, ',').collect();
        if fields.len() < 10 {
            continue;
        }
        let start = crate::shift::parse_ass_time(fields.get(1).copied().unwrap_or(""));
        let end = crate::shift::parse_ass_time(fields.get(2).copied().unwrap_or(""));
        if let (Some(start_ms), Some(end_ms)) = (start, end) {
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
        let trimmed = line.trim();
        let Some(caps) = re.captures(trimmed) else {
            continue;
        };
        let (Ok(start_f), Ok(end_f)) = (caps[1].parse::<i64>(), caps[2].parse::<i64>()) else {
            continue;
        };
        let body = &caps[3];
        if idx == 0
            && start_f == end_f
            && (start_f == 0 || start_f == 1)
            && let Ok(parsed) = body.trim().parse::<f64>()
        {
            if parsed.is_finite() && parsed > 0.0 && parsed <= 10_000.0 {
                fps = parsed;
            }
            continue;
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

fn parse_sbv_cues(text: &str) -> Vec<SubtitleCue> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        Regex::new(r"^(\d+:\d{2}:\d{2}\.\d{3}),\s*(\d+:\d{2}:\d{2}\.\d{3})$")
            .expect("valid sbv regex")
    });
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.lines().map(str::trim).collect();
    let mut cues = Vec::new();
    let mut i = 0usize;
    while i < lines.len() {
        let Some(caps) = re.captures(lines[i]) else {
            i += 1;
            continue;
        };
        let start = parse_hms_ms(&caps[1]);
        let end = parse_hms_ms(&caps[2]);
        i += 1;
        let mut body_lines = Vec::new();
        while i < lines.len() && !re.is_match(lines[i]) {
            body_lines.push(strip_disallowed_tags(lines[i]));
            i += 1;
        }
        let body = body_lines.join("\n").trim().to_string();
        if let (Some(start_ms), Some(end_ms)) = (start, end)
            && !body.is_empty()
        {
            cues.push(SubtitleCue {
                start_ms,
                end_ms,
                text: body,
            });
        }
    }
    cues
}

fn parse_stl_time(value: &str) -> Option<i64> {
    let parts: Vec<&str> = value.trim().split(':').collect();
    if parts.len() != 4 {
        return None;
    }
    let (Ok(h), Ok(m), Ok(s), Ok(f)) = (
        parts[0].parse::<i64>(),
        parts[1].parse::<i64>(),
        parts[2].parse::<i64>(),
        parts[3].parse::<i64>(),
    ) else {
        return None;
    };
    if h < 0 || m < 0 || s < 0 || f < 0 {
        return None;
    }
    let frame_ms = f.checked_mul(1_000)? / 30;
    h.checked_mul(3_600_000)?
        .checked_add(m.checked_mul(60_000)?)?
        .checked_add(s.checked_mul(1_000)?)?
        .checked_add(frame_ms)
}

fn parse_stl_cues(text: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.trim().splitn(3, ',').collect();
        if parts.len() < 3 {
            continue;
        }
        let Some(start_ms) = parse_stl_time(parts[0]) else {
            continue;
        };
        let Some(end_ms) = parse_stl_time(parts[1]) else {
            continue;
        };
        let body = parts[2].trim().replace("| ", "\n").replace('|', "\n");
        if !body.trim().is_empty() {
            cues.push(SubtitleCue {
                start_ms,
                end_ms,
                text: body,
            });
        }
    }
    cues
}

fn parse_smi_cues(text: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    static SYNC_RE: OnceLock<Regex> = OnceLock::new();
    static P_RE: OnceLock<Regex> = OnceLock::new();
    static BR_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();
    let sync_re = SYNC_RE.get_or_init(|| {
        Regex::new(r"(?is)<SYNC\s+Start=(\d+)(?:\s+[^>]*)?>").expect("valid smi sync regex")
    });
    let headers: Vec<(i64, usize, usize)> = sync_re
        .captures_iter(text)
        .filter_map(|c| {
            let whole = c.get(0)?;
            Some((
                c.get(1)?.as_str().parse::<i64>().ok()?,
                whole.start(),
                whole.end(),
            ))
        })
        .collect();
    if headers.is_empty() {
        return Err(SubtitleError::Parse(
            "No valid SYNC blocks found in SMI".into(),
        ));
    }

    let p_re =
        P_RE.get_or_init(|| Regex::new(r"(?is)<P[^>]*>(.*?)(</P>|$)").expect("valid smi p regex"));
    let br_re = BR_RE.get_or_init(|| Regex::new(r"(?i)<br\s*/?>").expect("valid br regex"));
    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<[^>]*>").expect("valid tag regex"));
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").expect("valid ws regex"));

    let mut cues = Vec::new();
    for (i, (start_ms, _, body_start)) in headers.iter().enumerate() {
        let body_end = headers
            .get(i + 1)
            .map_or(text.len(), |(_, next_start, _)| *next_start);
        let end_ms = headers
            .get(i + 1)
            .map_or(start_ms.saturating_add(5000), |(next_start, _, _)| {
                *next_start
            });
        let block = &text[*body_start..body_end];
        let trimmed_block = block.trim();
        if trimmed_block.is_empty() || trimmed_block == "&nbsp;" {
            continue;
        }
        let mut clean = String::new();
        for caps in p_re.captures_iter(block) {
            let p_content = caps[1].trim();
            if p_content.is_empty() || p_content == "&nbsp;" {
                continue;
            }
            let decoded = decode_html_entities(&br_re.replace_all(p_content, "\n"));
            let tagless = tag_re.replace_all(&decoded, "");
            let mut lines = Vec::new();
            for line in tagless.split('\n') {
                let cleaned = ws_re.replace_all(line, " ").trim().to_string();
                if !cleaned.is_empty() {
                    lines.push(cleaned);
                }
            }
            if !lines.is_empty() {
                clean.push_str(&lines.join("\n"));
                clean.push('\n');
            }
        }
        let clean = clean.trim().to_string();
        if clean.is_empty() {
            continue;
        }
        cues.push(SubtitleCue {
            start_ms: *start_ms,
            end_ms,
            text: clean,
        });
    }
    Ok(cues)
}

fn decode_html_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&hellip;", "...")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
        .replace("&lsquo;", "‘")
        .replace("&rsquo;", "’")
        .replace("&ldquo;", "“")
        .replace("&rdquo;", "”")
        .replace("&amp;", "&")
}

fn ttml_tick_rate(doc: &roxmltree::Document<'_>) -> f64 {
    doc.descendants()
        .flat_map(|node| node.attributes())
        .find(|attr| {
            let name = attr.name();
            // Any attribute named `tickRate` (plain or namespace-prefixed).
            name == "tickRate" || name.ends_with(":tickRate")
        })
        .and_then(|attr| attr.value().trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0)
}

fn ttml_f64_ms(value: f64) -> Option<i64> {
    if !value.is_finite() {
        return None;
    }
    Some(value.round() as i64)
}

fn parse_ttml_time(val: &str, tick_rate: f64) -> Option<i64> {
    let v = val.trim();
    if let Some(num) = v.strip_suffix("ms") {
        return num.trim().parse::<f64>().ok().and_then(ttml_f64_ms);
    }
    if let Some(num) = v.strip_suffix('s') {
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|x| ttml_f64_ms(x * 1000.0));
    }
    if let Some(num) = v.strip_suffix('m') {
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|x| ttml_f64_ms(x * 60_000.0));
    }
    if let Some(num) = v.strip_suffix('h') {
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|x| ttml_f64_ms(x * 3_600_000.0));
    }
    if let Some(num) = v.strip_suffix('t') {
        return num
            .trim()
            .parse::<f64>()
            .ok()
            .and_then(|x| ttml_f64_ms(x * 1000.0 / tick_rate));
    }
    if v.matches(':').count() == 3 {
        let parts: Vec<&str> = v.split(':').collect();
        if parts.len() == 4 {
            let h: i64 = parts[0].parse().ok()?;
            let m: i64 = parts[1].parse().ok()?;
            let s: i64 = parts[2].parse().ok()?;
            let frames: f64 = parts[3].parse().ok()?;
            if h < 0 || m < 0 || s < 0 {
                return None;
            }
            let frame_ms = ttml_f64_ms(frames / 25.0 * 1000.0)?;
            return h
                .checked_mul(3_600_000)?
                .checked_add(m.checked_mul(60_000)?)?
                .checked_add(s.checked_mul(1_000)?)?
                .checked_add(frame_ms);
        }
    }
    if v.contains(':') {
        return parse_hms_ms(v);
    }
    v.parse::<f64>().ok().and_then(|x| ttml_f64_ms(x * 1000.0))
}

fn parse_ttml_cues(text: &str) -> Result<Vec<SubtitleCue>, SubtitleError> {
    let doc = roxmltree::Document::parse(text)
        .map_err(|e| SubtitleError::Parse(format!("Invalid TTML/DFXP XML: {e}")))?;
    let tick_rate = ttml_tick_rate(&doc);
    let mut cues = Vec::new();
    for node in doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "p")
    {
        let Some(begin) = node
            .attribute("begin")
            .and_then(|v| parse_ttml_time(v, tick_rate))
        else {
            continue;
        };
        let end = node
            .attribute("end")
            .and_then(|v| parse_ttml_time(v, tick_rate))
            .or_else(|| {
                node.attribute("dur")
                    .and_then(|v| parse_ttml_time(v, tick_rate))
                    .map(|d| begin.saturating_add(d))
            })
            .unwrap_or(begin.saturating_add(2000));
        let mut body = String::new();
        for child in node.descendants() {
            if child.is_text() {
                if let Some(t) = child.text() {
                    body.push_str(t);
                }
            } else if child.is_element() {
                let tag = child.tag_name().name();
                if tag == "br" {
                    body.push('\n');
                }
                // Simple TTML formatting tags (b/i/u) are intentionally
                // flattened: descendant text is already collected above.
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
    use crate::shift::parse_ass_time;
    use proptest::prelude::*;

    #[test]
    fn converts_ass_skipping_comments_and_override_tags() {
        let src = include_str!("../../../tests/fixtures/sample.ass");
        let srt = convert_to_srt(src, SubtitleFormat::Ass).unwrap();
        assert!(!srt.contains("Skip this comment"));
        assert!(!srt.contains("\\i1"));
        assert!(srt.contains("00:00:01,000 --> 00:00:04,500"));
        assert!(srt.contains("<i>Italic</i> line\nNext line"));
    }

    #[test]
    fn converts_ass_inline_tags_and_override_blocks() {
        let src = "[Events]\nDialogue: 0,0:01:05.12,0:01:09.85,Default,,0,0,0,,Line 1 with {i}italics{/i} and {b}bold{/b}\nDialogue: 0,0:00:01.00,0:00:03.00,Default,,0,0,0,,{\\an8}{\\i1}Italic{\\i0} start and {\\b1}bold{\\b0}\nComment: 0,0:00:03.50,0:00:04.00,Default,,0,0,0,,translator note, not shown\nDialogue: 0,0:01:15.00,0:01:18.00,Default,,0,0,0,,Line 3\\Nwith line break\n";
        let srt = convert_to_srt(src, SubtitleFormat::Ass).unwrap();
        assert!(srt.contains("00:01:05,120 --> 00:01:09,850"));
        assert!(srt.contains("Line 1 with <i>italics</i> and <b>bold</b>"));
        assert!(srt.contains("00:00:01,000 --> 00:00:03,000\n<i>Italic</i> start and <b>bold</b>"));
        assert!(!srt.contains("translator note"));
        assert!(srt.contains("00:01:15,000 --> 00:01:18,000\nLine 3\nwith line break"));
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
    fn converts_sbv_to_srt() {
        let src = "0:00:01.000,0:00:04.000\nHello SBV world\n\n0:00:05.500,0:00:08.200\nSecond SBV line\n";
        let srt = convert_to_srt(src, SubtitleFormat::Sbv).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:04,000\nHello SBV world"));
        assert!(srt.contains("00:00:05,500 --> 00:00:08,200\nSecond SBV line"));
    }

    #[test]
    fn converts_stl_to_srt() {
        let src = "00:00:01:15,00:00:04:00,Hello|world\n";
        let srt = convert_to_srt(src, SubtitleFormat::Stl).unwrap();
        assert!(srt.contains("00:00:01,500 --> 00:00:04,000\nHello\nworld"));
    }

    #[test]
    fn converts_smi_to_srt() {
        let src = "<SAMI><BODY><SYNC Start=1000><P Class=ENCC>Hello<br>world</P></SYNC><SYNC Start=4000><P>Second</P></SYNC><SYNC Start=6500><P>&nbsp;</P></SYNC></BODY></SAMI>";
        let srt = convert_to_srt(src, SubtitleFormat::Smi).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:04,000\nHello\nworld"));
        assert!(srt.contains("00:00:04,000 --> 00:00:06,500\nSecond"));
    }

    #[test]
    fn converts_ttml_clock_ms_and_ticks() {
        let xml = r#"<tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:tickRate="10000000"><body><div>
            <p begin="00:00:01.000" end="00:00:03.500">Clock</p>
            <p begin="5000ms" end="7500ms">Millis</p>
            <p begin="10010000t" end="30030000t">Ticks</p>
            <p begin="4500ms" end="5.25s">Offsets</p>
            <p begin="00:00:01.000" dur="2s">Duration</p>
        </div></body></tt>"#;
        let srt = convert_to_srt(xml, SubtitleFormat::Ttml).unwrap();
        assert!(srt.contains("00:00:01,000 --> 00:00:03,500\nClock"));
        assert!(srt.contains("00:00:05,000 --> 00:00:07,500\nMillis"));
        assert!(srt.contains("00:00:01,001 --> 00:00:03,003\nTicks"));
        assert!(srt.contains("00:00:04,500 --> 00:00:05,250\nOffsets"));
        assert!(srt.contains("00:00:01,000 --> 00:00:03,000\nDuration"));
    }

    #[test]
    fn malformed_and_overflowing_timestamps_do_not_panic() {
        // Huge components must fail cleanly rather than overflowing i64.
        assert!(parse_cues("00:00:01,000 --> 00:00:02,000\nHi\n", SubtitleFormat::Srt).is_ok());
        assert_eq!(parse_hms_ms("999999999999999999:00:00,000"), None);
        assert_eq!(parse_hms_ms("00:999999999999999999:00,000"), None);
        assert_eq!(parse_hms_ms("-1:00:00,000"), None);
        assert_eq!(parse_hms_ms("00:00:01,12a"), None);
        assert_eq!(parse_ass_time("999999999999999999:00:00.00"), None);
        assert_eq!(parse_ass_time("0:00:01.123.4"), None);

        // STL with overflowing hours is skipped instead of panicking.
        let stl = "999999999999999999:00:00:00,999999999999999999:00:00:01,Skipped\n00:00:01:00,00:00:02:00,Kept\n";
        let cues = parse_cues(stl, SubtitleFormat::Stl).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Kept");

        // MicroDVD headers with non-finite/absurd fps are ignored safely.
        let sub = "{1}{1}inf\n{25}{50}Hello\n";
        let cues = parse_cues(sub, SubtitleFormat::Sub).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Hello");
        assert!(cues[0].start_ms > 0);
        let sub = "{1}{1}0.0001\n{1}{1}Hello\n";
        let cues = parse_cues(sub, SubtitleFormat::Sub).unwrap();
        assert_eq!(cues.len(), 1);

        // SMI timestamps near i64::MAX saturate instead of panicking.
        let smi = "<SAMI><SYNC Start=9223372036854775807><P>Edge</P></SYNC></SAMI>";
        let cues = parse_cues(smi, SubtitleFormat::Smi).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].start_ms, i64::MAX);
        assert_eq!(cues[0].end_ms, i64::MAX);

        // TTML non-finite values are skipped and durations saturate.
        let xml = r#"<tt xmlns:ttp="http://www.w3.org/ns/ttml#parameter" ttp:tickRate="0"><body><div>
            <p begin="nanms" end="infms">Bad</p>
            <p begin="1e30h" dur="1e30h">Huge</p>
        </div></body></tt>"#;
        let cues = parse_cues(xml, SubtitleFormat::Ttml).unwrap();
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "Huge");
        assert!(cues[0].start_ms > 0);
        assert_eq!(cues[0].end_ms, i64::MAX);
    }

    proptest! {
        #[test]
        fn arbitrary_text_never_panics_in_any_parser(text in ".{0,2000}") {
            for format in [
                SubtitleFormat::Srt,
                SubtitleFormat::Vtt,
                SubtitleFormat::Ass,
                SubtitleFormat::Ssa,
                SubtitleFormat::Sub,
                SubtitleFormat::Sbv,
                SubtitleFormat::Stl,
                SubtitleFormat::Smi,
                SubtitleFormat::Ttml,
                SubtitleFormat::Dfxp,
                SubtitleFormat::Itt,
            ] {
                let parsed = parse_cues(&text, format);
                if let Ok(cues) = parsed {
                    let rendered = render_srt(&cues);
                    prop_assert!(rendered.len() >= cues.len());
                }
                let _ = convert_to_srt(&text, format);
            }
        }
    }
}
