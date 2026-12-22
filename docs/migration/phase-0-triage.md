# Phase 0 — Legacy Python Baseline Triage

This is a historical record of the last legacy-Python baseline run. It is not a
current release gate: the Python implementation was removed after this run and
the Rust fixtures under `tests/fixtures` were retained for migration parity.

**Baseline command:** `C:\Users\Ahmed Mekawi\AppData\Local\Programs\Python\Python313\python.exe -m pytest tests -q` (Python 3.13.5, Windows)
**Result:** `74 passed, 178 failed, 22 skipped, 34 errors, 15 warnings`

## Installed vs Missing Python Dependencies
- **Installed:** `charset_normalizer`, `rich`, `requests`, `psutil`, `platformdirs`, `onnxruntime`
- **Missing:** `PyQt6`, `chardet`, `faust_cchardet`, `ffsubsync`, `subsync`, `soundfile`, `static_ffmpeg`

## Root-Cause Breakdown
| Category | Count | Details |
|---|---:|---|
| Missing `PyQt6` (stubbed `_StubClass`) | 27 errors | Tests import Qt stubs lacking `instance`, `StandardButton`, `quit`, etc. |
| Missing external Python packages | 3 errors | `static_ffmpeg`, `ffsubsync`, `ffmpeg` not installed |
| Missing `chardet` / `faust-cchardet` | 3 failures | `test_subtitle_encoding.py` fell back to `charset_normalizer` only |
| Missing sync engines (`ffsubsync`/`subsync`) | 2 failures | `test_subsync_ass_conversion`, `test_ffsubsync_onnx_silero_vad_sync` |
| POSIX/macOS path mocking on Windows | 8 failures | `test_portable_mode.py` asserts Unix paths/symlinks on Windows host |
| Windows ACL/admin behavior | 1 failure | `test_check_file_writable_permission_denied` |
| **Confirmed core logic bugs** | **0** | No confirmed core pairing/shift/conversion defects in baseline |

## Conclusion
The failed legacy run was dominated by missing PyQt6 and optional media/sync
packages, Windows permission behavior, and platform-specific path assumptions.
It did not provide a clean legacy release gate. The Rust workspace tests and
Windows packaging checks are the authoritative gates after migration.
Encoding detection for short CP1252/CP1254/CP1250 files remains inherently ambiguous across detectors; therefore ADR-003 mandates a user-selectable encoding override and configurable UTF-8 BOM output.
