// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — checksum-verified Windows installer launcher

use std::path::{Path, PathBuf};
use subsync_platform::silent_command;
use subsync_updater::{
    RELEASES_PAGE_URL, acquire_update_lock, download_verified_installer, fetch_latest_release,
    is_newer, release_update_lock,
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
            let current = required_arg(&mut args, "--current-version")?;
            let app_exe = PathBuf::from(required_arg(&mut args, "--app-exe")?);
            install(&current, &app_exe)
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
            "usage: subsync-updater install --current-version <version> --app-exe <path> | check --current-version <version> (see {RELEASES_PAGE_URL})"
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

fn install(current: &str, app_exe: &Path) -> Result<(), String> {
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
    let result = install_locked(current, &app_exe, install_dir);
    drop(lock);
    release_update_lock(install_dir);
    match result {
        Ok(()) => silent_command(app_exe)
            .spawn()
            .map(|_| ())
            .map_err(|err| format!("updated application could not be restarted: {err}")),
        Err(err) => Err(err),
    }
}

fn install_locked(current: &str, app_exe: &Path, install_dir: &Path) -> Result<(), String> {
    let release = fetch_latest_release().map_err(|err| err.to_string())?;
    if !is_newer(&release.tag, current) {
        println!("SubSync is already up to date ({current}).");
        return Ok(());
    }
    let temp_dir = std::env::temp_dir().join("SubSync").join("updates");
    let installer =
        download_verified_installer(&release, &temp_dir).map_err(|err| err.to_string())?;
    let work_dir = installer.parent().map(Path::to_path_buf);
    let log_path = temp_dir.join(format!("install-{}.log", std::process::id()));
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
    if let Some(work_dir) = work_dir {
        let _ = std::fs::remove_dir_all(work_dir);
    }
    result?;
    println!("Installed verified update to {}.", release.tag);
    let _ = app_exe;
    Ok(())
}
