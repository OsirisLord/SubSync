// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — Stage 2 native ffsubsync-style engine implemented from published FFT cross-correlation algorithm (no upstream code translated)

//! Stage 2 native Rust `ffsubsync`-style synchronization engine using pure-Rust `rustfft`.
//!
//! Pipeline:
//! 1. Extract mono 16 kHz PCM (`ffmpeg` fallback covers AC3/DTS/all containers).
//! 2. Compute frame-level energy VAD activity signal (Silero via `tract`/`ort` benchmark planned).
//! 3. Rasterize subtitle cues onto the same time grid.
//! 4. Cross-correlate using `rustfft` and search standard cinema/PAL/NTSC framerate ratios.
//! 5. Report normalized correlation / peak-to-sidelobe ratio for **"Needs Review"** gating.

use crate::traits::{EngineCapabilities, EngineError, SyncEngine, SyncRequest, emit_stage};
use rustfft::{FftPlanner, num_complex::Complex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::time::Instant;
use subsync_core::{
    EngineId, ProgressEvent, ReferenceKind, SubtitleFormat, SyncOutcome, SyncStatus,
};
use subsync_media::extract_audio_pcm_16k_cancellable;
use subsync_subtitle::convert::parse_cues;
use subsync_subtitle::encoding::{decode_bytes, encode_text};
use subsync_subtitle::shift::shift_subtitle_text;

/// Default VAD/grid bin duration in milliseconds.
pub const BIN_MS: usize = 10;
const SAMPLE_RATE_HZ: usize = 16_000;
const SAMPLES_PER_BIN: usize = SAMPLE_RATE_HZ * BIN_MS / 1000; // 160 samples per 10 ms bin
const MIN_CONFIDENCE_RATIO: f32 = 2.0;

/// Result of searching lag + framerate ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SignalMatch {
    pub offset_ms: i64,
    pub framerate_scale: f64,
    pub peak_score: f32,
    pub confidence_ratio: f32,
}

/// Compute a simple frame-level energy VAD binary activity signal (baseline backend).
#[must_use]
pub fn compute_energy_vad(pcm_16k: &[i16]) -> Vec<f32> {
    if pcm_16k.is_empty() {
        return Vec::new();
    }
    let energies: Vec<f32> = pcm_16k
        .chunks(SAMPLES_PER_BIN)
        .map(|chunk| {
            let sum_sq: f64 = chunk.iter().map(|&s| (s as f64) * (s as f64)).sum();
            (sum_sq / chunk.len().max(1) as f64).sqrt() as f32
        })
        .collect();

    let mean = energies.iter().copied().sum::<f32>() / energies.len().max(1) as f32;
    let threshold = (mean * 0.65).max(150.0);
    energies
        .into_iter()
        .map(|e| if e >= threshold { 1.0 } else { 0.0 })
        .collect()
}

/// Rasterize subtitle cue intervals onto a binary grid with `bin_ms` resolution.
#[must_use]
pub fn rasterize_cues(cues: &[(i64, i64)], total_bins: usize, bin_ms: usize) -> Vec<f32> {
    let mut grid = vec![0.0f32; total_bins];
    if total_bins == 0 || bin_ms == 0 {
        return grid;
    }
    for &(start_ms, end_ms) in cues {
        let s = (start_ms.max(0) as usize) / bin_ms;
        let e = ((end_ms.max(start_ms) as usize) / bin_ms).min(total_bins);
        if s < e {
            grid[s..e].fill(1.0);
        }
    }
    grid
}

/// Compute lag (in bins) maximizing cross-correlation between `reference` and `sub` via `rustfft`.
/// Positive lag means `sub` starts *earlier* than `reference` (shift `sub` forward by `+lag * bin_ms`).
#[must_use]
pub fn cross_correlate_offset_bins(reference: &[f32], sub: &[f32]) -> (i64, f32, f32) {
    cross_correlate_offset_bins_limited(reference, sub, None)
}

/// Cross-correlation with an optional maximum absolute lag in bins.
#[must_use]
pub fn cross_correlate_offset_bins_limited(
    reference: &[f32],
    sub: &[f32],
    max_abs_lag: Option<usize>,
) -> (i64, f32, f32) {
    if reference.is_empty() || sub.is_empty() {
        return (0, 0.0, 0.0);
    }
    let n = (reference.len() + sub.len()).next_power_of_two();
    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let ifft = planner.plan_fft_inverse(n);

    let mut a: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    let mut b: Vec<Complex<f32>> = vec![Complex::new(0.0, 0.0); n];
    for (i, &v) in reference.iter().enumerate() {
        a[i].re = v;
    }
    for (i, &v) in sub.iter().enumerate() {
        b[i].re = v;
    }

    fft.process(&mut a);
    fft.process(&mut b);
    for (x, y) in a.iter_mut().zip(b.iter()) {
        *x *= y.conj();
    }
    ifft.process(&mut a);

    let mut best_idx = 0usize;
    let mut best_signed_lag = 0i64;
    let mut best_val = f32::NEG_INFINITY;
    let mut sum_abs = 0.0f64;
    for (i, c) in a.iter().enumerate() {
        let signed_lag = if i <= n / 2 {
            i as i64
        } else {
            i as i64 - n as i64
        };
        if max_abs_lag.is_some_and(|limit| signed_lag.unsigned_abs() > limit as u64) {
            continue;
        }
        let v = c.re / n as f32;
        sum_abs += v.abs() as f64;
        if v > best_val {
            best_val = v;
            best_idx = i;
            best_signed_lag = signed_lag;
        }
    }
    let mean_abs = (sum_abs / n.max(1) as f64) as f32;
    let confidence = if mean_abs > 1e-6 {
        best_val / mean_abs
    } else {
        0.0
    };
    let _ = best_idx;
    (best_signed_lag, best_val, confidence)
}

/// Options derived from legacy `ffsubsync_*` configuration keys.
#[derive(Debug, Clone)]
struct NativeFfsubsyncArgs {
    allow_framerate_search: bool,
    max_offset_ms: Option<i64>,
    skip_low_quality: bool,
    strict: bool,
}

impl NativeFfsubsyncArgs {
    fn parse(args: &[String]) -> Result<Self, EngineError> {
        let mut parsed = Self {
            allow_framerate_search: true,
            max_offset_ms: None,
            skip_low_quality: false,
            strict: false,
        };
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--no-fix-framerate" => parsed.allow_framerate_search = false,
                "--gss" | "--pgs-ref-stream" | "--multi-segment-sync" | "--skip-intro-outro" => {}
                "--skip-sync-on-low-quality" => parsed.skip_low_quality = true,
                "--strict" => parsed.strict = true,
                "--max-offset-seconds" => {
                    let value = iter.next().ok_or_else(|| {
                        EngineError::Failed("missing value for --max-offset-seconds".into())
                    })?;
                    let secs = value.parse::<f64>().map_err(|_| {
                        EngineError::Failed(format!("invalid --max-offset-seconds value: {value}"))
                    })?;
                    if secs > 0.0 {
                        parsed.max_offset_ms = Some((secs * 1000.0).round() as i64);
                    }
                }
                "--split-penalty"
                | "--vad"
                | "--quality-max-offset-seconds"
                | "--segment-count"
                | "--reference-stream"
                | "--max-duration-seconds" => {
                    if iter.next().is_none() {
                        return Err(EngineError::Failed(format!("missing value for {arg}")));
                    }
                }
                other => {
                    return Err(EngineError::Failed(format!(
                        "unsupported custom argument for native ffsubsync engine: {other}"
                    )));
                }
            }
        }
        Ok(parsed)
    }
}

/// Search global offset across standard cinema/PAL/NTSC framerate ratios.
#[must_use]
pub fn search_best_offset_and_ratio(
    reference_vad: &[f32],
    cues_ms: &[(i64, i64)],
    bin_ms: usize,
) -> SignalMatch {
    search_best_offset_and_ratio_limited(reference_vad, cues_ms, bin_ms, true, None)
}

fn search_best_offset_and_ratio_limited(
    reference_vad: &[f32],
    cues_ms: &[(i64, i64)],
    bin_ms: usize,
    allow_framerate_search: bool,
    max_offset_ms: Option<i64>,
) -> SignalMatch {
    const RATIOS: &[f64] = &[
        1.0,
        24.0 / 23.976,
        23.976 / 24.0,
        25.0 / 23.976,
        23.976 / 25.0,
        25.0 / 24.0,
        24.0 / 25.0,
    ];

    let mut best = SignalMatch {
        offset_ms: 0,
        framerate_scale: 1.0,
        peak_score: f32::NEG_INFINITY,
        confidence_ratio: 0.0,
    };
    let max_lag_bins = max_offset_ms
        .filter(|ms| *ms > 0 && bin_ms > 0)
        .map(|ms| (ms / bin_ms as i64) as usize);

    for &scale in RATIOS {
        if !allow_framerate_search && (scale - 1.0).abs() > f64::EPSILON {
            continue;
        }
        let scaled: Vec<(i64, i64)> = cues_ms
            .iter()
            .map(|&(s, e)| {
                (
                    (s as f64 * scale).round() as i64,
                    (e as f64 * scale).round() as i64,
                )
            })
            .collect();
        let sub_grid = rasterize_cues(&scaled, reference_vad.len(), bin_ms);
        let (lag_bins, peak, conf) =
            cross_correlate_offset_bins_limited(reference_vad, &sub_grid, max_lag_bins);
        if peak > best.peak_score {
            best = SignalMatch {
                offset_ms: lag_bins * bin_ms as i64,
                framerate_scale: scale,
                peak_score: peak,
                confidence_ratio: conf,
            };
        }
    }
    best
}

/// Pure-Rust Stage 2 synchronization engine (uses `ffmpeg` for audio references and
/// correlates cue grids directly for subtitle references).
#[derive(Debug, Default)]
pub struct NativeFfsubsyncEngine;

impl SyncEngine for NativeFfsubsyncEngine {
    fn id(&self) -> EngineId {
        EngineId::Ffsubsync
    }

    fn stage(&self) -> &'static str {
        "stage-2-native"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            supports_video_ref: true,
            supports_audio_ref: true,
            supports_subtitle_ref: true,
            supports_framerate_search: true,
        }
    }

    fn is_available(&self) -> bool {
        true
    }

    fn availability_detail(&self) -> String {
        if subsync_platform::find_on_path("ffmpeg").is_some() {
            "native rustfft engine ready (subtitle-to-subtitle, built-in audio decoding, and ffmpeg fallback)".into()
        } else {
            "native rustfft engine ready for subtitles and built-in audio codecs (MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis); ffmpeg not found for other codecs".into()
        }
    }

    fn synchronize(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
    ) -> Result<SyncOutcome, EngineError> {
        self.synchronize_with_progress(req, cancel, None)
    }

    fn synchronize_with_progress(
        &self,
        req: &SyncRequest,
        cancel: &AtomicBool,
        progress: Option<&Sender<ProgressEvent>>,
    ) -> Result<SyncOutcome, EngineError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let started = Instant::now();
        let format = SubtitleFormat::from_path(&req.subtitle_path).ok_or_else(|| {
            subsync_subtitle::SubtitleError::UnsupportedFormat(
                req.subtitle_path.display().to_string(),
            )
        })?;
        let raw = std::fs::read(&req.subtitle_path)?;
        let (text, in_enc) = decode_bytes(
            &raw,
            req.encoding_override.as_deref(),
            req.language_hint.as_deref(),
        )?;
        let cues = parse_cues(&text, format)?;
        let spans: Vec<(i64, i64)> = cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();

        let native_args = NativeFfsubsyncArgs::parse(&req.custom_args)?;
        let subtitle_reference = req.reference_kind == ReferenceKind::Subtitle;
        let reference_signal = if subtitle_reference {
            emit_stage(progress, 15, "Comparing subtitles…");
            // Subtitle-to-subtitle sync: rasterize both cue lists onto the same
            // 10 ms grid and cross-correlate directly (no audio extraction needed).
            let ref_format = SubtitleFormat::from_path(&req.reference_path).ok_or_else(|| {
                subsync_subtitle::SubtitleError::UnsupportedFormat(
                    req.reference_path.display().to_string(),
                )
            })?;
            let ref_raw = std::fs::read(&req.reference_path)?;
            let (ref_text, _) = decode_bytes(&ref_raw, None, None)?;
            let ref_cues = parse_cues(&ref_text, ref_format)?;
            let ref_spans: Vec<(i64, i64)> =
                ref_cues.iter().map(|c| (c.start_ms, c.end_ms)).collect();
            let max_end = ref_spans
                .iter()
                .chain(spans.iter())
                .map(|&(_, end)| end.max(0))
                .max()
                .unwrap_or(0)
                .max(BIN_MS as i64);
            let total_bins = (max_end as usize / BIN_MS) + 1;
            emit_stage(progress, 55, "Aligning timing…");
            rasterize_cues(&ref_spans, total_bins, BIN_MS)
        } else {
            emit_stage(progress, 12, "Extracting audio…");
            let pcm = extract_audio_pcm_16k_cancellable(&req.reference_path, cancel)?;
            if cancel.load(Ordering::Relaxed) {
                return Err(EngineError::Cancelled);
            }
            if pcm.is_empty() {
                return Err(EngineError::Failed(
                    "no audio samples were decoded from the reference".into(),
                ));
            }
            emit_stage(progress, 60, "Aligning speech…");
            compute_energy_vad(&pcm)
        };
        let best = search_best_offset_and_ratio_limited(
            &reference_signal,
            &spans,
            BIN_MS,
            native_args.allow_framerate_search,
            native_args.max_offset_ms,
        );

        let confident = best.confidence_ratio >= MIN_CONFIDENCE_RATIO;
        if !confident && (native_args.skip_low_quality || native_args.strict) {
            return Err(EngineError::Failed(format!(
                "native ffsubsync skipped low-confidence match (conf {:.2})",
                best.confidence_ratio
            )));
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        emit_stage(progress, 88, "Saving synced subtitle…");
        let shifted = shift_subtitle_text(&text, format, best.offset_ms)?;
        let encoded = encode_text(&shifted, &req.output_encoding, in_enc);
        std::fs::write(&req.output_path, encoded)?;

        let status = if confident {
            SyncStatus::Success
        } else {
            SyncStatus::NeedsReview
        };

        Ok(SyncOutcome {
            status,
            engine: Some(EngineId::Ffsubsync),
            output_path: Some(req.output_path.display().to_string()),
            message: format!(
                "Native FFT sync offset {:+} ms (scale {:.4}, conf {:.2})",
                best.offset_ms, best.framerate_scale, best.confidence_ratio
            ),
            offset_ms: Some(best.offset_ms),
            elapsed_ms: started.elapsed().as_millis() as u64,
            fallback_used: false,
            reason: if subtitle_reference {
                "rustfft cross-correlation over reference subtitle cues".into()
            } else {
                "rustfft cross-correlation over energy VAD".into()
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use subsync_core::OutputEncoding;

    #[test]
    fn synchronizes_against_subtitle_reference_without_audio() {
        let dir = tempfile::tempdir().unwrap();
        let reference_path = dir.path().join("reference.srt");
        let subtitle_path = dir.path().join("subtitle.srt");
        let output_path = dir.path().join("out.srt");
        std::fs::write(
            &reference_path,
            "1\n00:00:02,000 --> 00:00:03,000\nref one\n\n2\n00:00:05,000 --> 00:00:06,000\nref two\n",
        )
        .unwrap();
        std::fs::write(
            &subtitle_path,
            "1\n00:00:01,500 --> 00:00:02,500\nsub one\n\n2\n00:00:04,500 --> 00:00:05,500\nsub two\n",
        )
        .unwrap();
        let engine = NativeFfsubsyncEngine;
        assert!(engine.capabilities().supports_subtitle_ref);
        let req = SyncRequest {
            reference_path,
            reference_kind: ReferenceKind::Subtitle,
            subtitle_path,
            output_path: output_path.clone(),
            encoding_override: None,
            language_hint: None,
            output_encoding: OutputEncoding::Utf8,
            custom_args: Vec::new(),
        };
        let outcome = engine.synchronize(&req, &AtomicBool::new(false)).unwrap();
        assert_eq!(outcome.offset_ms, Some(500));
        assert_eq!(outcome.status, SyncStatus::Success);
        let text = std::fs::read_to_string(&output_path).unwrap();
        assert!(text.contains("00:00:02,000 --> 00:00:03,000"), "{text}");
        assert!(text.contains("00:00:05,000 --> 00:00:06,000"), "{text}");
    }

    #[test]
    fn fft_recovers_known_positive_offset_exactly() {
        let mut reference = vec![0.0f32; 1000];
        let mut sub = vec![0.0f32; 1000];
        // Speech bursts at 200..250 and 500..540 in reference; shifted 35 bins early in sub.
        reference[200..250].fill(1.0);
        reference[500..540].fill(1.0);
        sub[165..215].fill(1.0);
        sub[465..505].fill(1.0);

        let (lag, _peak, conf) = cross_correlate_offset_bins(&reference, &sub);
        assert_eq!(lag, 35);
        assert!(conf > 2.0, "expected strong confidence, got {conf}");
    }

    #[test]
    fn searches_offset_and_reports_ms() {
        let mut ref_vad = vec![0.0f32; 500];
        ref_vad[150..180].fill(1.0);
        ref_vad[300..330].fill(1.0);
        // Sub cues placed 200ms (20 bins) earlier than ref_vad.
        let cues = vec![(1300, 1600), (2800, 3100)];
        let m = search_best_offset_and_ratio(&ref_vad, &cues, BIN_MS);
        assert_eq!(m.offset_ms, 200);
        assert!((m.framerate_scale - 1.0).abs() < 1e-6);
    }
}
