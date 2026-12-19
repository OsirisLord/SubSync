# Phase 0 — Legacy Python Baseline Triage

**Baseline command:** `python -m unittest discover -s tests` (HEAD `865e989`, Python 3.13.5, Windows 11)
**Result:** `TOTAL=260, FAIL=14, ERR=30, SKIP=5`

## Installed vs Missing Python Dependencies
- **Installed:** `charset_normalizer`, `rich`, `requests`, `psutil`, `platformdirs`, `onnxruntime`
- **Missing:** `PyQt6`, `chardet`, `faust_cchardet`, `ffsubsync`, `autosubsync`, `soundfile`, `static_ffmpeg`

## Root-Cause Breakdown
| Category | Count | Details |
|---|---:|---|
| Missing `PyQt6` (stubbed `_StubClass`) | 27 errors | Tests import Qt stubs lacking `instance`, `StandardButton`, `quit`, etc. |
| Missing external Python packages | 3 errors | `static_ffmpeg`, `ffsubsync`, `ffmpeg` not installed |
| Missing `chardet` / `faust-cchardet` | 3 failures | `test_subtitle_encoding.py` fell back to `charset_normalizer` only |
| Missing sync engines (`ffsubsync`/`autosubsync`) | 2 failures | `test_autosubsync_ass_conversion`, `test_ffsubsync_onnx_silero_vad_sync` |
| POSIX/macOS path mocking on Windows | 8 failures | `test_portable_mode.py` asserts Unix paths/symlinks on Windows host |
| Windows ACL/admin behavior | 1 failure | `test_check_file_writable_permission_denied` |
| **Confirmed core logic bugs** | **0** | No confirmed core pairing/shift/conversion defects in baseline |

## Conclusion
The 44 baseline failures are environment/dependency/cross-platform-mocking mismatches, not confirmed logic bugs.
Encoding detection for short CP1252/CP1254/CP1250 files remains inherently ambiguous across detectors; therefore ADR-003 mandates a user-selectable encoding override and configurable UTF-8 BOM output.
