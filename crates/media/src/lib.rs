// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/subtitle_extractor.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Media container inspection (`ffprobe`), embedded subtitle extraction (`ffmpeg`),
//! and mono 16 kHz PCM extraction fallback for AC3/DTS/unsupported codecs.

use autosubsync_platform::{find_on_path, silent_command};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Errors raised by media probing or extraction.
#[derive(Debug, Error)]
pub enum MediaError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Required tool not found on PATH: {0}")]
    ToolMissing(String),
    #[error("Subprocess failed ({tool}): {message}")]
    SubprocessFailed { tool: String, message: String },
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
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

/// Probe embedded subtitle streams and container duration using `ffprobe`.
pub fn probe_subtitles(video_path: &Path) -> Result<ProbeResult, MediaError> {
    let ffprobe =
        find_on_path("ffprobe").ok_or_else(|| MediaError::ToolMissing("ffprobe".into()))?;
    let output = silent_command(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=index,codec_name:stream_tags=language,title:stream_disposition=default,forced:format=duration",
            "-select_streams",
            "s",
            "-of",
            "json",
        ])
        .arg(video_path)
        .output()?;

    if !output.status.success() {
        return Err(MediaError::SubprocessFailed {
            tool: "ffprobe".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }

    parse_ffprobe_json(&output.stdout)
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
        .enumerate()
        .map(|(order, s)| {
            let ext = codec_to_extension(&s.codec_name).map(str::to_string);
            let tags = s.tags.unwrap_or_default();
            let disp = s.disposition.unwrap_or_default();
            EmbeddedSubtitleStream {
                stream_index: s.index,
                subtitle_order: order,
                codec_name: s.codec_name,
                extension: ext,
                language: tags.language,
                title: tags.title,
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

/// Extract a single embedded subtitle track to `output_path` using `ffmpeg`.
pub fn extract_subtitle_track(
    video_path: &Path,
    subtitle_order: usize,
    output_path: &Path,
) -> Result<PathBuf, MediaError> {
    let ffmpeg = find_on_path("ffmpeg").ok_or_else(|| MediaError::ToolMissing("ffmpeg".into()))?;
    let map_arg = format!("0:s:{subtitle_order}");
    let output = silent_command(ffmpeg)
        .args(["-y", "-i"])
        .arg(video_path)
        .args(["-map", &map_arg])
        .arg(output_path)
        .output()?;

    if !output.status.success() {
        return Err(MediaError::SubprocessFailed {
            tool: "ffmpeg".into(),
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(output_path.to_path_buf())
}

/// Extract mono 16 kHz 16-bit signed LE PCM via `ffmpeg` (fallback for AC3/DTS/unsupported codecs).
pub fn extract_audio_pcm_16k(video_path: &Path) -> Result<Vec<i16>, MediaError> {
    let ffmpeg = find_on_path("ffmpeg").ok_or_else(|| MediaError::ToolMissing("ffmpeg".into()))?;
    let output = silent_command(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(video_path)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
        .output()?;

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
        assert!(probe.streams[0].is_extractable());
        assert_eq!(probe.streams[0].extension.as_deref(), Some("srt"));
        assert!(!probe.streams[1].is_extractable());
    }
}
