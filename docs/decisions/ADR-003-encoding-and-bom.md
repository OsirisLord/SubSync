# ADR-003: Encoding Detection, Override & Configurable UTF-8 BOM

- **Status:** Accepted
- **Date:** 2026-12-19

## Context
Short subtitle files in single-byte legacy encodings (CP1252, CP1254, CP1250) are inherently ambiguous for statistical detectors — no detector can guarantee 100% accuracy without context.

## Decision
1. Use pure-Rust `chardetng` + `encoding_rs` for automatic detection (with UTF-8 validation and BOM sniffing first).
2. Always expose a **user-selectable encoding override** and optional **language hint** in both CLI (`--encoding`) and GUI Advanced Settings.
3. Make **UTF-8 BOM output configurable** (`utf8_bom` | `utf8` | `same_as_input` | `disabled`) since some video players prefer UTF-8 without BOM while legacy players prefer UTF-8 with BOM.
4. Tests assert realistic behavior (BOM, UTF-8, unambiguous single-byte samples, and explicit override) rather than pretending short-text ambiguity is solved globally.
