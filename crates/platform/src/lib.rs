// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — OS helpers, atomic writes, and Windows CREATE_NO_WINDOW command builder

//! Cross-platform OS utilities (atomic file writes, config directories, silent child processes).

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use thiserror::Error;

/// Platform helper errors.
#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Persist error: {0}")]
    Persist(#[from] tempfile::PersistError),
    #[error("Could not determine OS configuration directory")]
    NoConfigDir,
}

/// Write `bytes` atomically to `target` using a temp file in the same directory.
pub fn atomic_write(target: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        std::fs::create_dir_all(parent)?;
    }
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(target)?;
    Ok(())
}

/// Resolve the default OS config directory for `SubSync`.
pub fn default_config_dir() -> Result<PathBuf, PlatformError> {
    directories::ProjectDirs::from("io", "subsync", "SubSync")
        .map(|p| p.config_dir().to_path_buf())
        .ok_or(PlatformError::NoConfigDir)
}

/// Legacy upstream `AutoSubSync` config directories, checked when the new
/// `SubSync` config directory does not yet contain a `config.json`.
///
/// Keeps existing `AutoSubSync` installations working on first launch after the
/// rename without copying or duplicating the live config file.
#[must_use]
pub fn legacy_default_config_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            if !appdata.is_empty() {
                dirs.push(PathBuf::from(appdata).join("AutoSubSync"));
            }
        }
    }
    if let Some(config) = directories::BaseDirs::new().map(|b| b.config_dir().to_path_buf()) {
        let candidate = config.join("AutoSubSync");
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    dirs
}

/// Pick the active config directory: prefer `system` when it already has a
/// config file, otherwise reuse the first legacy directory holding one.
#[must_use]
pub fn resolve_config_dir(system: PathBuf, legacy: &[PathBuf]) -> PathBuf {
    if system.join("config.json").is_file() {
        return system;
    }
    for dir in legacy {
        if dir.join("config.json").is_file() {
            return dir.clone();
        }
    }
    system
}

/// Portable data-folder name created next to the executable.
pub const PORTABLE_DATA_DIR_NAME: &str = "SubSync_data";

/// Legacy upstream portable data-folder name, still honored when present.
pub const LEGACY_PORTABLE_DATA_DIR_NAME: &str = "AutoSubSync_data";

/// Return the portable data directory next to the current executable, if present.
///
/// Prefers `SubSync_data` and falls back to the legacy upstream `AutoSubSync_data` folder.
#[must_use]
pub fn portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    for name in [PORTABLE_DATA_DIR_NAME, LEGACY_PORTABLE_DATA_DIR_NAME] {
        let candidate = parent.join(name);
        if candidate.is_dir() {
            return Some(candidate);
        }
    }
    None
}

/// Path of the portable data directory this project creates beside the current executable.
#[must_use]
pub fn default_portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join(PORTABLE_DATA_DIR_NAME))
}

/// Standard OS temp-based logs directory for `SubSync`.
///
/// Mirrors legacy `get_system_logs_directory()` (`%TEMP%/SubSync` on Windows).
#[must_use]
pub fn system_logs_dir() -> PathBuf {
    std::env::temp_dir().join("SubSync")
}

/// Resolve the logs directory used for transient sync artifacts (for example
/// temporary PGS timing SRTs). Uses `<portable>/logs` when a portable data
/// directory is present, otherwise [`system_logs_dir`].
pub fn logs_dir() -> Result<PathBuf, PlatformError> {
    let dir = portable_data_dir().map_or_else(system_logs_dir, |portable| portable.join("logs"));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Check whether `file_path` can be written (or created in its parent directory).
///
/// Mirrors legacy `check_file_writable`: existing files are opened in append
/// mode without truncation; missing files trigger a temporary-file probe in
/// the parent directory (creating it if necessary).
pub fn check_file_writable(file_path: &Path) -> Result<(), String> {
    if file_path.as_os_str().is_empty() {
        return Err("No file path provided.".into());
    }
    if file_path.exists() {
        return std::fs::OpenOptions::new()
            .append(true)
            .open(file_path)
            .map(|_| ())
            .map_err(|err| err.to_string());
    }
    let parent = file_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.exists() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let probe = tempfile::Builder::new()
        .prefix(".test_write_")
        .tempfile_in(parent)
        .map_err(|err| err.to_string())?;
    drop(probe);
    Ok(())
}

/// Create a `std::process::Command` configured to hide console windows on Windows.
#[must_use]
pub fn silent_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = &mut cmd;
    cmd
}

/// Captured output from a [`run_command_cancellable`] child process.
#[derive(Debug)]
pub struct CancellableOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Run `cmd`, polling the cancellation flag while the child is active.
///
/// Returns `Ok(None)` after killing the child when `cancel` is set. Output is
/// redirected to anonymous temp files so polling cannot deadlock on full pipes.
pub fn run_command_cancellable(
    cmd: &mut Command,
    cancel: &AtomicBool,
) -> Result<Option<CancellableOutput>, PlatformError> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mut out_file = tempfile::tempfile()?;
    let mut err_file = tempfile::tempfile()?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(out_file.try_clone()?))
        .stderr(Stdio::from(err_file.try_clone()?));
    let mut child = cmd.spawn()?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        match child.try_wait()? {
            Some(status) => break status,
            None => thread::sleep(Duration::from_millis(25)),
        }
    };
    out_file.seek(SeekFrom::Start(0))?;
    err_file.seek(SeekFrom::Start(0))?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    out_file.read_to_end(&mut stdout)?;
    err_file.read_to_end(&mut stderr)?;
    Ok(Some(CancellableOutput {
        status,
        stdout,
        stderr,
    }))
}

/// Resolve the current user's desktop directory, when the OS reports one.
#[must_use]
pub fn user_desktop_dir() -> Option<PathBuf> {
    directories::UserDirs::new().and_then(|dirs| dirs.desktop_dir().map(Path::to_path_buf))
}

/// Locate an executable or bundled tool. Searches beside the running binary
/// (and its conventional `resources`/`bin` subfolders) before `PATH`.
#[must_use]
pub fn find_on_path(executable: &str) -> Option<PathBuf> {
    let file_names: Vec<String> =
        if cfg!(windows) && !executable.to_ascii_lowercase().ends_with(".exe") {
            vec![format!("{executable}.exe"), executable.to_string()]
        } else {
            vec![executable.to_string()]
        };

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            search_dirs.push(dir.to_path_buf());
            search_dirs.push(dir.join("resources"));
            search_dirs.push(dir.join("resources").join("bin"));
            search_dirs.push(dir.join("resources").join("ffmpeg-bin"));
            search_dirs.push(dir.join("resources").join("alass-bin"));
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        search_dirs.extend(std::env::split_paths(&path_var));
    }

    for dir in search_dirs {
        for name in &file_names {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_config_dir_prefers_system_only_when_config_exists() {
        let dir = tempfile::tempdir().unwrap();
        let system = dir.path().join("SubSync");
        let legacy = dir.path().join("AutoSubSync");

        // Neither exists: use the new system path.
        assert_eq!(
            resolve_config_dir(system.clone(), std::slice::from_ref(&legacy)),
            system
        );

        // Legacy has config: reuse legacy in place.
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("config.json"), b"{}").unwrap();
        assert_eq!(
            resolve_config_dir(system.clone(), std::slice::from_ref(&legacy)),
            legacy
        );

        // New location has config: prefer it over legacy.
        std::fs::create_dir_all(&system).unwrap();
        std::fs::write(system.join("config.json"), b"{}").unwrap();
        assert_eq!(
            resolve_config_dir(system.clone(), std::slice::from_ref(&legacy)),
            system
        );
    }

    #[test]
    fn legacy_portable_data_dir_name_is_recognized() {
        assert_eq!(PORTABLE_DATA_DIR_NAME, "SubSync_data");
        assert_eq!(LEGACY_PORTABLE_DATA_DIR_NAME, "AutoSubSync_data");
    }

    #[test]
    fn system_logs_dir_is_under_temp() {
        assert_eq!(system_logs_dir(), std::env::temp_dir().join("SubSync"));
    }

    #[test]
    fn check_file_writable_accepts_new_and_existing_paths() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("nested").join("out.srt");
        assert!(check_file_writable(&target).is_ok());
        assert!(target.parent().unwrap().is_dir());
        std::fs::write(&target, b"data").unwrap();
        assert!(check_file_writable(&target).is_ok());
        assert_eq!(std::fs::read(&target).unwrap(), b"data");
        assert!(check_file_writable(Path::new("")).is_err());
    }
}
