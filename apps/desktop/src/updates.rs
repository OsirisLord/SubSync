// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — desktop integration for the checksum-verified updater
// and plain-language release notes formatter.

//! Update checks, plain-language release notes formatting, and safe hand-off
//! to the standalone Rust updater.

use std::path::{Path, PathBuf};
pub use subsync_updater::{
    InstallKind, RELEASES_PAGE_URL, ReleaseInfo, append_updater_log, detect_install_kind,
    fetch_latest_release, is_newer, updater_log_path, updates_temp_dir,
};

/// Plain-language release notes grouped for everyday users, with optional
/// technical details separated for power users.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormattedReleaseNotes {
    pub summary: String,
    pub technical: String,
}

/// Download and checksum-verify an update installer into the updater's temp
/// directory while reporting `(downloaded_bytes, total_bytes)` progress.
pub fn download_update(
    release: &ReleaseInfo,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let destination = updates_temp_dir();
    subsync_updater::download_verified_installer_with_progress(release, &destination, on_progress)
        .map_err(|err| err.to_string())
}

/// Verify an already downloaded installer against the release checksum.
pub fn verify_staged_update(release: &ReleaseInfo, installer: &Path) -> Result<(), String> {
    subsync_updater::verify_downloaded_installer(release, installer).map_err(|err| err.to_string())
}

/// Clean up a staged installer work directory if it lives under our temp folder.
pub fn cleanup_staged_installer(installer: &Path) {
    let temp_root = updates_temp_dir();
    if let Some(parent) = installer.parent()
        && parent.starts_with(&temp_root)
        && parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".subsync-update-"))
    {
        let _ = std::fs::remove_dir_all(parent);
    }
}

/// Return the installer size advertised by the release API (0 when unknown).
#[must_use]
pub fn installer_size(release: &ReleaseInfo) -> u64 {
    release
        .assets
        .iter()
        .find(|asset| asset.name.ends_with("-windows-x64-setup.exe"))
        .map_or(0, |asset| asset.size)
}

/// Classify the current running executable's directory.
#[must_use]
pub fn current_install_kind() -> InstallKind {
    std::env::current_exe().map_or(InstallKind::Manual, |exe| detect_install_kind(&exe))
}

/// Check whether the current installation directory is writable by this user.
#[must_use]
pub fn is_current_install_writable() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let clean = subsync_updater::strip_windows_verbatim_prefix(&exe);
    let Some(dir) = clean.parent() else {
        return false;
    };
    subsync_platform::check_file_writable(&dir.join(".subsync-write-test")).is_ok()
}

/// Strip markdown links, inline backticks, PR numbers, and commit hashes so
/// release notes read cleanly for non-technical users.
fn clean_note_line(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    // Strip bullet markers.
    for prefix in ["- ", "* ", "• "] {
        if let Some(rest) = text.strip_prefix(prefix) {
            text = rest.trim().to_string();
            break;
        }
    }
    // Strip markdown bold/italic wrappers.
    text = text.replace("**", "").replace("__", "");
    // Convert markdown links `[label](url)` -> `label`.
    while let Some(start) = text.find('[') {
        let Some(mid_rel) = text[start..].find("](") else {
            break;
        };
        let mid = start + mid_rel;
        let Some(end_rel) = text[mid + 2..].find(')') else {
            break;
        };
        let end = mid + 2 + end_rel;
        let label = text[start + 1..mid].to_string();
        text.replace_range(start..=end, &label);
    }
    // Strip inline backticks.
    text = text.replace('`', "");
    // Strip trailing GitHub PR/commit annotations like `in https://...`, `(#123)`, `by @user`.
    if let Some(idx) = text.find(" by @") {
        text.truncate(idx);
    }
    if let Some(idx) = text.find(" in https://") {
        text.truncate(idx);
    }
    // Remove parenthetical PR references like `(#42)` or `(PR #42)`.
    while let Some(open) = text.rfind('(') {
        let Some(close_rel) = text[open..].find(')') else {
            break;
        };
        let close = open + close_rel;
        let inside = text[open + 1..close].trim().to_ascii_lowercase();
        let is_pr = (inside.starts_with('#') && inside[1..].chars().all(|c| c.is_ascii_digit()))
            || (inside.starts_with("pr #") && inside[4..].chars().all(|c| c.is_ascii_digit()));
        if is_pr {
            text.replace_range(open..=close, "");
        } else {
            break;
        }
    }
    // Strip conventional commit prefixes (`feat:`, `fix(ui):`, `chore(release):`, etc.).
    let lower = text.to_ascii_lowercase();
    for prefix in [
        "feat", "fix", "perf", "refactor", "chore", "ci", "build", "docs", "test", "style",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if let Some(after_colon) = rest.strip_prefix(':') {
                let offset = text.len() - after_colon.len();
                text = text[offset..].trim().to_string();
                break;
            }
            if rest.starts_with('(')
                && let Some(close) = rest.find("):")
            {
                let offset = prefix.len() + close + 2;
                text = text[offset..].trim().to_string();
                break;
            }
        }
    }
    // Remove leading 7-40 char hex commit SHA if present.
    let first_word_end = text.find(' ').unwrap_or(text.len());
    let first_word = &text[..first_word_end];
    if (7..=40).contains(&first_word.len())
        && first_word.bytes().all(|b| b.is_ascii_hexdigit())
        && first_word.bytes().any(|b| b.is_ascii_digit())
    {
        text = text[first_word_end..].trim().to_string();
    }
    text = text.trim().trim_end_matches('.').to_string();
    if let Some(first) = text.chars().next() {
        let upper: String = first.to_uppercase().collect();
        text = format!("{upper}{}", &text[first.len_utf8()..]);
    }
    text
}

fn is_technical_or_chore(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    if lower.starts_with("chore")
        || lower.starts_with("ci:")
        || lower.starts_with("ci(")
        || lower.starts_with("build:")
        || lower.starts_with("build(")
        || lower.starts_with("refactor")
        || lower.starts_with("test:")
        || lower.starts_with("test(")
        || lower.starts_with("merge pull request")
        || lower.starts_with("full changelog:")
    {
        return true;
    }
    [
        "github actions",
        "workflow",
        "cargo.toml",
        "cargo.lock",
        "clippy",
        "rustfmt",
        "llvm-mingw",
        "winget",
        "inno setup",
        "subsync.iss",
        "adr-",
        "docker",
        "sha-256",
        "checksum manifest",
        "bump version",
        "prepare v",
        "commit pin",
        "schema 1.",
        "canonicalize",
        "verbatim",
        "rustc",
        "unit test",
        "integration test",
        "ci runner",
        "toolchain",
        "lockfile",
        "provenance",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        let mut cut: String = text.chars().take(max.saturating_sub(1)).collect();
        cut.push('…');
        cut
    } else {
        text.to_string()
    }
}

/// Format raw GitHub release notes into plain-language user sections
/// (**What's new**, **Fixes**, **Improvements**) plus a separate collapsed
/// **Technical details** block.
#[must_use]
pub fn format_release_notes_sections(body: &str) -> FormattedReleaseNotes {
    #[derive(Clone, Copy)]
    enum Section {
        New,
        Fixes,
        Improvements,
        Technical,
    }

    let mut whats_new: Vec<String> = Vec::new();
    let mut fixes: Vec<String> = Vec::new();
    let mut improvements: Vec<String> = Vec::new();
    let mut technical: Vec<String> = Vec::new();
    let mut section = Section::New;

    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Detect section headings (e.g. `## What's Changed`, `### Fixed`, `Highlights`).
        let heading = trimmed
            .trim_start_matches('#')
            .trim()
            .trim_end_matches(':')
            .to_ascii_lowercase();
        let looks_like_heading = trimmed.starts_with('#')
            || matches!(
                heading.as_str(),
                "new"
                    | "what's new"
                    | "highlights"
                    | "features"
                    | "added"
                    | "fixed"
                    | "fixes"
                    | "bug fixes"
                    | "improved"
                    | "improvements"
                    | "changed"
                    | "what's changed"
                    | "technical details"
                    | "notes"
                    | "removed"
                    | "new contributors"
            );
        if looks_like_heading {
            if heading.contains("fix") || heading.contains("bug") {
                section = Section::Fixes;
            } else if heading.contains("improv")
                || heading.contains("changed")
                || heading.contains("perf")
            {
                section = Section::Improvements;
            } else if heading.contains("technical")
                || heading.contains("note")
                || heading.contains("contributor")
                || heading.contains("removed")
            {
                section = Section::Technical;
            } else {
                section = Section::New;
            }
            continue;
        }

        // Keep original line for the technical log if it's a chore/internal change.
        if is_technical_or_chore(trimmed) || matches!(section, Section::Technical) {
            let tech_line = trimmed
                .trim_start_matches(['-', '*', '•'])
                .trim()
                .to_string();
            if !tech_line.is_empty() {
                technical.push(tech_line);
            }
            continue;
        }

        let cleaned = clean_note_line(trimmed);
        if cleaned.is_empty() {
            continue;
        }
        let lower_raw = trimmed.to_ascii_lowercase();
        let target = if lower_raw.starts_with("- feat")
            || lower_raw.starts_with("* feat")
            || lower_raw.starts_with("feat")
            || lower_raw.starts_with("- add")
            || lower_raw.starts_with("* add")
        {
            Section::New
        } else if lower_raw.starts_with("- fix")
            || lower_raw.starts_with("* fix")
            || lower_raw.starts_with("fix")
        {
            Section::Fixes
        } else if lower_raw.starts_with("- improv")
            || lower_raw.starts_with("* improv")
            || lower_raw.starts_with("- perf")
            || lower_raw.starts_with("perf")
        {
            Section::Improvements
        } else {
            section
        };

        match target {
            Section::New => whats_new.push(cleaned),
            Section::Fixes => fixes.push(cleaned),
            Section::Improvements => improvements.push(cleaned),
            Section::Technical => technical.push(cleaned),
        }
    }

    let mut summary_parts: Vec<String> = Vec::new();
    let push_section = |out: &mut Vec<String>, title: &str, items: &[String]| {
        if items.is_empty() {
            return;
        }
        let mut block = String::from(title);
        for item in items.iter().take(6) {
            block.push_str("\n• ");
            block.push_str(item);
        }
        out.push(block);
    };
    push_section(&mut summary_parts, "What's new", &whats_new);
    push_section(&mut summary_parts, "Fixes", &fixes);
    push_section(&mut summary_parts, "Improvements", &improvements);

    let summary = if summary_parts.is_empty() {
        "Reliability improvements and bug fixes for a smoother subtitle sync experience."
            .to_string()
    } else {
        truncate_chars(&summary_parts.join("\n\n"), 1200)
    };
    let technical_text = if technical.is_empty() {
        String::new()
    } else {
        truncate_chars(
            &technical
                .iter()
                .map(|line| format!("• {line}"))
                .collect::<Vec<_>>()
                .join("\n"),
            1500,
        )
    };

    FormattedReleaseNotes {
        summary,
        technical: technical_text,
    }
}

/// Extract display-ready plain-language release notes from a fetched [`ReleaseInfo`].
#[must_use]
pub fn release_notes(release: &ReleaseInfo) -> FormattedReleaseNotes {
    format_release_notes_sections(&release.body)
}

/// Spawn the adjacent updater process and verify it does not crash immediately.
///
/// When `interactive` is `true`, the verified installer opens its normal setup
/// wizard instead of closing `SubSync` silently (used for portable/dev/read-only
/// installs).
pub fn launch_updater(
    current_version: &str,
    installer: Option<&Path>,
    interactive: bool,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (current_version, installer, interactive);
        return Err("automatic installation is only supported on Windows".into());
    }

    #[cfg(windows)]
    {
        let app_exe = std::env::current_exe()
            .map(|p| subsync_updater::strip_windows_verbatim_prefix(&p))
            .map_err(|err| format!("could not locate application: {err}"))?;
        let updater = app_exe
            .parent()
            .ok_or_else(|| "application has no installation directory".to_string())?
            .join("subsync-updater.exe");
        if !updater.is_file() {
            return Err(format!("updater binary is missing: {}", updater.display()));
        }
        let mut command = subsync_platform::silent_command(&updater);
        command
            .args(["install", "--current-version", current_version, "--app-exe"])
            .arg(&app_exe);
        if let Some(installer) = installer {
            command
                .arg("--installer")
                .arg(subsync_updater::strip_windows_verbatim_prefix(installer));
        }
        if interactive {
            command.arg("--interactive");
        }
        let mut child = command
            .spawn()
            .map_err(|err| format!("could not start updater: {err}"))?;

        // Probe briefly so immediate launch/argument failures are reported in
        // the desktop UI instead of silently closing the application.
        std::thread::sleep(std::time::Duration::from_millis(350));
        if let Ok(Some(status)) = child.try_wait()
            && !status.success()
        {
            return Err(format!(
                "updater stopped before starting the installer (exit {status}). See {}",
                updater_log_path().display()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_with_prefix_and_prerelease() {
        assert!(is_newer("v0.2.0", "0.1.0"));
        assert!(is_newer("1.0.0", "v0.9.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("v0.1.0", "0.1.1"));
        assert!(is_newer("v0.2.0-beta.1", "0.1.9"));
        assert!(!is_newer("not-a-version", "0.1.0"));
    }

    #[test]
    fn formats_plain_language_notes_and_hides_chores_in_technical_section() {
        let raw = "\
## What's Changed
- feat: safer update installer with progress bar (#12) by @alice in https://github.com/OsirisLord/SubSync/pull/12
- fix(updater): stop closing without installing when updating on Windows (PR #14)
- ci: pin llvm-mingw SHA-256 in GitHub Actions workflow (#15)
- refactor: clean up Cargo.toml workspace dependencies
- **Full Changelog**: https://github.com/OsirisLord/SubSync/compare/v0.1.3...v0.1.4
";
        let formatted = format_release_notes_sections(raw);
        assert!(formatted.summary.contains("What's new"));
        assert!(
            formatted
                .summary
                .contains("Safer update installer with progress bar")
        );
        assert!(formatted.summary.contains("Fixes"));
        assert!(
            formatted
                .summary
                .contains("Stop closing without installing when updating on Windows")
        );
        assert!(!formatted.summary.contains("#12"));
        assert!(!formatted.summary.contains("@alice"));
        assert!(!formatted.summary.contains("llvm-mingw"));
        assert!(!formatted.summary.contains("Cargo.toml"));
        assert!(formatted.technical.contains("llvm-mingw"));
        assert!(formatted.technical.contains("Cargo.toml"));
    }

    #[test]
    fn empty_or_chore_only_notes_produce_friendly_fallback() {
        let formatted = format_release_notes_sections("ci: update workflow\nchore: bump version");
        assert!(formatted.summary.contains("Reliability improvements"));
        assert!(formatted.technical.contains("update workflow"));
    }

    #[test]
    fn installer_size_uses_the_windows_installer_asset() {
        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: vec![
                subsync_updater::ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-portable.zip".into(),
                    browser_download_url: String::new(),
                    size: 99,
                },
                subsync_updater::ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe".into(),
                    browser_download_url: String::new(),
                    size: 4096,
                },
            ],
        };
        assert_eq!(installer_size(&release), 4096);
        let empty = ReleaseInfo {
            assets: Vec::new(),
            ..release
        };
        assert_eq!(installer_size(&empty), 0);
    }
}
