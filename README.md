<p align="center">
  <img src="apps/desktop/ui/assets/logo/subsync-wordmark.svg" alt="SubSync" width="300">
</p>

<h3 align="center">Movie night shouldn't be ruined by subtitles showing up three seconds late.</h3>

<p align="center">
  SubSync listens to your video and snaps your subtitles back into place in seconds — no accounts, no ads, no tinkering with settings.
</p>

<p align="center">
  <a href="https://subsync-app.pages.dev/download/windows/">
    <img src="https://img.shields.io/badge/Download_for_Windows-Latest_Release-0067C0?style=for-the-badge&logo=windows11&logoColor=white" alt="Download for Windows">
  </a>
</p>

<p align="center">
  <a href="https://github.com/OsirisLord/SubSync/releases"><img src="https://img.shields.io/github/v/release/OsirisLord/SubSync?display_name=tag&sort=semver&color=2DD4BF&labelColor=0B1220&label=Release" alt="Latest release"></a>
  <a href="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml"><img src="https://github.com/OsirisLord/SubSync/actions/workflows/ci.yml/badge.svg" alt="Windows CI"></a>
  <a href="https://github.com/OsirisLord/SubSync/blob/main/LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0--or--later-0F7B0F?labelColor=0B1220" alt="GPL-3.0-or-later"></a>
  <img src="https://img.shields.io/badge/Platform-Windows_10_%2F_11_(x64)-1E293B?labelColor=0B1220" alt="Windows 10/11 x64">
  <a href="https://github.com/sponsors/OsirisLord"><img src="https://img.shields.io/badge/Sponsor-GitHub-EA4AAA?logo=github-sponsors&logoColor=white&labelColor=0B1220" alt="Sponsor on GitHub"></a>
</p>

<p align="center">
  <a href="https://subsync-app.pages.dev/download/windows/"><strong>⬇️ Download Installer</strong></a> ·
  <a href="https://github.com/OsirisLord/SubSync/releases">All releases &amp; portable ZIP</a> ·
  <a href="CHANGELOG.md">What's new</a> ·
  <a href="https://subsync-app.pages.dev/">Official website</a>
</p>

---

## 🍿 Why SubSync exists

You press play, make popcorn, dim the lights… and the very first line of dialogue hits **four seconds early**. Or even worse, it starts fine and slowly drifts out of sync halfway through the movie.

Different video cuts, removed intros, ad breaks, and frame-rate mismatches break subtitles all the time. **SubSync** fixes them for you in three clicks—while keeping your original subtitle file safely untouched.

## ⚡ How it works (in 3 steps)

1. **Drop your video** (or your subtitle) onto the SubSync window. SubSync automatically finds a matching subtitle right next to it and shows clear **Movie or audio** and **Subtitle file** cards.
2. **Click `Fix subtitles`.** SubSync lines up the dialogue directly against the audio (or another synced subtitle) and saves a clean copy next to your file.
3. **Preview & play.** Check the synced first line right in the app—nudge by **±0.5 s** or use **Fix timing** under **Still out of sync?** if it was made for a different frame rate—then press play!

## ✨ Showcase

<p align="center">
  <img src="docs/screenshots/sync-ready.png" alt="SubSync main window with a video and subtitle ready to sync" width="840">
</p>

<p align="center">
  <img src="docs/screenshots/review-fix.png" alt="SubSync optional cleanup card catching overlapping lines, very short lines, and text encoding before syncing" width="410">
  &nbsp;&nbsp;
  <img src="docs/screenshots/synced.png" alt="SubSync completion screen with first-line preview, Still out of sync timing fixes, and Open folder action" width="410">
</p>

<p align="center">
  <img src="apps/desktop/ui/assets/logo/subsync-mark-256.png" alt="SubSync app icon — flat high-contrast timeline mark" width="112">
  <br>
  <em>SubSync's crisp flat icon scales cleanly from 16×16 taskbar badges to 256×256 HiDPI displays on Windows 10 &amp; 11.</em>
</p>

| What you get | Why it feels effortless |
| :--- | :--- |
| 🎬 **Clear movie & subtitle slots** | Always know which file is ready, which was auto-matched, and what's still missing. |
| 🛡️ **Safe by default** | Your original subtitle stays untouched; SubSync saves a new `.synced` copy beside it. |
| 🧹 **Optional cleanup with Undo** | Catches overlapping lines, broken encoding, and super-short flashes before syncing. |
| ⏱️ **Still out of sync? fixes** | Nudge by `±0.5 s` when everything is shifted, or correct film-speed drift (`23.976 ↔ 25 fps`) when timing gets worse over time. |
| 🔄 **Built-in safe updates** | Checks for updates, downloads with live progress, verifies the file, and asks before restarting. |
| 📦 **Zero extra setup** | Works natively on Windows and no FFmpeg needed for common MP3/AAC/FLAC/WAV/MKV files. |

## ⬇️ Download for Windows

- **Recommended — Installer:** Download and install from the **[official Windows download page](https://subsync-app.pages.dev/download/windows/)**, or grab `SubSync-<version>-windows-x64-setup.exe` directly from the **[latest GitHub Release](https://github.com/OsirisLord/SubSync/releases/latest)**. Installs per-user by default with Start Menu shortcuts.
- **Portable ZIP:** Prefer not to install? Grab `SubSync-<tag>-windows-x64-portable.zip` from **[All Releases](https://github.com/OsirisLord/SubSync/releases)**, extract it anywhere, and run `subsync-desktop.exe`.
- **WinGet:** Install from the community repository with `winget install --id OsirisLord.SubSync --exact` (currently v0.1.3; see the **[WinGet manifest](https://github.com/microsoft/winget-pkgs/tree/master/manifests/o/OsirisLord/SubSync)**).

> **Windows SmartScreen note:** Community builds may show an "unknown publisher" prompt until code-signing secrets are configured. You can always verify the matching `.sha256` file published beside every release download.

## 💛 Support SubSync

If SubSync saved your movie night, optional support helps keep development going:

- **GitHub Sponsors:** [github.com/sponsors/OsirisLord](https://github.com/sponsors/OsirisLord)
- **PayPal:** [paypal.me/AhmedElMekawi](https://paypal.me/AhmedElMekawi)
---

<details>
<summary><strong>🛠️ Troubleshooting &amp; FAQ</strong></summary>

- **Video sync says it needs FFmpeg.** Common formats (MP3, AAC/M4A/MP4, FLAC, WAV, Ogg Vorbis, and MKV with those codecs) work out of the box. For less common codecs like AC3 or DTS—or for extracting embedded subtitle tracks—install `ffmpeg` / `ffprobe` and make sure they're on your `PATH`.
- **Image-based subtitles (`.sup`, `.idx`, VobSub `.sub`) aren't synced.** Those files store pictures of text instead of readable dialogue, so they need OCR first. SubSync detects them honestly and lets you know right away.
- **An update says it couldn't finish.** Make sure you have internet access and `subsync-updater.exe` sits beside `subsync-desktop.exe`. Portable copies and developer builds open the setup wizard instead of overwriting your folder automatically. Full diagnostic logs are written to `%TEMP%\SubSync\updates\updater.log`.
- **Subtitle-to-subtitle sync can't find `alass`.** Re-extract or reinstall SubSync so `resources\alass-bin\alass-cli.exe` stays next to the app, or choose the built-in `ffsubsync` engine in Settings.
- **SmartScreen warns about the installer.** Releases are unsigned unless repository signing secrets are configured. Verify the matching `.sha256` checksum on the release page.

</details>

<details>
<summary><strong>🔄 How in-app updates work</strong></summary>

SubSync checks stable releases on GitHub and never silently replaces your app:

1. **Check** — looks up the latest stable `vMAJOR.MINOR.PATCH` release and shows plain-language release notes (**What's new**, **Fixes**, **Improvements**), with a collapsed **Technical details** toggle.
2. **Download & verify** — downloads inside SubSync with live byte progress and verifies the SHA-256 checksum before touching anything. Bad or tampered files are discarded immediately.
3. **Install safely** — installed copies show a clear **Restart to finish updating** button and reopen automatically. Portable, read-only, and developer folders open the standard setup wizard instead.
4. **Recover cleanly** — if anything goes wrong, SubSync keeps working, writes diagnostics to `%TEMP%\SubSync\updates\updater.log`, and offers **Retry** and **Manual download** buttons.

</details>

<details>
<summary><strong>💻 Command-line (CLI) &amp; automation</strong></summary>

Every packaged Windows download includes `subsync-cli.exe` for scripts, media servers (Sonarr, Radarr, Jellyfin, Plex), and batch folders:

```powershell
subsync-cli sync video.mkv subs.srt -o synced.srt --json
subsync-cli sync reference.srt subs.srt
subsync-cli shift subs.srt 1500 -o shifted.srt
subsync-cli convert subs.vtt -o subs.srt
subsync-cli repair subs.srt --strip-hi -o repaired.srt
subsync-cli retime subs.srt --from-fps 23.976 --to-fps 25 -o retimed.srt
subsync-cli batch --folder .\episodes --recursive --repair --json
```

See [`docs/automation-hooks.md`](docs/automation-hooks.md) for post-processing recipes and exit codes.

</details>

<details>
<summary><strong>🧱 Developer, build &amp; contributing notes</strong></summary>

SubSync is written in **Rust (edition 2024)** with a native **Slint** desktop interface aligned with Windows 11 Fluent Design. Both `subsync-desktop` and `subsync-cli` share the same pure-Rust engine, subtitle, media, and job crates.

- **Build guide (Windows / LLVM-MinGW):** [`docs/BUILDING.md`](docs/BUILDING.md)
- **Architecture &amp; ADRs:** [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) &amp; [`docs/decisions/`](docs/decisions)
- **Testing &amp; QA:** [`docs/TESTING.md`](docs/TESTING.md), [`docs/TESTING_PLAN.md`](docs/TESTING_PLAN.md), [`docs/QA_REPORT.md`](docs/QA_REPORT.md)
- **Optional Docker images:** [`docs/DOCKER.md`](docs/DOCKER.md)
- **Contributing &amp; security:** [`CONTRIBUTING.md`](CONTRIBUTING.md) &amp; [`SECURITY.md`](SECURITY.md)

```powershell
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
$env:Path = "C:\rust\llvm-mingw-20261215-ucrt-x86_64\bin;$env:Path"
$sysroot = (rustc --print sysroot)
$env:LIBRARY_PATH = "$sysroot\lib\rustlib\x86_64-pc-windows-gnu\lib\self-contained"

cargo fmt --all -- --check
cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu --locked -- -D warnings
cargo test --workspace --target x86_64-pc-windows-gnu --locked
cargo build --release --locked --target x86_64-pc-windows-gnu -p subsync-cli -p subsync-desktop -p subsync-updater
```

</details>

<details>
<summary><strong>📜 License &amp; acknowledgements</strong></summary>

SubSync is free and open-source software licensed under **GPL-3.0-or-later** ([`LICENSE`](LICENSE)).

- Derived from AutoSubSync by Deniz Safak (`GPL-3.0-or-later`); see [`NOTICE`](NOTICE) and [`THIRD_PARTY_LICENSES`](THIRD_PARTY_LICENSES).
- Built with [Slint](https://slint.dev), Symphonia, `rustfft`, optional `ffmpeg`/`ffprobe`, and the bundled GPL-licensed `alass` binary.
- Localization note: the desktop interface is currently English-only; `language_hint` continues to guide subtitle encoding detection.

</details>
