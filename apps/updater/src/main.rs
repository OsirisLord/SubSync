// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — checksum-verified Windows installer launcher

use std::path::{Path, PathBuf};
use subsync_platform::silent_command;
use subsync_updater::{
    RELEASES_PAGE_URL, acquire_update_lock, download_verified_installer, fetch_latest_release,
    is_newer, release_update_lock, verify_downloaded_installer,
};

fn main() {
    if let Err(err) = run() {
        eprintln!("SubSync updater: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("--version" | "-V") => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("install") => {
            let mut current = None;
            let mut app_exe = None;
            let mut installer = None;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--current-version" => current = args.next(),
                    "--app-exe" => app_exe = args.next().map(PathBuf::from),
                    "--installer" => installer = args.next().map(PathBuf::from),
                    other => return Err(format!("unknown install argument: {other}")),
                }
            }
            let current = current.ok_or_else(|| "missing --current-version".to_string())?;
            let app_exe = app_exe.ok_or_else(|| "missing --app-exe".to_string())?;
            install(&current, &app_exe, installer.as_deref())
        }
        Some("check") => {
            let current = required_arg(&mut args, "--current-version")?;
            let release = fetch_latest_release().map_err(|err| err.to_string())?;
            if is_newer(&release.tag, &current) {
                println!("update_available=true tag={}", release.tag);
            } else {
                println!("update_available=false current={current}");
            }
            Ok(())
        }
        _ => Err(format!(
            "usage: subsync-updater install --current-version <version> --app-exe <path> [--installer <verified-installer>] | check --current-version <version> (see {RELEASES_PAGE_URL})"
        )),
    }
}

fn required_arg(args: &mut impl Iterator<Item = String>, name: &str) -> Result<String, String> {
    let mut pending = None;
    for arg in args {
        if let Some(value) = pending.take() {
            if value == name {
                return Ok(arg);
            }
            pending = Some(arg);
            continue;
        }
        if arg == name {
            pending = Some(arg);
        }
    }
    Err(format!("missing {name}"))
}

fn install(current: &str, app_exe: &Path, installer: Option<&Path>) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("automatic installation is only supported on Windows".into());
    }
    let app_exe = app_exe
        .canonicalize()
        .map_err(|err| format!("application path is not usable: {err}"))?;
    let install_dir = app_exe
        .parent()
        .ok_or_else(|| "application has no installation directory".to_string())?;
    let lock = acquire_update_lock(install_dir).map_err(|err| err.to_string())?;
    let result = install_locked(current, install_dir, installer);
    drop(lock);
    release_update_lock(install_dir);
    match result {
        Ok(()) => std::process::Command::new(&app_exe)
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("updated application could not be restarted: {err}")),
        Err(err) => Err(err),
    }
}

fn install_locked(
    current: &str,
    install_dir: &Path,
    preverified_installer: Option<&Path>,
) -> Result<(), String> {
    let release = fetch_latest_release().map_err(|err| err.to_string())?;
    if !is_newer(&release.tag, current) {
        println!("SubSync is already up to date ({current}).");
        return Ok(());
    }
    let temp_root = std::env::temp_dir().join("SubSync").join("updates");
    let (installer, downloaded_work_dir) = if let Some(path) = preverified_installer {
        verify_downloaded_installer(&release, path).map_err(|err| err.to_string())?;
        println!("Verified installer checksum.");
        (path.to_path_buf(), None)
    } else {
        let installer =
            download_verified_installer(&release, &temp_root).map_err(|err| err.to_string())?;
        let work_dir = installer.parent().map(Path::to_path_buf);
        (installer, work_dir)
    };
    let log_path = temp_root.join(format!("install-{}.log", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut command = silent_command(&installer);
        command
            .args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/RESTARTAPPLICATIONS",
            ])
            .arg(format!("/DIR={}", install_dir.display()))
            .arg(format!("/LOG={}", log_path.display()));
        let mut child = command
            .spawn()
            .map_err(|err| format!("verified installer could not be started: {err}"))?;
        let status = child
            .wait()
            .map_err(|err| format!("verified installer did not finish cleanly: {err}"))?;
        if !status.success() {
            return Err(format!("verified installer exited with status {status}"));
        }
        Ok(())
    })();
    if let Some(work_dir) = downloaded_work_dir {
        let _ = std::fs::remove_dir_all(work_dir);
    } else if result.is_ok()
        && let Some(parent) = installer.parent()
        && parent.starts_with(&temp_root)
        && parent
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(".subsync-update-"))
    {
        let _ = std::fs::remove_dir_all(parent);
    }
    result?;
    println!("Installed verified update to {}.", release.tag);
    Ok(())
}
