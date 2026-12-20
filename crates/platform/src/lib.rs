// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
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

/// Resolve the default OS config directory for SubSync.
pub fn default_config_dir() -> Result<PathBuf, PlatformError> {
    directories::ProjectDirs::from("io", "subsync", "SubSync")
        .map(|p| p.config_dir().to_path_buf())
        .ok_or(PlatformError::NoConfigDir)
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
