// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — notify-only GitHub release version check (ADR-004)

//! Notify-only update checks against the `SubSync` GitHub Releases API.
//!
//! Uses the Windows system `curl.exe` so the desktop binary keeps its
//! pure-Rust dependency set and never downloads or installs anything itself
//! (ADR-004: notify-only updates).

/// GitHub "latest release" API endpoint for the `SubSync` repository.
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/OsirisLord/SubSync/releases/latest";

/// GitHub releases page opened in the default browser.
pub const RELEASES_PAGE_URL: &str = "https://github.com/OsirisLord/SubSync/releases/latest";

/// Fetch the latest release tag (for example `v0.2.0`) using system `curl.exe`.
pub fn fetch_latest_tag() -> Result<String, String> {
    #[cfg(windows)]
    {
        let mut cmd = subsync_platform::silent_command("curl");
        cmd.args([
            "-fsSL",
            "--max-time",
            "6",
            "-H",
            "User-Agent: SubSync",
            RELEASES_API_URL,
        ]);
        let output = cmd
            .output()
            .map_err(|err| format!("could not start curl: {err}"))?;
        if !output.status.success() {
            return Err("no published release found or network unavailable".into());
        }
        let body = String::from_utf8_lossy(&output.stdout);
        let value: serde_json::Value =
            serde_json::from_str(&body).map_err(|err| format!("invalid update response: {err}"))?;
        let tag = value
            .get("tag_name")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| "update response is missing tag_name".to_string())?;
        Ok(tag.trim().to_string())
    }
    #[cfg(not(windows))]
    {
        Err("update checks are only enabled on Windows for now".into())
    }
}

/// Parse up to three numeric version components, ignoring a leading `v`/`V`
/// and any pre-release/build suffix after `-` or `+`.
fn parse_version(raw: &str) -> [u64; 3] {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or("");
    let mut parts = [0u64; 3];
    for (slot, token) in parts.iter_mut().zip(core.split('.')) {
        let digits: String = token.chars().take_while(char::is_ascii_digit).collect();
        *slot = digits.parse().unwrap_or(0);
    }
    parts
}

/// Return true when `remote` is a newer semantic version than `current`.
#[must_use]
pub fn is_newer(remote: &str, current: &str) -> bool {
    parse_version(remote) > parse_version(current)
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
