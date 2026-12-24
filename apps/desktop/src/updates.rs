// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — desktop integration for the checksum-verified updater

//! Update checks and the hand-off to the standalone Rust updater.

pub use subsync_updater::{RELEASES_PAGE_URL, ReleaseInfo, fetch_latest_release, is_newer};

/// Trim and bound GitHub release notes for display inside the About overlay.
#[must_use]
pub fn format_update_notes(body: &str) -> String {
    let trimmed = body.trim();
    if trimmed.chars().count() > 900 {
        let mut text: String = trimmed.chars().take(899).collect();
        text.push('…');
        text
    } else {
        trimmed.to_string()
    }
}

/// Extract display-ready release notes from a fetched [`ReleaseInfo`].
#[must_use]
pub fn release_notes(release: &ReleaseInfo) -> String {
    format_update_notes(&release.body)
}

/// Start the adjacent updater and return immediately. The desktop process
/// exits after this succeeds so the installer can replace locked binaries.
pub fn launch_updater(current_version: &str) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = current_version;
        return Err("automatic installation is only supported on Windows".into());
    }

    #[cfg(windows)]
    {
        let app_exe = std::env::current_exe()
            .map_err(|err| format!("could not locate application: {err}"))?;
        let updater = app_exe
            .parent()
            .ok_or_else(|| "application has no installation directory".to_string())?
            .join("subsync-updater.exe");
        if !updater.is_file() {
            return Err(format!("updater binary is missing: {}", updater.display()));
        }
        subsync_platform::silent_command(updater)
            .args(["install", "--current-version", current_version, "--app-exe"])
            .arg(app_exe)
            .spawn()
            .map_err(|err| format!("could not start updater: {err}"))?;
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
    fn formats_and_truncates_release_notes() {
        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: "  Hello world  ".into(),
            assets: Vec::new(),
        };
        assert_eq!(release_notes(&release), "Hello world");
        let long = "a".repeat(1200);
        let formatted = format_update_notes(&long);
        assert_eq!(formatted.chars().count(), 900);
        assert!(formatted.ends_with('…'));
    }
}
