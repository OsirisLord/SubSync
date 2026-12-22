// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — desktop integration for the checksum-verified updater

//! Update checks and the hand-off to the standalone Rust updater.

pub use subsync_updater::{fetch_latest_release, is_newer, RELEASES_PAGE_URL};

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
}
