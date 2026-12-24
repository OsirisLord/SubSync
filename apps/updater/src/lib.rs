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
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use subsync_platform::silent_command;
use thiserror::Error;

pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/OsirisLord/SubSync/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/OsirisLord/SubSync/releases/latest";
const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/OsirisLord/SubSync/releases/download/";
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
    pub body: String,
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
        validate_stable_release(&release)?;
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
    validate_stable_release(release)?;
    let version = normalized_version(&release.tag)
        .ok_or_else(|| UpdateError::InvalidMetadata("invalid release tag".into()))?;
    let installer_name = format!("SubSync-{version}{INSTALLER_SUFFIX}");
    let checksum_name = format!("{installer_name}.sha256");
    let installer = unique_asset(release, &installer_name)?;
    let checksum = unique_asset(release, &checksum_name)?;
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

/// Locks older than this are assumed to have been left behind by a crashed or
/// power-interrupted updater and are recovered automatically.
const STALE_LOCK_AGE: Duration = Duration::from_hours(24);

fn create_lock(lock_path: &Path) -> std::io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(lock_path)
}

fn is_stale_lock(lock_path: &Path) -> bool {
    fs::metadata(lock_path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age >= STALE_LOCK_AGE)
}

/// Create a lock that prevents two updater processes from operating at once.
///
/// A lock older than [`STALE_LOCK_AGE`] is treated as left over from an
/// interrupted update and replaced, so a crash cannot permanently block
/// updates. Fresh locks always fail with `WouldBlock`.
pub fn acquire_update_lock(install_dir: &Path) -> Result<File, UpdateError> {
    let lock_path = install_dir.join(".subsync-update.lock");
    match create_lock(&lock_path) {
        Ok(file) => Ok(file),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            if is_stale_lock(&lock_path) {
                let _ = fs::remove_file(&lock_path);
                return create_lock(&lock_path).map_err(UpdateError::Io);
            }
            Err(UpdateError::Io(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "another update is already in progress",
            )))
        }
        Err(err) => Err(UpdateError::Io(err)),
    }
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
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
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
            "--",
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
    validate_download_url(url)?;
    silent_command("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--retry",
            "3",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout_seconds.to_string(),
            "-o",
        ])
        .arg(destination)
        .arg("--")
        .arg(url)
        .output()
        .map_err(UpdateError::StartCurl)
}

fn validate_stable_release(release: &ReleaseInfo) -> Result<(), UpdateError> {
    if release.draft || release.prerelease || !is_semver_tag(&release.tag) {
        return Err(UpdateError::InvalidMetadata(
            "latest release is not a stable semantic-versioned release".into(),
        ));
    }
    Ok(())
}

fn unique_asset<'a>(release: &'a ReleaseInfo, name: &str) -> Result<&'a ReleaseAsset, UpdateError> {
    let mut matches = release.assets.iter().filter(|asset| asset.name == name);
    let first = matches.next().ok_or(UpdateError::MissingInstaller)?;
    if matches.next().is_some() {
        return Err(UpdateError::InvalidMetadata(format!(
            "release contains duplicate asset named {name}"
        )));
    }
    Ok(first)
}

fn validate_download_url(url: &str) -> Result<(), UpdateError> {
    if url == RELEASES_API_URL {
        return Ok(());
    }
    let Some(rest) = url.strip_prefix(RELEASE_DOWNLOAD_PREFIX) else {
        return Err(UpdateError::UnsafeUrl(url.into()));
    };
    if rest.is_empty()
        || rest.contains(['?', '#', '\\'])
        || rest.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(UpdateError::UnsafeUrl(url.into()));
    }
    let mut segments = rest.split('/');
    let Some(tag) = segments.next() else {
        return Err(UpdateError::UnsafeUrl(url.into()));
    };
    let Some(asset) = segments.next() else {
        return Err(UpdateError::UnsafeUrl(url.into()));
    };
    if segments.next().is_some()
        || asset.is_empty()
        || asset == "."
        || asset == ".."
        || !is_semver_tag(tag)
    {
        return Err(UpdateError::UnsafeUrl(url.into()));
    }
    Ok(())
}

fn normalized_version(raw: &str) -> Option<String> {
    if !is_semver_tag(raw) {
        return None;
    }
    Some(raw.trim().trim_start_matches(['v', 'V']).to_string())
}

/// Strict stable semantic version: `MAJOR.MINOR.PATCH` with no pre-release or
/// build metadata and no leading zeroes in numeric components.
fn is_semver_tag(raw: &str) -> bool {
    let trimmed = raw.trim();
    let version = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let mut parts = version.split('.');
    (0..3).all(|_| {
        parts.next().is_some_and(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
                && part.parse::<u64>().is_ok()
        })
    }) && parts.next().is_none()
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
    fn rejects_untrusted_urls_and_bypass_attempts() {
        assert!(validate_download_url("http://github.com/a").is_err());
        assert!(validate_download_url("https://example.com/a").is_err());
        assert!(validate_download_url("https://github.com/a").is_err());
        assert!(
            validate_download_url(
                "https://github.com/OsirisLord/SubSync/releases/download/v0.1.1/SubSync-0.1.1-windows-x64-setup.exe"
            )
            .is_ok()
        );
        assert!(validate_download_url(RELEASES_API_URL).is_ok());
        for bad in [
            "https://github.com@evil.example/OsirisLord/SubSync/releases/download/v0.1.1/a.exe",
            "https://github.com.evil.example/OsirisLord/SubSync/releases/download/v0.1.1/a.exe",
            "https://github.com:443/OsirisLord/SubSync/releases/download/v0.1.1/a.exe",
            "https://github.com/OsirisLord/SubSync/releases/download/v0.1.1-beta/a.exe",
            "https://github.com/OsirisLord/SubSync/releases/download/v0.1.1/a.exe?redirect=evil",
            "https://github.com/OsirisLord/SubSync/releases/download/v0.1.1/..",
            "https://github.com/OsirisLord/SubSync/releases/download/v0.1.1/a/b.exe",
            "https://objects.githubusercontent.com/anything",
            "https://github.com/OsirisLord/Other/releases/download/v0.1.1/a.exe",
        ] {
            assert!(validate_download_url(bad).is_err(), "accepted {bad}");
        }
    }

    #[test]
    fn rejects_non_stable_release_tags() {
        for tag in ["v0.1.1", "0.1.1", "V1.2.3"] {
            assert!(is_semver_tag(tag), "rejected {tag}");
        }
        for tag in [
            "",
            "v0.1",
            "v0.1.1-beta",
            "v0.1.1+build",
            "v0.1.1.2",
            "v01.1.1",
            "v0.1.x",
            "latest",
            "v-1.0.0",
        ] {
            assert!(!is_semver_tag(tag), "accepted {tag}");
        }
        let release = ReleaseInfo {
            tag: "v0.2.0-rc.1".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: Vec::new(),
        };
        assert!(matches!(
            validate_stable_release(&release),
            Err(UpdateError::InvalidMetadata(_))
        ));
        let draft = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: true,
            prerelease: false,
            body: String::new(),
            assets: Vec::new(),
        };
        assert!(matches!(
            validate_stable_release(&draft),
            Err(UpdateError::InvalidMetadata(_))
        ));
        let stable = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: Vec::new(),
        };
        assert!(validate_stable_release(&stable).is_ok());
    }

    #[test]
    fn rejects_checksum_mismatch_missing_and_conflicting_entries() {
        let dir = tempfile::tempdir().unwrap();
        let artifact = dir.path().join("SubSync-0.1.0-windows-x64-setup.exe");
        fs::write(&artifact, b"subsync").unwrap();
        let name = "SubSync-0.1.0-windows-x64-setup.exe";
        let checksum = dir.path().join("checksums.sha256");

        // Missing entry.
        fs::write(&checksum, "00  other.exe\n").unwrap();
        assert!(matches!(
            verify_checksum(&artifact, &checksum, name),
            Err(UpdateError::MissingChecksum(_))
        ));

        // Conflicting duplicate entries.
        fs::write(
            &checksum,
            format!("{} {name}\n{} {name}\n", "0".repeat(64), "1".repeat(64)),
        )
        .unwrap();
        assert!(matches!(
            verify_checksum(&artifact, &checksum, name),
            Err(UpdateError::ConflictingChecksums(_))
        ));

        // Malformed hash for the requested artifact.
        fs::write(&checksum, format!("nothex {name}\n")).unwrap();
        assert!(matches!(
            verify_checksum(&artifact, &checksum, name),
            Err(UpdateError::InvalidMetadata(_))
        ));

        // Well-formed but wrong hash.
        fs::write(&checksum, format!("{}  {name}\n", "0".repeat(64))).unwrap();
        assert!(matches!(
            verify_checksum(&artifact, &checksum, name),
            Err(UpdateError::ChecksumMismatch { .. })
        ));

        // Correct hash passes, including `*binary` marker format.
        let actual = sha256_file(&artifact).unwrap();
        fs::write(&checksum, format!("{actual} *{name}\n")).unwrap();
        verify_checksum(&artifact, &checksum, name).unwrap();
    }

    #[test]
    fn update_lock_prevents_concurrent_installs() {
        let dir = tempfile::tempdir().unwrap();
        let lock = acquire_update_lock(dir.path()).unwrap();
        let second = acquire_update_lock(dir.path());
        assert!(matches!(second, Err(UpdateError::Io(_))));
        drop(lock);
        release_update_lock(dir.path());
        let reacquired = acquire_update_lock(dir.path()).unwrap();
        drop(reacquired);
        release_update_lock(dir.path());
    }

    #[test]
    fn stale_update_lock_is_recovered() {
        let dir = tempfile::tempdir().unwrap();
        let lock_path = dir.path().join(".subsync-update.lock");
        fs::write(&lock_path, b"stale").unwrap();
        let old = SystemTime::now() - Duration::from_hours(25);
        OpenOptions::new()
            .write(true)
            .open(&lock_path)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let recovered = acquire_update_lock(dir.path()).unwrap();
        drop(recovered);
        release_update_lock(dir.path());
    }

    #[test]
    fn download_rejects_bad_release_assets_before_network() {
        let dir = tempfile::tempdir().unwrap();
        let base = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: vec![
                ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe".into(),
                    browser_download_url: "https://github.com/OsirisLord/SubSync/releases/download/v0.2.0/SubSync-0.2.0-windows-x64-setup.exe".into(),
                },
                ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe.sha256".into(),
                    browser_download_url: "https://github.com/OsirisLord/SubSync/releases/download/v0.2.0/SubSync-0.2.0-windows-x64-setup.exe.sha256".into(),
                },
            ],
        };
        assert!(matches!(
            download_verified_installer(
                &ReleaseInfo {
                    tag: "v0.2.0-beta".into(),
                    ..base.clone()
                },
                dir.path()
            ),
            Err(UpdateError::InvalidMetadata(_))
        ));
        let mut duplicate = base.clone();
        duplicate.assets.push(base.assets[0].clone());
        assert!(matches!(
            download_verified_installer(&duplicate, dir.path()),
            Err(UpdateError::InvalidMetadata(_))
        ));
        let mut wrong_host = base.clone();
        wrong_host.assets[0].browser_download_url =
            "https://github.com.evil.example/OsirisLord/SubSync/releases/download/v0.2.0/SubSync-0.2.0-windows-x64-setup.exe".into();
        assert!(matches!(
            download_verified_installer(&wrong_host, dir.path()),
            Err(UpdateError::UnsafeUrl(_))
        ));
        let missing = ReleaseInfo {
            assets: vec![base.assets[0].clone()],
            ..base
        };
        assert!(matches!(
            download_verified_installer(&missing, dir.path()),
            Err(UpdateError::MissingInstaller)
        ));
        // No work directory should be left behind after validation failures.
        assert!(!dir.path().read_dir().unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".subsync-update-")
        }));
    }
}
