// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — desktop integration for the checksum-verified updater

//! Update checks and the hand-off to the standalone Rust updater.

pub use subsync_updater::{RELEASES_PAGE_URL, ReleaseInfo, fetch_latest_release, is_newer};

/// Download and checksum-verify an update installer into the updater's temp
/// directory while reporting `(downloaded_bytes, total_bytes)` progress.
pub fn download_update(
    release: &ReleaseInfo,
    on_progress: impl FnMut(u64, u64),
) -> Result<std::path::PathBuf, String> {
    let destination = std::env::temp_dir().join("SubSync").join("updates");
    subsync_updater::download_verified_installer_with_progress(release, &destination, on_progress)
        .map_err(|err| err.to_string())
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
///
/// When `installer` is provided the updater re-verifies that already
/// downloaded installer against the release checksum before running it.
pub fn launch_updater(
    current_version: &str,
    installer: Option<&std::path::Path>,
) -> Result<(), String> {
    #[cfg(not(windows))]
    {
        let _ = (current_version, installer);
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
        let mut command = subsync_platform::silent_command(updater);
        command
            .args(["install", "--current-version", current_version, "--app-exe"])
            .arg(app_exe);
        if let Some(installer) = installer {
            command.arg("--installer").arg(installer);
        }
        command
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
