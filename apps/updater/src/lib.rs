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

/// Strip Windows extended-length verbatim path prefixes (`\\?\` and `\\?\UNC\`).
///
/// `Path::canonicalize()` on Windows returns verbatim paths such as
/// `\\?\C:\Program Files\SubSync`, which Inno Setup rejects because `?` is
/// illegal inside `/DIR=` values.
#[must_use]
pub fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(local) = raw.strip_prefix(r"\\?\") {
        // Only strip verbatim prefixes for normal drive-letter paths (e.g. `C:\...`).
        let bytes = local.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(local);
        }
    }
    path.to_path_buf()
}

/// Remove a trailing backslash from Windows directory paths passed to Inno Setup
/// `/DIR=`, except for drive roots such as `C:\`.
#[must_use]
pub fn format_inno_dir_arg(dir: &Path) -> String {
    let clean = strip_windows_verbatim_prefix(dir);
    let mut text = clean.to_string_lossy().into_owned();
    if text.len() > 3 && (text.ends_with('\\') || text.ends_with('/')) {
        text.pop();
    }
    format!("/DIR={text}")
}

/// Detect how the current application directory is installed so the updater can
/// avoid overwriting a Cargo `target\` build or a read-only/portable folder
/// silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// Standard Inno Setup installation containing an uninstaller (`unins*.exe`).
    Installed,
    /// Portable archive directory (contains `SubSync_data` or legacy `AutoSubSync_data`).
    Portable,
    /// Local developer build under a Cargo `target/` directory.
    DevBuild,
    /// Directory that cannot be written to by the current user or has no uninstaller.
    Manual,
}

/// Classify the directory containing `app_exe`.
#[must_use]
pub fn detect_install_kind(app_exe: &Path) -> InstallKind {
    let clean_exe = strip_windows_verbatim_prefix(app_exe);
    let Some(dir) = clean_exe.parent() else {
        return InstallKind::Manual;
    };
    let lower = dir.to_string_lossy().to_ascii_lowercase();
    let is_cargo_target = lower.contains(r"\target\debug")
        || lower.contains(r"\target\release")
        || lower.contains("/target/debug")
        || lower.contains("/target/release")
        || (lower.contains(r"\target\") && lower.ends_with(r"\release"))
        || (lower.contains(r"\target\") && lower.ends_with(r"\debug"))
        || (lower.contains("/target/") && lower.ends_with("/release"))
        || (lower.contains("/target/") && lower.ends_with("/debug"));
    if is_cargo_target {
        return InstallKind::DevBuild;
    }
    if dir.join("SubSync_data").is_dir() || dir.join("AutoSubSync_data").is_dir() {
        return InstallKind::Portable;
    }
    let has_uninstaller = fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            name.starts_with("unins")
                && path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        })
    });
    if has_uninstaller {
        InstallKind::Installed
    } else {
        InstallKind::Manual
    }
}

/// Return the standard temp directory used for downloaded installers and logs.
#[must_use]
pub fn updates_temp_dir() -> PathBuf {
    std::env::temp_dir().join("SubSync").join("updates")
}

/// Return the path to the persistent updater diagnostic log file.
#[must_use]
pub fn updater_log_path() -> PathBuf {
    updates_temp_dir().join("updater.log")
}

/// Append a timestamped diagnostic line to `updater.log`. Best-effort and never panics.
pub fn append_updater_log(message: &str) {
    let path = updater_log_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let _ = writeln!(file, "[{secs}] {message}");
    }
}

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
    /// Size in bytes reported by the GitHub release API (0 when unknown).
    #[serde(default)]
    pub size: u64,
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
    download_verified_installer_with_progress(release, destination_dir, |_, _| {})
}

/// Download and verify the installer while reporting byte progress.
///
/// `on_progress(downloaded_bytes, total_bytes)` is invoked as the download
/// grows; `total_bytes` is the asset size reported by the release API, or `0`
/// when it is not known.
pub fn download_verified_installer_with_progress(
    release: &ReleaseInfo,
    destination_dir: &Path,
    on_progress: impl FnMut(u64, u64),
) -> Result<PathBuf, UpdateError> {
    download_verified_installer_with_policy(
        release,
        destination_dir,
        &validate_download_url,
        false,
        &mut { on_progress },
    )
}

fn download_verified_installer_with_policy(
    release: &ReleaseInfo,
    destination_dir: &Path,
    validate_url: &dyn Fn(&str) -> Result<(), UpdateError>,
    allow_http: bool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, UpdateError> {
    validate_stable_release(release)?;
    let version = normalized_version(&release.tag)
        .ok_or_else(|| UpdateError::InvalidMetadata("invalid release tag".into()))?;
    let installer_name = format!("SubSync-{version}{INSTALLER_SUFFIX}");
    let checksum_name = format!("{installer_name}.sha256");
    let installer = unique_asset(release, &installer_name)?;
    let checksum = unique_asset(release, &checksum_name)?;
    validate_url(&installer.browser_download_url)?;
    validate_url(&checksum.browser_download_url)?;

    fs::create_dir_all(destination_dir)?;
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work_dir = destination_dir.join(format!(".subsync-update-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&work_dir)?;
    let installer_path = work_dir.join(&installer_name);
    let checksum_path = work_dir.join(&checksum_name);

    let total = installer.size;
    let result = (|| {
        download_file_inner(
            &installer.browser_download_url,
            &installer_path,
            300,
            total,
            allow_http,
            on_progress,
        )?;
        download_file_inner(
            &checksum.browser_download_url,
            &checksum_path,
            30,
            0,
            allow_http,
            &mut |_, _| {},
        )?;
        verify_checksum(&installer_path, &checksum_path, &installer_name)?;
        Ok(installer_path.clone())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&work_dir);
    }
    result
}

/// Re-verify an installer that was already downloaded by the desktop app.
///
/// The filename must match the release's expected installer asset and its
/// SHA-256 is checked against the release's `.sha256` asset before use.
pub fn verify_downloaded_installer(
    release: &ReleaseInfo,
    installer_path: &Path,
) -> Result<(), UpdateError> {
    verify_downloaded_installer_with_progress(release, installer_path, |_, _| {})
}

/// Re-verify an already downloaded installer while reporting checksum progress.
pub fn verify_downloaded_installer_with_progress(
    release: &ReleaseInfo,
    installer_path: &Path,
    on_progress: impl FnMut(u64, u64),
) -> Result<(), UpdateError> {
    verify_downloaded_installer_with_policy(
        release,
        installer_path,
        &validate_download_url,
        false,
        &mut { on_progress },
    )
}

fn verify_downloaded_installer_with_policy(
    release: &ReleaseInfo,
    installer_path: &Path,
    validate_url: &dyn Fn(&str) -> Result<(), UpdateError>,
    allow_http: bool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(), UpdateError> {
    validate_stable_release(release)?;
    let version = normalized_version(&release.tag)
        .ok_or_else(|| UpdateError::InvalidMetadata("invalid release tag".into()))?;
    let installer_name = format!("SubSync-{version}{INSTALLER_SUFFIX}");
    if installer_path.file_name().and_then(|name| name.to_str()) != Some(installer_name.as_str()) {
        return Err(UpdateError::InvalidMetadata(format!(
            "unexpected installer filename: {}",
            installer_path.display()
        )));
    }
    let metadata = fs::metadata(installer_path)?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(UpdateError::MissingInstaller);
    }
    let checksum_name = format!("{installer_name}.sha256");
    let checksum = unique_asset(release, &checksum_name)?;
    validate_url(&checksum.browser_download_url)?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work_dir = std::env::temp_dir()
        .join("SubSync")
        .join(format!(".subsync-checksum-{}-{nonce}", std::process::id()));
    fs::create_dir_all(&work_dir)?;
    let checksum_path = work_dir.join(&checksum_name);
    let result = (|| {
        let total = checksum.size;
        download_file_inner(
            &checksum.browser_download_url,
            &checksum_path,
            30,
            total,
            allow_http,
            on_progress,
        )?;
        verify_checksum(installer_path, &checksum_path, &installer_name)
    })();
    let _ = fs::remove_dir_all(&work_dir);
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

fn download_file_inner(
    url: &str,
    destination: &Path,
    timeout_seconds: u64,
    total: u64,
    allow_http: bool,
    on_progress: &mut dyn FnMut(u64, u64),
) -> Result<(), UpdateError> {
    let partial = destination.with_extension("download");
    let proto = if allow_http { "=http,https" } else { "=https" };
    let mut command = silent_command("curl");
    command
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            proto,
            "--proto-redir",
            proto,
            "--retry",
            "3",
            "--connect-timeout",
            "10",
            "--max-time",
            &timeout_seconds.to_string(),
            "-o",
        ])
        .arg(&partial)
        .arg("--")
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().map_err(UpdateError::StartCurl)?;
    let mut last_reported = 0_u64;
    let status = loop {
        if let Some(status) = child.try_wait().map_err(UpdateError::Io)? {
            break status;
        }
        if let Ok(metadata) = fs::metadata(&partial) {
            let downloaded = metadata.len();
            if downloaded > last_reported {
                last_reported = downloaded;
                on_progress(downloaded, total);
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    };
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        let _ = pipe.read_to_string(&mut stderr);
    }
    if !status.success() {
        let _ = fs::remove_file(&partial);
        return Err(UpdateError::CurlFailed(stderr.trim().to_string()));
    }
    let downloaded = fs::metadata(&partial).map_or(0, |meta| meta.len());
    if downloaded != last_reported {
        on_progress(downloaded, total);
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
    use std::sync::atomic::{AtomicBool, Ordering};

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
                    size: 1024,
                },
                ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe.sha256".into(),
                    browser_download_url: "https://github.com/OsirisLord/SubSync/releases/download/v0.2.0/SubSync-0.2.0-windows-x64-setup.exe.sha256".into(),
                    size: 80,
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

    /// Minimal HTTP/1.1 fixture server for a local controlled update feed.
    /// It keeps serving until the test sets the stop flag so curl retries are
    /// handled reliably.
    fn serve_local_feed(
        routes: Vec<(&'static str, Vec<u8>)>,
    ) -> (
        String,
        std::sync::Arc<AtomicBool>,
        std::thread::JoinHandle<()>,
    ) {
        use std::net::TcpListener;
        use std::sync::Arc;
        use std::time::Instant;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let started = Instant::now();
            while !stop_thread.load(Ordering::Relaxed)
                && started.elapsed() < Duration::from_secs(20)
            {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        // Accepted sockets can inherit nonblocking mode on
                        // Windows; switch to blocking reads with a timeout so
                        // the request is fully received before routing.
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                        let mut request = Vec::new();
                        let mut chunk = [0_u8; 1024];
                        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(read) => request.extend_from_slice(&chunk[..read]),
                                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
                                Err(_) => break,
                            }
                        }
                        let request = String::from_utf8_lossy(&request);
                        let path = request
                            .lines()
                            .next()
                            .and_then(|line| line.split_whitespace().nth(1))
                            .unwrap_or("/");
                        let (status, body): (&str, &[u8]) = routes
                            .iter()
                            .find(|(route, _)| *route == path)
                            .map_or(("404 Not Found", &[][..]), |(_, body)| {
                                ("200 OK", body.as_slice())
                            });
                        let response = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes());
                        let _ = stream.write_all(body);
                        let _ = stream.flush();
                        // Give curl time to read the response before the
                        // loopback socket is closed; closing immediately can
                        // surface as WSAECONNABORTED on Windows.
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        (base, stop, handle)
    }

    fn local_release(base: &str, installer_size: u64) -> ReleaseInfo {
        ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: vec![
                ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe".into(),
                    browser_download_url: format!("{base}/SubSync-0.2.0-windows-x64-setup.exe"),
                    size: installer_size,
                },
                ReleaseAsset {
                    name: "SubSync-0.2.0-windows-x64-setup.exe.sha256".into(),
                    browser_download_url: format!(
                        "{base}/SubSync-0.2.0-windows-x64-setup.exe.sha256"
                    ),
                    size: 80,
                },
            ],
        }
    }

    fn local_policy(base: &str) -> impl Fn(&str) -> Result<(), UpdateError> + use<> {
        let prefix = base.to_string();
        move |url: &str| {
            if url.starts_with(&prefix) {
                Ok(())
            } else {
                Err(UpdateError::UnsafeUrl(url.into()))
            }
        }
    }

    #[test]
    fn local_controlled_feed_reports_progress_and_verifies_installer() {
        let installer = vec![0x5Au8; 96 * 1024];
        let mut hasher = Sha256::new();
        hasher.update(&installer);
        let checksum = format!(
            "{}  SubSync-0.2.0-windows-x64-setup.exe\n",
            hex::encode(hasher.finalize())
        )
        .into_bytes();
        let (base, stop, handle) = serve_local_feed(vec![
            ("/SubSync-0.2.0-windows-x64-setup.exe", installer.clone()),
            ("/SubSync-0.2.0-windows-x64-setup.exe.sha256", checksum),
        ]);
        let release = local_release(&base, installer.len() as u64);
        let dir = tempfile::tempdir().unwrap();
        let mut progress = Vec::new();
        let path = download_verified_installer_with_policy(
            &release,
            dir.path(),
            &local_policy(&base),
            true,
            &mut |downloaded, total| progress.push((downloaded, total)),
        )
        .unwrap();
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), installer);
        assert!(!progress.is_empty());
        assert_eq!(
            progress.last().copied(),
            Some((installer.len() as u64, installer.len() as u64))
        );

        // Re-verification (used when the updater receives --installer) must
        // accept the same downloaded installer from a controlled checksum feed.
        let mut hasher = Sha256::new();
        hasher.update(&installer);
        let checksum = format!(
            "{}  SubSync-0.2.0-windows-x64-setup.exe\n",
            hex::encode(hasher.finalize())
        )
        .into_bytes();
        let checksum_size = checksum.len() as u64;
        let (base, stop, handle) = serve_local_feed(vec![(
            "/SubSync-0.2.0-windows-x64-setup.exe.sha256",
            checksum,
        )]);
        let mut release = local_release(&base, installer.len() as u64);
        release.assets[1].size = checksum_size;
        verify_downloaded_installer_with_policy(
            &release,
            &path,
            &local_policy(&base),
            true,
            &mut |_, _| {},
        )
        .unwrap();
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn local_controlled_feed_rejects_tampered_checksum_and_cleans_up() {
        let installer = vec![0x7Eu8; 32 * 1024];
        let checksum =
            format!("{}  SubSync-0.2.0-windows-x64-setup.exe\n", "0".repeat(64)).into_bytes();
        let (base, stop, handle) = serve_local_feed(vec![
            ("/SubSync-0.2.0-windows-x64-setup.exe", installer.clone()),
            ("/SubSync-0.2.0-windows-x64-setup.exe.sha256", checksum),
        ]);
        let release = local_release(&base, installer.len() as u64);
        let dir = tempfile::tempdir().unwrap();
        let error = download_verified_installer_with_policy(
            &release,
            dir.path(),
            &local_policy(&base),
            true,
            &mut |_, _| {},
        )
        .unwrap_err();
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
        assert!(matches!(error, UpdateError::ChecksumMismatch { .. }));
        assert!(!dir.path().read_dir().unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".subsync-update-")
        }));
    }

    #[test]
    fn verify_downloaded_installer_rejects_unexpected_names_and_versions() {
        let dir = tempfile::tempdir().unwrap();
        let bogus = dir.path().join("other.exe");
        fs::write(&bogus, b"not the installer").unwrap();
        let release = ReleaseInfo {
            tag: "v0.2.0".into(),
            draft: false,
            prerelease: false,
            body: String::new(),
            assets: Vec::new(),
        };
        assert!(matches!(
            verify_downloaded_installer(&release, &bogus),
            Err(UpdateError::InvalidMetadata(_))
        ));
        let expected_name = dir.path().join("SubSync-0.2.0-windows-x64-setup.exe");
        fs::write(&expected_name, b"not the installer").unwrap();
        // Valid filename but no matching checksum asset: rejected before network.
        assert!(matches!(
            verify_downloaded_installer(&release, &expected_name),
            Err(UpdateError::MissingInstaller)
        ));
    }

    #[test]
    fn strips_windows_verbatim_prefixes_for_inno_setup() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\C:\Program Files\SubSync")),
            PathBuf::from(r"C:\Program Files\SubSync")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"\\?\UNC\server\share\SubSync")),
            PathBuf::from(r"\\server\share\SubSync")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"C:\Users\Alice\SubSync")),
            PathBuf::from(r"C:\Users\Alice\SubSync")
        );
        assert_eq!(
            format_inno_dir_arg(Path::new(r"\\?\C:\Program Files\SubSync\")),
            r"/DIR=C:\Program Files\SubSync"
        );
        assert_eq!(format_inno_dir_arg(Path::new(r"\\?\C:\")), r"/DIR=C:\");
    }

    #[test]
    fn detects_dev_portable_installed_and_manual_layouts() {
        let dir = tempfile::tempdir().unwrap();
        let dev_exe = dir
            .path()
            .join("target")
            .join("x86_64-pc-windows-gnu")
            .join("release")
            .join("subsync-desktop.exe");
        assert_eq!(detect_install_kind(&dev_exe), InstallKind::DevBuild);

        let portable = dir.path().join("portable");
        fs::create_dir_all(portable.join("SubSync_data")).unwrap();
        assert_eq!(
            detect_install_kind(&portable.join("subsync-desktop.exe")),
            InstallKind::Portable
        );

        let installed = dir.path().join("installed");
        fs::create_dir_all(&installed).unwrap();
        fs::write(installed.join("unins000.exe"), b"stub").unwrap();
        assert_eq!(
            detect_install_kind(&installed.join("subsync-desktop.exe")),
            InstallKind::Installed
        );

        let plain = dir.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        assert_eq!(
            detect_install_kind(&plain.join("subsync-desktop.exe")),
            InstallKind::Manual
        );
    }
}
