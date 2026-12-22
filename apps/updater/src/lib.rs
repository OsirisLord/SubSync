// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — checksum-verified GitHub release updater

//! Small, dependency-light update support for the Windows distribution.
//!
//! Network transport intentionally uses the Windows `curl.exe` that is present
//! on supported Windows installations. Release selection, URL allow-listing,
//! checksum parsing, and verification remain in Rust so an update can never be
//! launched before its exact release asset has been verified.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use subsync_platform::silent_command;
use thiserror::Error;

pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/OsirisLord/SubSync/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/OsirisLord/SubSync/releases/latest";
const INSTALLER_SUFFIX: &str = "-windows-x64-setup.exe";

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("update checks are only supported on Windows")]
    UnsupportedPlatform,
    #[error("could not start curl: {0}")]
    StartCurl(#[source] std::io::Error),
    #[error("curl failed: {0}")]
    CurlFailed(String),
    #[error("invalid release metadata: {0}")]
    InvalidMetadata(String),
    #[error("release does not contain a Windows x64 installer and matching checksum")]
    MissingInstaller,
    #[error("unsafe download URL: {0}")]
    UnsafeUrl(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("downloaded installer checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("checksum file has no entry for {0}")]
    MissingChecksum(String),
    #[error("checksum file contains conflicting entries for {0}")]
    ConflictingChecksums(String),
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseInfo {
    #[serde(rename = "tag_name")]
    pub tag: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
}

#[must_use]
pub fn is_newer(remote: &str, current: &str) -> bool {
    parse_version(remote) > parse_version(current)
}

/// Fetch the latest non-draft, non-prerelease release from the fixed repository.
pub fn fetch_latest_release() -> Result<ReleaseInfo, UpdateError> {
    #[cfg(not(windows))]
    {
        return Err(UpdateError::UnsupportedPlatform);
    }

    #[cfg(windows)]
    {
        let body = curl_bytes(RELEASES_API_URL, 10)?;
        let release: ReleaseInfo = serde_json::from_slice(&body)
            .map_err(|err| UpdateError::InvalidMetadata(err.to_string()))?;
        if release.draft || release.prerelease || !is_semver_tag(&release.tag) {
            return Err(UpdateError::InvalidMetadata(
                "latest release is not a stable semantic-versioned release".into(),
            ));
        }
        Ok(release)
    }
}

/// Download and verify the current release's Inno Setup installer.
///
/// The checksum is selected by the exact installer filename. A checksum for a
/// different artifact, a non-HTTPS URL, or an unexpected GitHub host is rejected.
pub fn download_verified_installer(
    release: &ReleaseInfo,
    destination_dir: &Path,
) -> Result<PathBuf, UpdateError> {
    let version = normalized_version(&release.tag)
        .ok_or_else(|| UpdateError::InvalidMetadata("invalid release tag".into()))?;
    let installer_name = format!("SubSync-{version}{INSTALLER_SUFFIX}");
    let checksum_name = format!("{installer_name}.sha256");
    let installer = release
        .assets
        .iter()
        .find(|asset| asset.name == installer_name)
        .ok_or(UpdateError::MissingInstaller)?;
    let checksum = release
        .assets
        .iter()
        .find(|asset| asset.name == checksum_name)
        .ok_or(UpdateError::MissingInstaller)?;
    validate_download_url(&installer.browser_download_url)?;
    validate_download_url(&checksum.browser_download_url)?;

    fs::create_dir_all(destination_dir)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work_dir = destination_dir.join(format!(".subsync-update-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&work_dir)?;
    let installer_path = work_dir.join(&installer_name);
    let checksum_path = work_dir.join(&checksum_name);

    let result = (|| {
        download_file(&installer.browser_download_url, &installer_path, 300)?;
        download_file(&checksum.browser_download_url, &checksum_path, 30)?;
        verify_checksum(&installer_path, &checksum_path, &installer_name)?;
        Ok(installer_path.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    result
}

/// Create a lock that prevents two updater processes from operating at once.
pub fn acquire_update_lock(install_dir: &Path) -> Result<File, UpdateError> {
    let lock_path = install_dir.join(".subsync-update.lock");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock_path)
        .map_err(|err| {
            if err.kind() == std::io::ErrorKind::AlreadyExists {
                UpdateError::Io(std::io::Error::new(
                    std::io::ErrorKind::WouldBlock,
                    "another update is already in progress",
                ))
            } else {
                UpdateError::Io(err)
            }
        })
}

/// Remove the lock created by [`acquire_update_lock`].
pub fn release_update_lock(install_dir: &Path) {
    let _ = fs::remove_file(install_dir.join(".subsync-update.lock"));
}

/// Verify the exact checksum entry for one downloaded artifact.
pub fn verify_checksum(
    artifact_path: &Path,
    checksum_path: &Path,
    artifact_name: &str,
) -> Result<(), UpdateError> {
    let expected = parse_checksum_file(checksum_path, artifact_name)?;
    let actual = sha256_file(artifact_path)?;
    if expected != actual {
        return Err(UpdateError::ChecksumMismatch { expected, actual });
    }
    Ok(())
}

fn parse_checksum_file(path: &Path, artifact_name: &str) -> Result<String, UpdateError> {
    let file = File::open(path)?;
    let reader = BufReader::new(file);
    let mut found: Option<String> = None;
    for line in reader.lines() {
        let line = line?;
        let mut fields = line.split_whitespace();
        let Some(hash) = fields.next() else { continue };
        let Some(name) = fields.next() else { continue };
        let name = name.strip_prefix('*').unwrap_or(name);
        if name != artifact_name {
            continue;
        }
        if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(UpdateError::InvalidMetadata(format!(
                "invalid SHA-256 entry for {artifact_name}"
            )));
        }
        let hash = hash.to_ascii_lowercase();
        if found.as_deref().is_some_and(|previous| previous != hash) {
            return Err(UpdateError::ConflictingChecksums(artifact_name.into()));
        }
        found = Some(hash);
    }
    found.ok_or_else(|| UpdateError::MissingChecksum(artifact_name.into()))
}

fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn download_file(url: &str, destination: &Path, timeout_seconds: u64) -> Result<(), UpdateError> {
    validate_download_url(url)?;
    let partial = destination.with_extension("download");
    let output = curl_command(url, &partial, timeout_seconds)?;
    if !output.status.success() {
        let _ = fs::remove_file(&partial);
        return Err(UpdateError::CurlFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    fs::rename(partial, destination)?;
    Ok(())
}

fn curl_bytes(url: &str, timeout_seconds: u64) -> Result<Vec<u8>, UpdateError> {
    validate_download_url(url)?;
    let output = silent_command("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout_seconds.to_string(),
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: SubSync-Updater",
            url,
        ])
        .output()
        .map_err(UpdateError::StartCurl)?;
    if !output.status.success() {
        return Err(UpdateError::CurlFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(output.stdout)
}

fn curl_command(
    url: &str,
    destination: &Path,
    timeout_seconds: u64,
) -> Result<std::process::Output, UpdateError> {
    silent_command("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "3",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout_seconds.to_string(),
            "-o",
        ])
        .arg(destination)
        .arg(url)
        .output()
        .map_err(UpdateError::StartCurl)
}

fn validate_download_url(url: &str) -> Result<(), UpdateError> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(UpdateError::UnsafeUrl(url.into()));
    };
    let host = rest
        .split('/')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if host != "github.com" && host != "objects.githubusercontent.com" {
        return Err(UpdateError::UnsafeUrl(url.into()));
    }
    Ok(())
}

fn normalized_version(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    if is_semver_tag(trimmed) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

fn is_semver_tag(raw: &str) -> bool {
    let Some(version) = normalized_version_without_recursion(raw) else {
        return false;
    };
    let mut parts = version.split('.');
    let valid = (0..3).all(|_| {
        parts
            .next()
            .is_some_and(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
    }) && parts.next().is_none();
    valid
}

fn normalized_version_without_recursion(raw: &str) -> Option<&str> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or("");
    (!core.is_empty()).then_some(core)
}

fn parse_version(raw: &str) -> [u64; 3] {
    let Some(core) = normalized_version_without_recursion(raw) else {
        return [0; 3];
    };
    let mut parts = [0_u64; 3];
    for (slot, token) in parts.iter_mut().zip(core.split('.')) {
        *slot = token.parse().unwrap_or(0);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.0", "0.1.9"));
        assert!(!is_newer("v0.1.0", "0.1.0"));
        assert!(!is_newer("not-a-version", "0.1.0"));
    }

    #[test]
    fn verifies_exact_named_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let artifact = dir.path().join("SubSync-0.1.0-windows-x64-setup.exe");
        let checksum = dir.path().join("artifact.sha256");
        fs::write(&artifact, b"subsync").unwrap();
        let hash = sha256_file(&artifact).unwrap();
        let mut file = File::create(&checksum).unwrap();
        writeln!(
            file,
            "{hash}  {}",
            artifact.file_name().unwrap().to_string_lossy()
        )
        .unwrap();
        verify_checksum(
            &artifact,
            &checksum,
            artifact.file_name().unwrap().to_str().unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn rejects_untrusted_urls() {
        assert!(validate_download_url("http://github.com/a").is_err());
        assert!(validate_download_url("https://example.com/a").is_err());
        assert!(validate_download_url("https://github.com/a").is_ok());
    }
}
