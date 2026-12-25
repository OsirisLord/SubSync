// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — pure-Rust Symphonia audio decoding and resampling

//! Pure-Rust audio decoding to mono 16 kHz PCM using Symphonia.
//!
//! Handles the common distributions of MP4/M4A, MKV, MP3, FLAC, WAV and Ogg
//! Vorbis without requiring `ffmpeg`. Containers or codecs outside those
//! families (for example AC3/DTS in MKV) report [`MediaError::Unsupported`] so
//! the caller can fall back to `ffmpeg` when it is available.

use std::fs::File;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use thiserror::Error;

/// Target sample rate expected by the native FFT/VAD correlation engine.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

#[derive(Debug, Error)]
enum NativeDecodeError {
    #[error("unsupported audio container or codec: {0}")]
    Unsupported(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Probe `path` and report whether the built-in decoder can decode its first
/// audio track without an external tool.
#[must_use]
pub fn has_native_audio_track(path: &Path) -> bool {
    open_first_audio_track(path).is_ok()
}

type NativeAudioTrack = (
    Box<dyn symphonia::core::formats::FormatReader>,
    Box<dyn symphonia::core::codecs::Decoder>,
    u32,
);

/// Symphonia 0.5 reports channel information differently per container: MP4
/// AAC tracks carry it in the `AudioSpecificConfig` (`extra_data`) and leave
/// both `channels` and `channel_layout` unset, while MKV fills
/// `channel_layout` and leaves `channels` unset. Select audio tracks by codec
/// and sample rate; the decoder resolves the concrete channel layout from the
/// stream config.
fn is_decodable_audio_track(track: &symphonia::core::formats::Track) -> bool {
    track.codec_params.codec != CODEC_TYPE_NULL
        && track.codec_params.sample_rate.is_some_and(|rate| rate > 0)
        && (track.codec_params.channels.is_some()
            || track.codec_params.channel_layout.is_some()
            || track.codec_params.extra_data.is_some())
}

fn open_first_audio_track(path: &Path) -> Result<NativeAudioTrack, NativeDecodeError> {
    let file = File::open(path)?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let format_opts = FormatOptions {
        enable_gapless: true,
        ..FormatOptions::default()
    };
    let metadata_opts = MetadataOptions::default();
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &format_opts, &metadata_opts)
        .map_err(|err| NativeDecodeError::Unsupported(err.to_string()))?;

    let format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| is_decodable_audio_track(track))
        .ok_or_else(|| NativeDecodeError::Unsupported("no decodable audio track".into()))?;
    let track_id = track.id;
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|err| NativeDecodeError::Unsupported(err.to_string()))?;
    Ok((format, decoder, track_id))
}

/// Convert mono interleaved `channels` samples at `input_rate` to mono 16 kHz
/// i16 samples using streaming linear interpolation.
struct MonoResampler {
    input_rate: u32,
    step: f64,
    next_pos: f64,
    prev: f32,
    index: u64,
    out: Vec<i16>,
}

impl MonoResampler {
    fn new(input_rate: u32) -> Self {
        let step = f64::from(input_rate) / f64::from(TARGET_SAMPLE_RATE);
        Self {
            input_rate,
            step,
            next_pos: 0.0,
            prev: 0.0,
            index: 0,
            out: Vec::new(),
        }
    }

    fn emit(&mut self, sample: f32) {
        let scaled = sample.clamp(-1.0, 1.0) * f32::from(i16::MAX);
        self.out.push(scaled.round() as i16);
    }

    fn push(&mut self, sample: f32) {
        if self.index == 0 {
            self.emit(sample);
            self.next_pos = self.step;
            self.prev = sample;
            self.index = 1;
            return;
        }
        let current = self.index as f64;
        while self.next_pos <= current {
            let frac = (self.next_pos - (current - 1.0)).clamp(0.0, 1.0) as f32;
            self.emit(self.prev + (sample - self.prev) * frac);
            self.next_pos += self.step;
        }
        self.prev = sample;
        self.index += 1;
    }
}

/// Decode mono 16 kHz PCM using only Rust code.
///
/// Returns `Err(NativeDecodeError::Unsupported)` when the container, codec or
/// track layout cannot be decoded by the built-in decoders.
#[allow(clippy::result_large_err)]
fn decode_native_16k(path: &Path, cancel: &AtomicBool) -> Result<Vec<i16>, NativeDecodeError> {
    use symphonia::core::audio::SampleBuffer;

    let (mut format, mut decoder, track_id) = open_first_audio_track(path)?;

    let mut sample_buf: Option<(SampleBuffer<f32>, u32, usize)> = None;
    let mut resampler: Option<MonoResampler> = None;
    let mut decoded_packets: u64 = 0;
    let mut decode_errors: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(SymphoniaError::IoError(err)) => return Err(NativeDecodeError::Io(err)),
            Err(err) => {
                if decoded_packets == 0 {
                    return Err(NativeDecodeError::Unsupported(err.to_string()));
                }
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            Err(SymphoniaError::DecodeError(_)) => {
                decode_errors += 1;
                continue;
            }
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(err) => {
                if decoded_packets == 0 {
                    return Err(NativeDecodeError::Unsupported(err.to_string()));
                }
                break;
            }
        };
        decoded_packets += 1;
        let spec = *audio.spec();
        let rate = spec.rate;
        let channels = spec.channels.count();
        if rate == 0 || channels == 0 {
            continue;
        }
        let needs_buffer = match &sample_buf {
            Some((buf, buf_rate, buf_channels)) => {
                *buf_rate != rate || *buf_channels != channels || buf.capacity() < audio.capacity()
            }
            None => true,
        };
        if needs_buffer {
            sample_buf = Some((
                SampleBuffer::<f32>::new(audio.capacity() as u64, spec),
                rate,
                channels,
            ));
        }
        let Some((buf, _, _)) = sample_buf.as_mut() else {
            continue;
        };
        buf.copy_interleaved_ref(audio);
        let samples = buf.samples();
        let frames = samples.len() / channels;
        let trim_start = (packet.trim_start as usize).min(frames);
        let trim_end = (packet.trim_end as usize).min(frames - trim_start);
        let kept_frames = frames - trim_start - trim_end;
        let start_sample = trim_start * channels;
        let end_sample = start_sample + kept_frames * channels;
        let resampler = resampler.get_or_insert_with(|| MonoResampler::new(rate));
        if resampler.input_rate != rate {
            // Sample-rate changes are rare, but restarting keeps the output
            // timeline aligned instead of mixing two input rates.
            let mut restarted = MonoResampler::new(rate);
            restarted.out = std::mem::take(&mut resampler.out);
            *resampler = restarted;
        }
        for frame in samples[start_sample..end_sample].chunks_exact(channels) {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            resampler.push(mono);
        }
    }

    let out = resampler.map_or_else(Vec::new, |r| r.out);
    if out.is_empty() {
        return Err(NativeDecodeError::Unsupported(if decode_errors > 0 {
            "audio packets could not be decoded".into()
        } else {
            "no audio samples decoded".into()
        }));
    }
    Ok(out)
}

/// Decode a media file to mono 16 kHz PCM using the built-in Rust decoder.
pub(crate) fn decode_audio_native_16k(
    path: &Path,
    cancel: &AtomicBool,
) -> Result<Vec<i16>, super::MediaError> {
    match decode_native_16k(path, cancel) {
        Ok(samples) => Ok(samples),
        Err(NativeDecodeError::Io(err)) => Err(super::MediaError::Io(err)),
        Err(NativeDecodeError::Unsupported(message)) => {
            Err(super::MediaError::Unsupported(message))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampler_preserves_sample_rate_and_amplitude() {
        let mut r = MonoResampler::new(48_000);
        // 1 second of 48 kHz input -> 16 kHz output.
        for i in 0..48_000 {
            r.push((i as f32 * 0.01).sin() * 0.5);
        }
        assert_eq!(r.out.len(), 16_000);
        assert!(r.out.iter().any(|&s| s > 10_000), "signal was attenuated");
        assert!(r.out.iter().any(|&s| s < -10_000), "signal was attenuated");
    }

    #[test]
    fn resampler_upsamples_8khz_to_16khz() {
        let mut r = MonoResampler::new(8_000);
        for _ in 0..8_000 {
            r.push(0.5);
        }
        assert!((r.out.len() as i32 - 16_000).abs() <= 1);
        assert!(r.out.iter().all(|&s| s > 16_000));
    }

    #[test]
    fn unsupported_file_reports_error_without_panicking() {
        let dir = tempfile::tempdir().unwrap();
        let bogus = dir.path().join("not-audio.mp3");
        std::fs::write(&bogus, b"not really audio").unwrap();
        assert!(!has_native_audio_track(&bogus));
        let err = decode_native_16k(&bogus, &AtomicBool::new(false));
        assert!(err.is_err());
    }

    fn write_wav(path: &Path, sample_rate: u32, channels: u16, samples: &[i16]) {
        let data_len = (samples.len() * 2) as u32;
        let byte_rate = sample_rate * u32::from(channels) * 2;
        let block_align = channels * 2;
        let mut bytes = Vec::with_capacity(44 + data_len as usize);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&sample_rate.to_le_bytes());
        bytes.extend_from_slice(&byte_rate.to_le_bytes());
        bytes.extend_from_slice(&block_align.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn decodes_wav_to_mono_16k_without_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        let frames = 48_000;
        let mut samples = Vec::with_capacity(frames * 2);
        for _ in 0..frames {
            samples.push(8192_i16);
            samples.push(8192_i16);
        }
        write_wav(&wav, 48_000, 2, &samples);
        assert!(has_native_audio_track(&wav));
        let decoded = super::super::extract_audio_pcm_16k(&wav).unwrap();
        assert_eq!(decoded.len(), 16_000);
        assert!(decoded.iter().any(|&s| s > 7000));
        assert!(decoded.iter().any(|&s| s < 9000));
    }

    #[test]
    fn decodes_aac_in_mp4_without_ffmpeg() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aac-lc-16k-mono.m4a");
        assert!(has_native_audio_track(&path));
        let decoded = decode_native_16k(&path, &AtomicBool::new(false)).unwrap();
        // Symphonia 0.5 decodes AAC frames at 1024 samples each; the 0.25 s
        // fixture (4,000 samples) yields five frames including encoder priming
        // and padding because the MP4 demuxer does not emit gapless trims.
        assert!(
            (4_000..=5_600).contains(&decoded.len()),
            "unexpected decoded length {}",
            decoded.len()
        );
        assert!(
            decoded.iter().any(|&s| s > 1_000),
            "decoded signal was silent"
        );
    }

    #[test]
    fn decodes_aac_in_mkv_without_ffmpeg() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aac-lc-16k-mono.mkv");
        assert!(has_native_audio_track(&path));
        let decoded = decode_native_16k(&path, &AtomicBool::new(false)).unwrap();
        assert!(
            (4_000..=5_600).contains(&decoded.len()),
            "unexpected decoded length {}",
            decoded.len()
        );
        assert!(
            decoded.iter().any(|&s| s > 1_000),
            "decoded signal was silent"
        );
    }

    #[test]
    fn native_decode_can_be_cancelled_before_start() {
        let dir = tempfile::tempdir().unwrap();
        let wav = dir.path().join("tone.wav");
        write_wav(&wav, 16_000, 1, &[1000_i16; 1600]);
        let cancel = AtomicBool::new(true);
        let decoded = decode_native_16k(&wav, &cancel).unwrap();
        assert!(decoded.is_empty());
    }
}
