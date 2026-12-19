// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: original — OS helpers, atomic writes, and Windows CREATE_NO_WINDOW command builder

//! Cross-platform OS utilities (atomic file writes, config directories, silent child processes).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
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

/// Resolve the default OS config directory for AutoSubSyncRust.
pub fn default_config_dir() -> Result<PathBuf, PlatformError> {
    directories::ProjectDirs::from("io", "autosubsync", "AutoSubSyncRust")
        .map(|p| p.config_dir().to_path_buf())
        .ok_or(PlatformError::NoConfigDir)
}

/// Return the portable data directory (`AutoSubSync_data`) next to the current executable, if present.
#[must_use]
pub fn portable_data_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let parent = exe.parent()?;
    let candidate = parent.join("AutoSubSync_data");
    candidate.is_dir().then_some(candidate)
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

/// Locate an executable name on `PATH`.
#[must_use]
pub fn find_on_path(executable: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(executable);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            if !executable.to_ascii_lowercase().ends_with(".exe") {
                let with_exe = dir.join(format!("{executable}.exe"));
                if with_exe.is_file() {
                    return Some(with_exe);
                }
            }
        }
    }
    None
}
