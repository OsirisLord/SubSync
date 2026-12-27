// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — checksum-verified Windows installer launcher

use std::fs;
use std::path::{Path, PathBuf};
use subsync_platform::silent_command;
use subsync_updater::{
    InstallKind, RELEASES_PAGE_URL, acquire_update_lock, append_updater_log, detect_install_kind,
    download_verified_installer, fetch_latest_release, format_inno_dir_arg, is_newer,
    release_update_lock, strip_windows_verbatim_prefix, updater_log_path, updates_temp_dir,
    verify_downloaded_installer,
};

fn main() {
    if let Err(err) = run() {
        append_updater_log(&format!("ERROR: {err}"));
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
            let mut interactive = false;
            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--current-version" => current = args.next(),
                    "--app-exe" => app_exe = args.next().map(PathBuf::from),
                    "--installer" => installer = args.next().map(PathBuf::from),
                    "--interactive" => interactive = true,
                    other => return Err(format!("unknown install argument: {other}")),
                }
            }
            let current = current.ok_or_else(|| "missing --current-version".to_string())?;
            let app_exe = app_exe.ok_or_else(|| "missing --app-exe".to_string())?;
            install(&current, &app_exe, installer.as_deref(), interactive)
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
            "usage: subsync-updater install --current-version <version> --app-exe <path> [--installer <verified-installer>] [--interactive] | check --current-version <version> (see {RELEASES_PAGE_URL})"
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

fn install(
    current: &str,
    app_exe: &Path,
    installer: Option<&Path>,
    interactive: bool,
) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("automatic installation is only supported on Windows".into());
    }
    // Always strip Windows `\\?\` verbatim prefixes before passing paths to
    // Inno Setup `/DIR=`, `/LOG=`, or restarting the application.
    let app_exe = app_exe.canonicalize().map_or_else(
        |_| strip_windows_verbatim_prefix(app_exe),
        |p| strip_windows_verbatim_prefix(&p),
    );
    let install_dir = app_exe
        .parent()
        .ok_or_else(|| "application has no installation directory".to_string())?;
    let install_kind = detect_install_kind(&app_exe);
    append_updater_log(&format!(
        "Starting update from {current} (app={}, dir={}, kind={install_kind:?}, interactive={interactive})",
        app_exe.display(),
        install_dir.display()
    ));

    // Only attempt an in-place silent install for standard Inno Setup installs
    // unless the user explicitly requested the interactive setup wizard.
    let use_interactive = interactive || install_kind != InstallKind::Installed;
    let lock_dir = if use_interactive {
        updates_temp_dir()
    } else {
        install_dir.to_path_buf()
    };
    let _ = fs::create_dir_all(&lock_dir);
    let lock = acquire_update_lock(&lock_dir).map_err(|err| err.to_string())?;
    let result = install_locked(current, install_dir, installer, use_interactive);
    drop(lock);
    release_update_lock(&lock_dir);

    match result {
        Ok(relaunch_installed) => {
            if relaunch_installed {
                append_updater_log(&format!("Restarting updated app: {}", app_exe.display()));
                std::process::Command::new(&app_exe)
                    .spawn()
                    .map(|_| ())
                    .map_err(|err| format!("updated application could not be restarted: {err}"))?;
            }
            Ok(())
        }
        Err(err) => {
            append_updater_log(&format!("Update failed: {err}"));
            // If a silent update failed after the desktop app closed itself,
            // reopen the existing app and pass the error message so the user
            // never sees SubSync vanish silently.
            if !use_interactive && app_exe.is_file() {
                let error_path = updates_temp_dir().join("last-error.txt");
                let log_hint = updater_log_path();
                let payload = format!("{err}\nLog: {}", log_hint.display());
                let _ = fs::write(&error_path, payload);
                let _ = std::process::Command::new(&app_exe)
                    .arg("--update-error")
                    .arg(&error_path)
                    .spawn();
            }
            Err(err)
        }
    }
}

fn read_log_tail(path: &Path) -> String {
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = text.lines().rev().take(6).collect();
    lines
        .into_iter()
        .rev()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn install_locked(
    current: &str,
    install_dir: &Path,
    preverified_installer: Option<&Path>,
    use_interactive: bool,
) -> Result<bool, String> {
    let release = fetch_latest_release().map_err(|err| err.to_string())?;
    if !is_newer(&release.tag, current) {
        append_updater_log(&format!("Already up to date ({current})."));
        println!("SubSync is already up to date ({current}).");
        return Ok(!use_interactive);
    }
    let temp_root = updates_temp_dir();
    let (installer, downloaded_work_dir) = if let Some(path) = preverified_installer {
        let clean_path = strip_windows_verbatim_prefix(path);
        verify_downloaded_installer(&release, &clean_path).map_err(|err| err.to_string())?;
        append_updater_log(&format!(
            "Re-verified staged installer checksum for {}.",
            release.tag
        ));
        println!("Verified installer checksum.");
        (clean_path, None)
    } else {
        let installer =
            download_verified_installer(&release, &temp_root).map_err(|err| err.to_string())?;
        let work_dir = installer.parent().map(Path::to_path_buf);
        (installer, work_dir)
    };

    let log_path = strip_windows_verbatim_prefix(
        &temp_root.join(format!("install-{}.log", std::process::id())),
    );
    let result = (|| -> Result<(), String> {
        if use_interactive {
            append_updater_log(&format!(
                "Launching interactive installer wizard: {}",
                installer.display()
            ));
            let mut command = std::process::Command::new(&installer);
            command.arg(format!("/LOG={}", log_path.display()));
            command
                .spawn()
                .map_err(|err| format!("verified installer could not be started: {err}"))?;
            // Do not delete the installer while the interactive wizard is still running.
            return Ok(());
        }

        let dir_arg = format_inno_dir_arg(install_dir);
        append_updater_log(&format!(
            "Launching silent installer: {} {dir_arg} /LOG={}",
            installer.display(),
            log_path.display()
        ));
        let mut command = silent_command(&installer);
        command
            .args([
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/CLOSEAPPLICATIONS",
                "/RESTARTAPPLICATIONS",
            ])
            .arg(&dir_arg)
            .arg(format!("/LOG={}", log_path.display()));
        let mut child = command
            .spawn()
            .map_err(|err| format!("verified installer could not be started: {err}"))?;
        let status = child
            .wait()
            .map_err(|err| format!("verified installer did not finish cleanly: {err}"))?;
        if !status.success() {
            let tail = read_log_tail(&log_path);
            return if tail.is_empty() {
                Err(format!(
                    "the installer exited with status {status}. Check {}",
                    log_path.display()
                ))
            } else {
                Err(format!("the installer exited with status {status}: {tail}"))
            };
        }
        Ok(())
    })();

    if !use_interactive {
        if let Some(work_dir) = downloaded_work_dir {
            let _ = fs::remove_dir_all(work_dir);
        } else if result.is_ok()
            && let Some(parent) = installer.parent()
            && parent.starts_with(&temp_root)
            && parent
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".subsync-update-"))
        {
            let _ = fs::remove_dir_all(parent);
        }
    }

    result?;
    append_updater_log(&format!(
        "Successfully handed off update to {} (interactive={use_interactive}).",
        release.tag
    ));
    println!("Installed verified update to {}.", release.tag);
    Ok(!use_interactive)
}
