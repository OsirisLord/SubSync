// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — implements ADR-003 encoding detection, override, and configurable BOM

//! Encoding detection (`chardetng` + `encoding_rs`) with explicit override and configurable BOM.

use crate::SubtitleError;
use chardetng::EncodingDetector;
use encoding_rs::Encoding;
use subsync_core::OutputEncoding;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];

/// Detect the character encoding of raw subtitle bytes.
/// Checks BOMs and strict UTF-8 first, then uses `chardetng` with an optional language TLD hint.
#[must_use]
pub fn detect_encoding(bytes: &[u8], lang_hint: Option<&str>) -> &'static Encoding {
    if bytes.starts_with(UTF8_BOM) {
        return encoding_rs::UTF_8;
    }
    if bytes.starts_with(UTF16_LE_BOM) {
        return encoding_rs::UTF_16LE;
    }
    if bytes.starts_with(UTF16_BE_BOM) {
        return encoding_rs::UTF_16BE;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return encoding_rs::UTF_8;
    }

    let mut detector = EncodingDetector::new();
    detector.feed(bytes, true);
    let tld = lang_hint.map(str::as_bytes);
    detector.guess(tld, true)
}

/// Decode raw subtitle bytes using an explicit override label or automatic detection.
pub fn decode_bytes(
    bytes: &[u8],
    override_encoding: Option<&str>,
    lang_hint: Option<&str>,
) -> Result<(String, &'static Encoding), SubtitleError> {
    let enc = if let Some(label) = override_encoding {
        Encoding::for_label(label.trim().as_bytes())
            .ok_or_else(|| SubtitleError::UnknownEncoding(label.to_string()))?
    } else {
        detect_encoding(bytes, lang_hint)
    };

    let (cow, actual_enc, _had_errors) = enc.decode(bytes);
    // Strip leading BOM char if present so line parsers work uniformly.
    let text = cow.strip_prefix('\u{FEFF}').unwrap_or(&cow).to_string();
    Ok((text, actual_enc))
}

/// Encode subtitle text according to the configured [`OutputEncoding`] policy.
#[must_use]
pub fn encode_text(
    text: &str,
    mode: &OutputEncoding,
    input_encoding: &'static Encoding,
) -> Vec<u8> {
    let clean = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    match mode {
        OutputEncoding::Utf8Bom => {
            let mut out = Vec::with_capacity(UTF8_BOM.len() + clean.len());
            out.extend_from_slice(UTF8_BOM);
            out.extend_from_slice(clean.as_bytes());
            out
        }
        OutputEncoding::Utf8 | OutputEncoding::Disabled => clean.as_bytes().to_vec(),
        OutputEncoding::SameAsInput => {
            // `encoding_rs` cannot encode UTF-16, so handle UTF-16 explicitly to
            // genuinely preserve the input encoding (with a BOM) instead of
            // silently falling back to UTF-8.
            if input_encoding == encoding_rs::UTF_16LE {
                encode_utf16(clean, UTF16_LE_BOM, u16::to_le_bytes)
            } else if input_encoding == encoding_rs::UTF_16BE {
                encode_utf16(clean, UTF16_BE_BOM, u16::to_be_bytes)
            } else {
                let (cow, _, _) = input_encoding.encode(clean);
                cow.into_owned()
            }
        }
    }
}

fn encode_utf16(text: &str, bom: &[u8], to_bytes: fn(u16) -> [u8; 2]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bom.len() + text.len() * 2);
    out.extend_from_slice(bom);
    for unit in text.encode_utf16() {
        out.extend_from_slice(&to_bytes(unit));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_utf8_bom_and_strips_prefix() {
        let mut raw = UTF8_BOM.to_vec();
        raw.extend_from_slice("1\n00:00:01,000 --> 00:00:02,000\nHello\n".as_bytes());
        let (text, enc) = decode_bytes(&raw, None, None).unwrap();
        assert_eq!(enc, encoding_rs::UTF_8);
        assert!(text.starts_with("1\n"));
    }

    #[test]
    fn encodes_utf8_with_and_without_bom() {
        let text = "hello";
        assert!(
            encode_text(text, &OutputEncoding::Utf8Bom, encoding_rs::UTF_8).starts_with(UTF8_BOM)
        );
        assert!(
            !encode_text(text, &OutputEncoding::Utf8, encoding_rs::UTF_8).starts_with(UTF8_BOM)
        );
    }

    #[test]
    fn supports_explicit_cp1254_turkish_override() {
        // "bırakayım" in Windows-1254 (ı = 0xFD)
        let raw = b"b\xfdrakay\xfdm";
        let (text, enc) = decode_bytes(raw, Some("windows-1254"), None).unwrap();
        assert_eq!(enc, encoding_rs::WINDOWS_1254);
        assert_eq!(text, "bırakayım");
    }

    #[test]
    fn rejects_unknown_override_label() {
        let err = decode_bytes(b"hi", Some("not-a-real-codec"), None).unwrap_err();
        assert!(matches!(err, SubtitleError::UnknownEncoding(_)));
    }

    #[test]
    fn decodes_utf16_with_bom_and_invalid_bytes_without_panicking() {
        let mut le = UTF16_LE_BOM.to_vec();
        for unit in "Hello \u{1F30D}".encode_utf16() {
            le.extend_from_slice(&unit.to_le_bytes());
        }
        let (text, enc) = decode_bytes(&le, None, None).unwrap();
        assert_eq!(enc, encoding_rs::UTF_16LE);
        assert_eq!(text, "Hello \u{1F30D}");

        let mut be = UTF16_BE_BOM.to_vec();
        for unit in "World".encode_utf16() {
            be.extend_from_slice(&unit.to_be_bytes());
        }
        let (text, enc) = decode_bytes(&be, None, None).unwrap();
        assert_eq!(enc, encoding_rs::UTF_16BE);
        assert_eq!(text, "World");

        // Arbitrary/truncated bytes must decode lossily rather than fail or panic.
        for bytes in [
            &[0xFF, 0xFE, 0x41][..],
            &[0xFE, 0xFF][..],
            &[0x80, 0x81, 0xC0, 0xFF][..],
            &[0xEF, 0xBB][..],
            &[][..],
        ] {
            let (text, _) = decode_bytes(bytes, None, None).unwrap();
            assert!(text.len() < 100);
        }
    }

    #[test]
    fn same_as_input_preserves_utf16_endianness_and_bom() {
        let text_in = "Merhaba dünya — 字幕";
        for (bom, enc, little_endian) in [
            (UTF16_LE_BOM, encoding_rs::UTF_16LE, true),
            (UTF16_BE_BOM, encoding_rs::UTF_16BE, false),
        ] {
            let mut raw = bom.to_vec();
            for unit in text_in.encode_utf16() {
                raw.extend_from_slice(&if little_endian {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                });
            }
            let (text, detected) = decode_bytes(&raw, None, None).unwrap();
            assert_eq!(detected, enc);
            assert_eq!(text, text_in);
            let encoded = encode_text(&text, &OutputEncoding::SameAsInput, detected);
            assert_eq!(encoded, raw);
        }
    }

    #[test]
    fn same_as_input_round_trips_windows_1254_and_disabled_strips_bom() {
        let raw = b"b\xfdrakay\xfdm";
        let (text, enc) = decode_bytes(raw, Some("windows-1254"), None).unwrap();
        let round_trip = encode_text(&text, &OutputEncoding::SameAsInput, enc);
        assert_eq!(round_trip, raw);

        let with_bom = "\u{FEFF}hello";
        assert_eq!(
            encode_text(with_bom, &OutputEncoding::Disabled, encoding_rs::UTF_8),
            b"hello"
        );
        assert_eq!(
            encode_text(with_bom, &OutputEncoding::Utf8, encoding_rs::UTF_8),
            b"hello"
        );
    }
}
