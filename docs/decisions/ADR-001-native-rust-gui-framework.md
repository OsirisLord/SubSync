# ADR-001: Native Rust GUI Framework (Slint)

- **Status:** Accepted
- **Date:** 2026-12-19
- **Supersedes:** Legacy Python/PyQt6 desktop GUI

## Context
The upstream AutoSubSync desktop application is written in Python with PyQt6. A pure-Rust port should keep the desktop shell lightweight, cross-platform, and free of large C++ Qt/WebView runtime dependencies while remaining easy to package on Windows and inside Linux containers. The GUI also needs to stay responsive while `ffmpeg`/`ffprobe`/sync engines run on worker threads.

## Decision
1. Use **Slint** (`slint` 1.x) for the native desktop UI in `apps/desktop`.
2. Use the **femtovg** renderer with a **software** fallback; do not enable the Skia renderer. This avoids large binary blobs and complex C++ build requirements.
3. Use Slint's built-in standard widgets plus custom components in `apps/desktop/ui/main.slint`; no Qt, PyQt, Electron, or Tauri/WebView2.
4. Keep all work off the UI thread: synchronization runs on `std::thread` with `std::sync::mpsc` progress events delivered through `slint::invoke_from_event_loop`. Do not add `tokio`.
5. Share all domain logic (pairing, subtitle conversion/shifting, encoding, config, engines, synchronization) through the workspace crates rather than duplicating it in UI code.
6. Persist user settings in the same JSON configuration file as the CLI (`AppConfig`), so CLI and GUI stay consistent.
7. Ship the desktop UI as part of the Windows llvm-mingw release (portable ZIP and Inno Setup installer) alongside `subsync-cli` and the standalone updater.

## Consequences
- No local Visual Studio or Qt SDK is needed to build the desktop binary.
- Slint generated code is isolated behind a scoped `mod ui` lint allow; hand-written UI wiring remains subject to workspace Clippy lints.
- Platform file dialogs use `rfd` (native Windows dialogs; XDG portal on Linux).
- Linux builds need X11/Wayland, EGL/OpenGL, xkbcommon, and fontconfig runtime libraries when using the graphical renderer.
