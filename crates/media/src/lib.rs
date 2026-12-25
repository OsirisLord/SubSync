// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: ported from AutoSubSync main/subtitle_extractor.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Media container inspection (`ffprobe`), embedded subtitle extraction (`ffmpeg`),
//! and mono 16 kHz PCM extraction fallback for AC3/DTS/unsupported codecs.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use subsync_platform::{find_on_path, run_command_cancellable, silent_command};
use thiserror::Error;

mod native_audio;
pub use native_audio::{TARGET_SAMPLE_RATE, has_native_audio_track};

/// Errors raised by media probing or extraction.
#[derive(Debug, Error)]
pub enum MediaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Platform error: {0}")]
    Platform(#[from] subsync_platform::PlatformError),
    #[error("Required tool not found on PATH: {0}")]
    ToolMissing(String),
    #[error("Subprocess failed ({tool}): {message}")]
    SubprocessFailed { tool: String, message: String },
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Unsupported(String),
}

/// Metadata for an embedded subtitle stream inside a video container.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedSubtitleStream {
    pub stream_index: usize,
    pub subtitle_order: usize,
    pub codec_name: String,
    pub extension: Option<String>,
    pub language: String,
    pub title: String,
    pub is_default: bool,
    pub is_forced: bool,
}

impl EmbeddedSubtitleStream {
    #[must_use]
    pub fn is_extractable(&self) -> bool {
        self.extension.is_some()
    }
}

/// Result of probing a media file with `ffprobe`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProbeResult {
    pub streams: Vec<EmbeddedSubtitleStream>,
    pub duration_sec: Option<f64>,
}

/// Map `ffprobe` subtitle codec names to output file extensions.
#[must_use]
pub fn codec_to_extension(codec: &str) -> Option<&'static str> {
    match codec.to_ascii_lowercase().as_str() {
        "subrip" | "srt" | "mov_text" => Some("srt"),
        "ass" => Some("ass"),
        "ssa" => Some("ssa"),
        "webvtt" => Some("vtt"),
        _ => None,
    }
}

/// Return true if a subtitle codec stores rendered bitmap images (`PGS`,
/// `VobSub`, `DVB`, `XSUB`) and therefore needs OCR rather than text extraction.
#[must_use]
pub fn is_image_subtitle_codec(codec: &str) -> bool {
    matches!(
        codec.to_ascii_lowercase().as_str(),
        "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub" | "dvb_teletext"
    )
}

/// Pick which embedded subtitle stream to extract: by explicit container stream
/// index, by language tag, or the first text-extractable stream as fallback.
///
/// Returns a clear error for image-based streams so callers can tell the user
/// OCR is required instead of failing inside `ffmpeg`.
pub fn select_subtitle_stream<'a>(
    streams: &'a [EmbeddedSubtitleStream],
    stream_index: Option<usize>,
    lang: Option<&str>,
) -> Result<&'a EmbeddedSubtitleStream, MediaError> {
    let chosen = if let Some(idx) = stream_index {
        streams
            .iter()
            .find(|s| s.stream_index == idx)
            .ok_or_else(|| {
                MediaError::Unsupported(format!("No subtitle stream with index {idx}"))
            })?
    } else if let Some(lang) = lang.map(str::trim).filter(|l| !l.is_empty()) {
        let wanted = lang.to_ascii_lowercase();
        streams
            .iter()
            .find(|s| s.language.to_ascii_lowercase() == wanted && s.is_extractable())
            .or_else(|| {
                streams
                    .iter()
                    .find(|s| s.language.to_ascii_lowercase() == wanted)
            })
            .ok_or_else(|| {
                MediaError::Unsupported(format!("No subtitle stream for language '{lang}'"))
            })?
    } else {
        streams
            .iter()
            .find(|s| s.is_extractable())
            .or_else(|| streams.first())
            .ok_or_else(|| {
                MediaError::Unsupported("No subtitle streams found in this file".into())
            })?
    };
    if !chosen.is_extractable() {
        return Err(MediaError::Unsupported(format!(
            "Subtitle stream {} is image-based ({}) and needs OCR; not supported",
            chosen.stream_index, chosen.codec_name
        )));
    }
    Ok(chosen)
}

/// Probe embedded subtitle streams and container duration using `ffprobe`.
pub fn probe_subtitles(video_path: &Path) -> Result<ProbeResult, MediaError> {
    let cancel = AtomicBool::new(false);
    probe_subtitles_cancellable(video_path, &cancel)?.ok_or_else(|| MediaError::SubprocessFailed {
        tool: "ffprobe".into(),
        message: "probe cancelled".into(),
    })
}

/// Cancellable probe of embedded subtitle streams and container duration.
///
/// Returns `Ok(None)` when cancelled while `ffprobe` is running.
pub fn probe_subtitles_cancellable(
    video_path: &Path,
    cancel: &AtomicBool,
) -> Result<Option<ProbeResult>, MediaError> {
    let ffprobe =
        find_on_path("ffprobe").ok_or_else(|| MediaError::ToolMissing("ffprobe".into()))?;
    let mut cmd = silent_command(ffprobe);
    cmd.args([
        "-v",
        "error",
        "-show_entries",
        "stream=index,codec_name:stream_tags=language,title:stream_disposition=default,forced:format=duration",
        "-select_streams",
        "s",
        "-of",
        "json",
    ])
    .arg(video_path);
    let Some(output) = run_command_cancellable(&mut cmd, cancel)? else {
        return Ok(None);
    };

    if !output.status.success() {
        return Err(MediaError::SubprocessFailed {
            tool: "ffprobe".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    parse_ffprobe_json(&output.stdout).map(Some)
}

#[derive(Deserialize)]
struct FfprobeJson {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Deserialize)]
struct FfprobeStream {
    index: usize,
    #[serde(default)]
    codec_name: String,
    #[serde(default)]
    tags: Option<FfprobeTags>,
    #[serde(default)]
    disposition: Option<FfprobeDisposition>,
}

#[derive(Deserialize, Default)]
struct FfprobeTags {
    #[serde(default)]
    language: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize, Default)]
struct FfprobeDisposition {
    #[serde(default)]
    default: u8,
    #[serde(default)]
    forced: u8,
}

#[derive(Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

/// Parse `ffprobe -of json` output into a [`ProbeResult`].
pub fn parse_ffprobe_json(bytes: &[u8]) -> Result<ProbeResult, MediaError> {
    let parsed: FfprobeJson = serde_json::from_slice(bytes)?;
    let duration_sec = parsed
        .format
        .and_then(|f| f.duration)
        .and_then(|d| d.parse::<f64>().ok());

    let streams = parsed
        .streams
        .into_iter()
        .filter(|s| !s.codec_name.trim().is_empty())
        .enumerate()
        .map(|(order, s)| {
            let codec_name = s.codec_name.trim().to_string();
            let ext = codec_to_extension(&codec_name).map(str::to_string);
            let tags = s.tags.unwrap_or_default();
            let disp = s.disposition.unwrap_or_default();
            EmbeddedSubtitleStream {
                stream_index: s.index,
                subtitle_order: order + 1,
                codec_name,
                extension: ext,
                language: tags.language.trim().to_string(),
                title: tags.title.trim().to_string(),
                is_default: disp.default == 1,
                is_forced: disp.forced == 1,
            }
        })
        .collect();

    Ok(ProbeResult {
        streams,
        duration_sec,
    })
}

/// Map `ffprobe` subtitle codec names to `ffmpeg -c:s` encoder names.
#[must_use]
pub fn codec_to_encoder(codec: &str) -> String {
    match codec.to_ascii_lowercase().as_str() {
        "subrip" | "srt" | "mov_text" => "srt".into(),
        "ass" => "ass".into(),
        "ssa" => "ssa".into(),
        "webvtt" => "webvtt".into(),
        other => other.to_string(),
    }
}

/// Extract a single embedded subtitle stream (by container stream index) to
/// `output_path` using `ffmpeg`, serializing with the codec's subtitle encoder.
///
/// Returns `Ok(None)` if cancelled while `ffmpeg` is running.
pub fn extract_subtitle_stream(
    video_path: &Path,
    stream_index: usize,
    codec_name: &str,
    output_path: &Path,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>, MediaError> {
    let ffmpeg = find_on_path("ffmpeg").ok_or_else(|| MediaError::ToolMissing("ffmpeg".into()))?;
    let map_arg = format!("0:{stream_index}");
    let encoder = codec_to_encoder(codec_name);
    let mut cmd = silent_command(ffmpeg);
    cmd.args(["-y", "-v", "error", "-nostats", "-i"])
        .arg(video_path)
        .args(["-map", &map_arg, "-c:s", &encoder])
        .arg(output_path);
    let Some(output) = run_command_cancellable(&mut cmd, cancel)? else {
        let _ = std::fs::remove_file(output_path);
        return Ok(None);
    };

    if !output.status.success() {
        let _ = std::fs::remove_file(output_path);
        return Err(MediaError::SubprocessFailed {
            tool: "ffmpeg".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(Some(output_path.to_path_buf()))
}

/// Accumulate one `ffprobe -show_packets` CSV row `(pts, duration, size)` into
/// PGS cue intervals, handling both duration-bearing packets and Matroska
/// Show/Clear packet pairs.
pub fn accumulate_pgs_packet(
    pts_str: &str,
    dur_str: &str,
    size_str: &str,
    results: &mut Vec<(f64, f64)>,
    current_start: &mut Option<f64>,
) -> Option<f64> {
    let pts = pts_str.trim().parse::<f64>().ok()?;
    let size = size_str.trim().parse::<i64>().ok()?;
    let dur = match dur_str.trim() {
        "" | "N/A" => None,
        other => other.parse::<f64>().ok(),
    };
    if let (Some(dur), true) = (dur, size > 50) {
        results.push((pts, pts + dur));
        *current_start = None;
    } else if size > 50 {
        if let Some(start) = *current_start
            && pts > start
        {
            results.push((start, pts.min(start + 7.0)));
        }
        *current_start = Some(pts);
    } else if let Some(start) = *current_start
        && pts > start
    {
        results.push((start, pts));
        *current_start = None;
    }
    Some(pts)
}

/// Parse `ffprobe` CSV output (`pts_time,duration_time,size`) into PGS cue
/// intervals.
#[must_use]
pub fn parse_pgs_packets_csv(csv: &str) -> Vec<(f64, f64)> {
    let mut results = Vec::new();
    let mut current_start = None;
    for line in csv.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(',').collect();
        if parts.len() < 3 {
            continue;
        }
        let _ = accumulate_pgs_packet(
            parts[0],
            parts[1],
            parts[2],
            &mut results,
            &mut current_start,
        );
    }
    results
}

/// Extract PGS cue intervals from `stream_index` via `ffprobe -show_packets`.
///
/// Returns `Ok(None)` when cancelled while `ffprobe` is running.
pub fn extract_pgs_cue_timings(
    video_path: &Path,
    stream_index: usize,
    cancel: &AtomicBool,
) -> Result<Option<Vec<(f64, f64)>>, MediaError> {
    let ffprobe =
        find_on_path("ffprobe").ok_or_else(|| MediaError::ToolMissing("ffprobe".into()))?;
    let mut cmd = silent_command(ffprobe);
    cmd.args(["-v", "error", "-show_packets", "-select_streams"])
        .arg(stream_index.to_string())
        .args([
            "-show_entries",
            "packet=pts_time,duration_time,size",
            "-of",
            "csv=p=0",
        ])
        .arg(video_path);
    let Some(output) = run_command_cancellable(&mut cmd, cancel)? else {
        return Ok(None);
    };
    if !output.status.success() {
        return Err(MediaError::SubprocessFailed {
            tool: "ffprobe".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    let csv = String::from_utf8_lossy(&output.stdout);
    Ok(Some(parse_pgs_packets_csv(&csv)))
}

/// Format seconds as an SRT timestamp (`HH:MM:SS,mmm`).
#[must_use]
pub fn format_srt_timestamp(seconds: f64) -> String {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let rem = total_ms % 3_600_000;
    let minutes = rem / 60_000;
    let rem = rem % 60_000;
    let secs = rem / 1000;
    let millis = rem % 1000;
    format!("{hours:02}:{minutes:02}:{secs:02},{millis:03}")
}

/// Wrap an audio-only reference into an audio-only `.mp4` at `target_path`.
///
/// Tries a remux (`-c:a copy`) first and falls back to AAC re-encoding for
/// codecs MP4 cannot hold (FLAC, Vorbis, WMA, ...). Existing target files must
/// not be overwritten by the caller. Returns `Ok(None)` when cancelled.
pub fn convert_audio_to_mp4_cancellable(
    audio_path: &Path,
    target_path: &Path,
    cancel: &AtomicBool,
) -> Result<Option<PathBuf>, MediaError> {
    // Cancellation is a valid no-op and must be handled before discovering
    // optional tools. This keeps cancellation deterministic on machines where
    // ffmpeg is not installed (including CI and a fresh portable install).
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(target_path);
        return Ok(None);
    }
    let ffmpeg = find_on_path("ffmpeg").ok_or_else(|| MediaError::ToolMissing("ffmpeg".into()))?;
    let attempts: [&[&str]; 2] = [&["-c:a", "copy"], &["-c:a", "aac", "-b:a", "192k"]];
    let mut last_error = String::from("ffmpeg produced no output");
    for extra in attempts {
        if cancel.load(Ordering::Relaxed) {
            let _ = std::fs::remove_file(target_path);
            return Ok(None);
        }
        let mut cmd = silent_command(&ffmpeg);
        cmd.args(["-y", "-v", "error", "-nostats", "-i"])
            .arg(audio_path)
            .args(["-vn", "-map", "0:a:0"])
            .args(extra)
            .arg(target_path);
        let Some(output) = run_command_cancellable(&mut cmd, cancel)? else {
            let _ = std::fs::remove_file(target_path);
            return Ok(None);
        };
        let produced =
            output.status.success() && std::fs::metadata(target_path).is_ok_and(|m| m.len() > 0);
        if produced {
            return Ok(Some(target_path.to_path_buf()));
        }
        last_error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if last_error.is_empty() {
            last_error = format!("ffmpeg exited with {:?}", output.status.code());
        }
        let _ = std::fs::remove_file(target_path);
    }
    Err(MediaError::SubprocessFailed {
        tool: "ffmpeg".into(),
        message: last_error,
    })
}

/// Extract mono 16 kHz 16-bit signed LE PCM.
///
/// Common codecs and containers (MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, and
/// MKV with those audio codecs) are decoded in pure Rust via Symphonia. When
/// the built-in decoder cannot handle the stream (for example AC3 or DTS), the
/// optional `ffmpeg` executable on `PATH` is used as a fallback.
pub fn extract_audio_pcm_16k(video_path: &Path) -> Result<Vec<i16>, MediaError> {
    let cancel = AtomicBool::new(false);
    extract_audio_pcm_16k_cancellable(video_path, &cancel)
}

/// Cancellable variant of [`extract_audio_pcm_16k`].
///
/// On cancellation this returns an empty buffer; callers are expected to check
/// their cancellation flag before using the result.
pub fn extract_audio_pcm_16k_cancellable(
    video_path: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<i16>, MediaError> {
    match native_audio::decode_audio_native_16k(video_path, cancel) {
        Ok(samples) if !samples.is_empty() => return Ok(samples),
        Ok(_) => return Ok(Vec::new()),
        Err(MediaError::Io(err)) => return Err(MediaError::Io(err)),
        Err(MediaError::Unsupported(_)) => {}
        Err(err) => return Err(err),
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }

    let ffmpeg = find_on_path("ffmpeg").ok_or_else(|| {
        MediaError::Unsupported(
            "this audio codec needs ffmpeg on PATH (built-in decoder supports MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis and MKV with those codecs)".into(),
        )
    })?;
    let mut command = silent_command(ffmpeg);
    command
        .args(["-v", "error", "-i"])
        .arg(video_path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"]);
    let Some(output) = run_command_cancellable(&mut command, cancel)? else {
        return Ok(Vec::new());
    };

    if !output.status.success() {
        return Err(MediaError::SubprocessFailed {
            tool: "ffmpeg".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    let samples = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| i16::from_le_bytes(b))
        .collect();
    Ok(samples)
}

#[cfg(test)]
mod selection_tests {
    use super::*;

    fn stream(index: usize, codec: &str, ext: Option<&str>, lang: &str) -> EmbeddedSubtitleStream {
        EmbeddedSubtitleStream {
            stream_index: index,
            subtitle_order: index,
            codec_name: codec.to_string(),
            extension: ext.map(str::to_string),
            language: lang.to_string(),
            title: String::new(),
            is_default: false,
            is_forced: false,
        }
    }

    #[test]
    fn selects_explicit_index_language_or_first_text_stream() {
        let streams = vec![
            stream(2, "hdmv_pgs_subtitle", None, "eng"),
            stream(3, "subrip", Some("srt"), "tur"),
            stream(4, "ass", Some("ass"), "eng"),
        ];
        assert_eq!(
            select_subtitle_stream(&streams, Some(3), None)
                .unwrap()
                .stream_index,
            3
        );
        assert_eq!(
            select_subtitle_stream(&streams, None, Some("eng"))
                .unwrap()
                .stream_index,
            4
        );
        assert_eq!(
            select_subtitle_stream(&streams, None, None)
                .unwrap()
                .stream_index,
            3
        );
    }

    #[test]
    fn reports_image_based_streams_clearly() {
        let streams = vec![stream(2, "hdmv_pgs_subtitle", None, "eng")];
        let err = select_subtitle_stream(&streams, Some(2), None).unwrap_err();
        assert!(err.to_string().contains("image-based"));
        assert!(err.to_string().contains("OCR"));
        assert!(is_image_subtitle_codec("hdmv_pgs_subtitle"));
        assert!(is_image_subtitle_codec("dvd_subtitle"));
        assert!(!is_image_subtitle_codec("subrip"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffprobe_subtitle_json() {
        let json = br#"{
            "streams": [
                {"index": 2, "codec_name": "subrip", "tags": {"language": "eng", "title": "English"}, "disposition": {"default": 1, "forced": 0}},
                {"index": 3, "codec_name": "hdmv_pgs_subtitle", "tags": {"language": "fra"}}
            ],
            "format": {"duration": "3600.5"}
        }"#;
        let probe = parse_ffprobe_json(json).expect("valid ffprobe json");
        assert_eq!(probe.streams.len(), 2);
        assert_eq!(probe.duration_sec, Some(3600.5));
        assert_eq!(probe.streams[0].subtitle_order, 1);
        assert_eq!(probe.streams[1].subtitle_order, 2);
        assert!(probe.streams[0].is_extractable());
        assert_eq!(probe.streams[0].extension.as_deref(), Some("srt"));
        assert!(!probe.streams[1].is_extractable());
    }

    #[test]
    fn parses_pgs_packets_with_durations_and_show_clear_pairs() {
        let csv = "\
10.0,2.5,120
20.0,N/A,100
26.0,N/A,30
30.0,N/A,90
35.0,N/A,200
36.0,N/A,10
";
        let cues = parse_pgs_packets_csv(csv);
        assert_eq!(
            cues,
            vec![(10.0, 12.5), (20.0, 26.0), (30.0, 35.0), (35.0, 36.0)]
        );
    }

    #[test]
    fn formats_srt_timestamps_and_encoders() {
        assert_eq!(format_srt_timestamp(3661.2349), "01:01:01,235");
        assert_eq!(codec_to_encoder("subrip"), "srt");
        assert_eq!(codec_to_encoder("ass"), "ass");
        assert_eq!(codec_to_encoder("hdmv_pgs_subtitle"), "hdmv_pgs_subtitle");
    }

    #[test]
    fn audio_conversion_cancels_before_start() {
        let cancel = AtomicBool::new(true);
        let dir = tempfile::tempdir().unwrap();
        let out = convert_audio_to_mp4_cancellable(
            Path::new("missing.mp3"),
            &dir.path().join("missing.mp4"),
            &cancel,
        )
        .unwrap();
        assert!(out.is_none());
    }
}
