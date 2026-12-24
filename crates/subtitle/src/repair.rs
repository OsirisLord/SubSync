// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original - deterministic subtitle cue repair transforms

//! Pure, deterministic subtitle repair transforms.
//!
//! Repairs overlapping cues, too-short cues, missing gaps, excessively fast
//! reading speeds, and optionally strips hearing-impaired `[...]` annotations.

use crate::SubtitleError;
use crate::convert::{SubtitleCue, parse_cues, render_srt};
use crate::shift::format_hms_ms;
use regex::Regex;
use std::fmt::Write as _;
use std::sync::OnceLock;
use subsync_core::SubtitleFormat;

/// Tuning for [`repair_cues`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RepairOptions {
    /// Trim cue ends (or push later cues) to eliminate overlaps.
    pub fix_overlaps: bool,
    /// Minimum cue duration in milliseconds. `0` disables the check.
    pub min_duration_ms: i64,
    /// Minimum gap between consecutive cues in milliseconds.
    pub min_gap_ms: i64,
    /// Maximum characters per second. `0.0` disables the check.
    pub max_cps: f64,
    /// Strip hearing-impaired annotations such as `[music]`.
    pub strip_hi: bool,
}

impl Default for RepairOptions {
    fn default() -> Self {
        Self {
            fix_overlaps: true,
            min_duration_ms: 700,
            min_gap_ms: 80,
            max_cps: 21.0,
            strip_hi: false,
        }
    }
}

/// Counts of changes made by [`repair_cues`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairReport {
    pub cues_in: usize,
    pub cues_out: usize,
    pub overlaps_fixed: usize,
    pub durations_extended: usize,
    pub cues_shortened: usize,
    pub cps_extended: usize,
    pub cps_exceeded: usize,
    pub hi_annotations_removed: usize,
    pub empty_cues_removed: usize,
}

impl RepairReport {
    /// True when at least one change was applied.
    #[must_use]
    pub fn changed(&self) -> bool {
        self.overlaps_fixed > 0
            || self.durations_extended > 0
            || self.cues_shortened > 0
            || self.cps_extended > 0
            || self.hi_annotations_removed > 0
            || self.empty_cues_removed > 0
    }
}

/// Count visible characters (whitespace excluded) for CPS calculations.
#[must_use]
pub fn visible_char_count(text: &str) -> usize {
    text.chars().filter(|c| !c.is_whitespace()).count()
}

/// Strip hearing-impaired annotations in square brackets, collapsing the
/// leftover whitespace. Returns the cleaned text and how many tags were removed.
#[must_use]
pub fn strip_hearing_impaired(text: &str) -> (String, usize) {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new(r"\[[^\]\r\n]*\]").expect("valid hi regex"));
    let removed = re.find_iter(text).count();
    if removed == 0 {
        return (text.to_string(), 0);
    }
    let stripped = re.replace_all(text, " ");
    let mut lines = Vec::new();
    for line in stripped.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            lines.push(collapsed);
        }
    }
    (lines.join("\n"), removed)
}

/// Apply repair transforms to a cue list, returning the repaired cues and a report.
#[must_use]
pub fn repair_cues(cues: &[SubtitleCue], opts: &RepairOptions) -> (Vec<SubtitleCue>, RepairReport) {
    let mut report = RepairReport {
        cues_in: cues.len(),
        ..Default::default()
    };

    let mut work: Vec<SubtitleCue> = Vec::with_capacity(cues.len());
    for cue in cues {
        let mut text = cue.text.trim().to_string();
        if opts.strip_hi {
            let (cleaned, removed) = strip_hearing_impaired(&text);
            report.hi_annotations_removed += removed;
            text = cleaned;
        }
        if text.trim().is_empty() {
            report.empty_cues_removed += 1;
            continue;
        }
        work.push(SubtitleCue {
            start_ms: cue.start_ms.max(0),
            end_ms: cue.end_ms.max(cue.start_ms.max(0) + 1),
            text,
        });
    }

    // Chronological order with stable ordering for equal starts.
    work.sort_by_key(|c| c.start_ms);

    let min_duration = opts.min_duration_ms.max(1);
    let min_gap = opts.min_gap_ms.max(0);

    // First pass: make sure every cue has a positive, reasonably long duration.
    for cue in &mut work {
        if cue.end_ms < cue.start_ms.saturating_add(1) {
            cue.end_ms = cue.start_ms.saturating_add(1);
            report.durations_extended += 1;
        }
        if opts.min_duration_ms > 0 && cue.end_ms < cue.start_ms.saturating_add(min_duration) {
            cue.end_ms = cue.start_ms.saturating_add(min_duration);
            report.durations_extended += 1;
        }
    }

    // Second pass: remove overlaps and enforce gaps.
    if opts.fix_overlaps {
        for i in 0..work.len() {
            if i + 1 < work.len() {
                let next_start = work[i + 1].start_ms;
                let max_end = next_start.saturating_sub(min_gap);
                if work[i].end_ms > max_end {
                    let trimmed_end = max_end.max(work[i].start_ms.saturating_add(1));
                    if work[i].end_ms > trimmed_end {
                        work[i].end_ms = trimmed_end;
                        report.cues_shortened += 1;
                    }
                    report.overlaps_fixed += 1;
                    if work[i + 1].start_ms < work[i].end_ms.saturating_add(min_gap) {
                        // Not even one millisecond of room: push the following cue.
                        work[i + 1].start_ms = work[i].end_ms.saturating_add(min_gap);
                        if work[i + 1].end_ms < work[i + 1].start_ms.saturating_add(1) {
                            work[i + 1].end_ms = work[i + 1].start_ms.saturating_add(1);
                        }
                    }
                }
            }
        }
    }

    // Third pass: extend fast cues when there is room before the next cue.
    if opts.max_cps > 0.0 && opts.max_cps.is_finite() {
        for i in 0..work.len() {
            let chars = visible_char_count(&work[i].text) as f64;
            let duration_ms = (work[i].end_ms - work[i].start_ms).max(1) as f64;
            let cps = chars * 1000.0 / duration_ms;
            if cps <= opts.max_cps {
                continue;
            }
            let needed_ms = (chars * 1000.0 / opts.max_cps).ceil() as i64;
            let mut candidate_end = work[i].start_ms.saturating_add(needed_ms.max(1));
            if i + 1 < work.len() {
                let limit = if opts.fix_overlaps {
                    work[i + 1].start_ms.saturating_sub(min_gap)
                } else {
                    work[i + 1].start_ms
                };
                candidate_end = candidate_end.min(limit);
            }
            if candidate_end > work[i].end_ms {
                work[i].end_ms = candidate_end;
                report.cps_extended += 1;
            }
            let new_duration = (work[i].end_ms - work[i].start_ms).max(1) as f64;
            if chars * 1000.0 / new_duration > opts.max_cps {
                report.cps_exceeded += 1;
            }
        }
    }

    report.cues_out = work.len();
    (work, report)
}

/// Repair subtitle text in any supported format.
///
/// SRT, VTT, and SBV are written back in their input format; other formats are
/// normalized to SRT because their styling cannot be preserved losslessly by
/// this transform.
pub fn repair_subtitle_text(
    text: &str,
    format: SubtitleFormat,
    opts: &RepairOptions,
) -> Result<(String, RepairReport), SubtitleError> {
    let cues = parse_cues(text, format)?;
    let (repaired, report) = repair_cues(&cues, opts);
    let rendered = match format {
        SubtitleFormat::Vtt => render_vtt(&repaired),
        SubtitleFormat::Sbv => render_sbv(&repaired),
        _ => render_srt(&repaired),
    };
    Ok((rendered, report))
}

/// True when this format is preserved natively by [`repair_subtitle_text`].
#[must_use]
pub const fn repair_preserves_format(format: SubtitleFormat) -> bool {
    matches!(
        format,
        SubtitleFormat::Srt | SubtitleFormat::Vtt | SubtitleFormat::Sbv
    )
}

/// Repair subtitle text in any supported format and always render SRT.
pub fn repair_subtitle_to_srt(
    text: &str,
    format: SubtitleFormat,
    opts: &RepairOptions,
) -> Result<(String, RepairReport), SubtitleError> {
    let cues = parse_cues(text, format)?;
    let (repaired, report) = repair_cues(&cues, opts);
    Ok((render_srt(&repaired), report))
}

fn render_vtt(cues: &[SubtitleCue]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for cue in cues {
        writeln!(
            out,
            "{} --> {}\n{}\n",
            format_hms_ms(cue.start_ms, '.'),
            format_hms_ms(cue.end_ms, '.'),
            cue.text.trim()
        )
        .expect("writing to a String is infallible");
    }
    out
}

fn render_sbv(cues: &[SubtitleCue]) -> String {
    let mut out = String::new();
    for cue in cues {
        let format_sbv = |total_ms: i64| -> String {
            let clamped = total_ms.max(0);
            let h = clamped / 3_600_000;
            let m = (clamped % 3_600_000) / 60_000;
            let s = (clamped % 60_000) / 1_000;
            let ms = clamped % 1_000;
            format!("{h}:{m:02}:{s:02}.{ms:03}")
        };
        writeln!(
            out,
            "{},{}\n{}\n",
            format_sbv(cue.start_ms),
            format_sbv(cue.end_ms),
            cue.text.trim()
        )
        .expect("writing to a String is infallible");
    }
    out
}

/// Quick scan that reports whether the defaults would change a cue list.
#[must_use]
pub fn scan_cues(cues: &[SubtitleCue]) -> RepairReport {
    let opts = RepairOptions {
        strip_hi: true,
        ..Default::default()
    };
    let (_, report) = repair_cues(cues, &opts);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn cue(start: i64, end: i64, text: &str) -> SubtitleCue {
        SubtitleCue {
            start_ms: start,
            end_ms: end,
            text: text.to_string(),
        }
    }

    #[test]
    fn repairs_overlaps_and_short_durations() {
        let cues = vec![
            cue(0, 1500, "Hello world"),
            cue(1000, 1200, "Second"),
            cue(5000, 5000, "Zero length"),
        ];
        let (fixed, report) = repair_cues(&cues, &RepairOptions::default());
        assert_eq!(report.overlaps_fixed, 1);
        assert!(report.durations_extended >= 1);
        assert!(fixed[0].end_ms <= fixed[1].start_ms - 80);
        assert!(fixed[1].end_ms > fixed[1].start_ms);
        assert!(fixed[2].end_ms >= fixed[2].start_ms + 700);
    }

    #[test]
    fn extends_fast_cues_when_room_and_reports_hopeless_ones() {
        let cues = vec![
            cue(
                0,
                800,
                "This line is far too long to read comfortably in one second.",
            ),
            cue(
                1050,
                6000,
                "This next cue leaves no room at all for the previous one to grow",
            ),
        ];
        let opts = RepairOptions {
            min_duration_ms: 0,
            min_gap_ms: 80,
            ..Default::default()
        };
        let (fixed, report) = repair_cues(&cues, &opts);
        assert_eq!(report.cps_extended, 1);
        assert_eq!(report.cps_exceeded, 1);
        assert_eq!(fixed[0].end_ms, 1050 - 80);
    }

    #[test]
    fn strips_hearing_impaired_annotations_and_empty_cues() {
        let cues = vec![
            cue(0, 2000, "[music]\nHello [laughs] there"),
            cue(3000, 4000, "[applause]"),
        ];
        let opts = RepairOptions {
            strip_hi: true,
            min_duration_ms: 0,
            min_gap_ms: 0,
            fix_overlaps: false,
            ..Default::default()
        };
        let (fixed, report) = repair_cues(&cues, &opts);
        assert_eq!(fixed.len(), 1);
        assert_eq!(fixed[0].text, "Hello there");
        assert_eq!(report.hi_annotations_removed, 3);
        assert_eq!(report.empty_cues_removed, 1);
    }

    #[test]
    fn repairs_srt_and_vtt_preserving_their_syntax() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nHi\n\n2\n00:00:01,500 --> 00:00:03,000\nBye\n";
        let (fixed, report) = repair_subtitle_text(
            srt,
            SubtitleFormat::Srt,
            &RepairOptions {
                min_duration_ms: 0,
                min_gap_ms: 80,
                max_cps: 0.0,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(report.changed());
        assert!(fixed.contains("00:00:01,000 --> 00:00:01,420"));
        assert!(fixed.contains("00:00:01,500 --> 00:00:03,000"));

        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n";
        let (fixed, _) =
            repair_subtitle_text(vtt, SubtitleFormat::Vtt, &RepairOptions::default()).unwrap();
        assert!(fixed.starts_with("WEBVTT"));
        assert!(fixed.contains("00:00:01.000 --> 00:00:02.000"));
    }

    #[test]
    fn parses_repaired_srt_back_without_regressions() {
        let srt = "1\n00:00:01,000 --> 00:00:01,200\n[sfx] One\n\n2\n00:00:01,100 --> 00:00:02,000\nTwo\n";
        let (fixed, _) = repair_subtitle_text(
            srt,
            SubtitleFormat::Srt,
            &RepairOptions {
                strip_hi: true,
                ..Default::default()
            },
        )
        .unwrap();
        let cues = parse_cues(&fixed, SubtitleFormat::Srt).unwrap();
        assert_eq!(cues.len(), 2);
        assert!(cues[0].end_ms + 80 <= cues[1].start_ms);
        assert!(cues[0].end_ms > cues[0].start_ms);
    }

    proptest! {
        #[test]
        fn never_emits_negative_or_nonpositive_cues(
            raw in prop::collection::vec((-100i64..3_600_000, -500i64..3_600_000, "[A-Za-z0-9 \\[\\]]{0,30}"), 0..25),
            min_dur in 0i64..2000,
            gap in 0i64..500,
            max_cps in 0.0f64..60.0,
        ) {
            let cues: Vec<_> = raw.iter().map(|(s, e, t)| cue(*s, *e, t)).collect();
            let opts = RepairOptions {
                fix_overlaps: true,
                min_duration_ms: min_dur,
                min_gap_ms: gap,
                max_cps: if max_cps.is_finite() { max_cps } else { 0.0 },
                strip_hi: true,
            };
            let (fixed, report) = repair_cues(&cues, &opts);
            prop_assert_eq!(report.cues_out, fixed.len());
            for c in &fixed {
                prop_assert!(c.start_ms >= 0);
                prop_assert!(c.end_ms > c.start_ms);
                prop_assert!(!c.text.trim().is_empty());
            }
            for pair in fixed.windows(2) {
                prop_assert!(pair[0].start_ms <= pair[1].start_ms);
                prop_assert!(pair[0].end_ms + gap <= pair[1].start_ms || pair[0].end_ms <= pair[1].start_ms);
            }
        }
    }
}
