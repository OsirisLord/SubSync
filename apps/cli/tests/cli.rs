// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 SubSync Contributors
// Provenance: original — CLI integration tests for batch/config/embedded flows

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root exists")
}

fn cli(cwd: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_subsync-cli"));
    cmd.current_dir(cwd);
    cmd
}

fn stdout_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "stdout was not JSON ({e}): {}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn alass_available(root: &Path) -> bool {
    let file = if cfg!(windows) {
        "alass-cli.exe"
    } else {
        "alass-linux64"
    };
    root.join("main")
        .join("resources")
        .join("alass-bin")
        .join(file)
        .is_file()
}

#[test]
fn config_set_get_list_unset_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "set", "sync_tool", "alass"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["--json", "config", "get", "sync_tool"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let value = stdout_json(&out);
    assert_eq!(value["key"], "sync_tool");
    assert_eq!(value["value"], "alass");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["--json", "config", "list"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let list = stdout_json(&out);
    assert_eq!(list["sync_tool"], "alass");
    assert_eq!(
        list["automatic_save_location"],
        "save_next_to_input_subtitle"
    );
    assert_eq!(list["output_subtitle_encoding"], "utf_8_sig");
    assert_eq!(list["skip_previously_processed_videos"], true);
    assert!(list.get("unknown_key").is_none());

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "set", "unknown_key", "x"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "set", "unknown_key", "x", "--force"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "unset", "unknown_key"])
        .output()
        .unwrap();
    assert!(out.status.success());

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "get", "unknown_key"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn batch_empty_folder_emits_zero_summary() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("episodes");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("notes.txt"), "not subtitles").unwrap();

    let out = cli(dir.path())
        .args(["batch", "--folder"])
        .arg(&folder)
        .args(["--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["summary"]["total"], 0);
    assert_eq!(value["summary"]["failed"], 0);
}

#[test]
fn batch_requires_a_pair_source() {
    let dir = tempfile::tempdir().unwrap();
    let out = cli(dir.path()).args(["batch", "--json"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));

    let folder = dir.path().join("episodes");
    std::fs::create_dir_all(&folder).unwrap();
    let out = cli(dir.path())
        .args(["batch", "--folder"])
        .arg(&folder)
        .args(["--skip-processed", "--no-skip-processed"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn engines_json_lists_compiled_engines() {
    let dir = tempfile::tempdir().unwrap();
    let out = cli(dir.path())
        .args(["engines", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let value = stdout_json(&out);
    let engines = value.as_array().unwrap();
    assert!(engines.iter().any(|e| e["id"] == "alass"));
    assert!(engines.iter().any(|e| e["id"] == "ffsubsync"));
}

#[test]
fn batch_syncs_marks_processed_and_skips_on_second_run() {
    let root = workspace_root();
    if !alass_available(&root) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    std::fs::write(&cfg, r#"{"sync_tool":"alass"}"#).unwrap();
    let out_dir = dir.path().join("out");
    std::fs::create_dir_all(&out_dir).unwrap();
    let embedded_srt = dir.path().join("embedded.srt");
    std::fs::copy(
        root.join("tests").join("fixtures").join("sample.srt"),
        &embedded_srt,
    )
    .unwrap();
    let reference = dir.path().join("sample.mkv");
    let Ok(status) = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(&embedded_srt)
        .args(["-c:s", "srt"])
        .arg(&reference)
        .status()
    else {
        return;
    };
    if !status.success() {
        return;
    }
    let subtitle = dir.path().join("sample.srt");
    std::fs::copy(&embedded_srt, &subtitle).unwrap();

    let out = cli(&root)
        .args(["--config-file"])
        .arg(&cfg)
        .args(["batch", "--pair"])
        .arg(&reference)
        .arg(&subtitle)
        .args(["-o"])
        .arg(&out_dir)
        .args([
            "--embedded-subtitles",
            "--suffix",
            "_synced",
            "--skip-processed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(lines.len() >= 2, "{lines:?}");
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[0]["skipped"], false);
    let output_path = lines[0]["output"].as_str().unwrap();
    assert!(Path::new(output_path).is_file());
    let summary = lines.last().unwrap();
    assert_eq!(summary["summary"]["total"], 1);
    assert_eq!(summary["summary"]["ok"], 1);
    assert_eq!(summary["summary"]["failed"], 0);

    // Second run must skip the already processed reference media.
    let out = cli(&root)
        .args(["--config-file"])
        .arg(&cfg)
        .args(["batch", "--pair"])
        .arg(&reference)
        .arg(&subtitle)
        .args(["-o"])
        .arg(&out_dir)
        .args([
            "--embedded-subtitles",
            "--suffix",
            "_again",
            "--skip-processed",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let lines: Vec<Value> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines[0]["skipped"], true);
    assert_eq!(lines.last().unwrap()["summary"]["skipped"], 1);
    assert_eq!(lines.last().unwrap()["summary"]["ok"], 0);
    assert!(
        cfg.parent()
            .unwrap()
            .join("processed_items.ndjson")
            .is_file()
    );
}

#[test]
fn config_human_output_matches_legacy_repr() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "set", "sync_tool", "alass"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "list"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("sync_tool = 'alass'"), "{stdout}");
    assert!(
        stdout.contains("skip_previously_processed_videos = True"),
        "{stdout}"
    );

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "get", "skip_previously_processed_videos"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "True");
}

#[test]
fn config_set_recovers_from_invalid_json() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    std::fs::write(&cfg, "{not valid json").unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["config", "set", "custom_suffix", "_fixed"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let raw: Value = serde_json::from_str(&std::fs::read_to_string(&cfg).unwrap()).unwrap();
    assert_eq!(raw["custom_suffix"], "_fixed");
}

#[test]
fn legacy_logging_flags_are_accepted() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let out = cli(dir.path())
        .args([
            "--quiet",
            "--log-level",
            "debug",
            "--no-color",
            "--config-file",
        ])
        .arg(&cfg)
        .args(["config", "path"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        cfg.display().to_string()
    );
}

#[test]
fn shift_and_convert_exit_codes_and_json_failures() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.srt");
    let out = cli(dir.path())
        .args(["shift"])
        .arg(&missing)
        .args(["100", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));

    let bad = dir.path().join("notes.txt");
    std::fs::write(&bad, "not a subtitle").unwrap();

    let out = cli(dir.path())
        .args(["shift"])
        .arg(&bad)
        .args(["100", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], false);

    let out = cli(dir.path())
        .args(["convert"])
        .arg(&bad)
        .args(["--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], false);

    let out = cli(dir.path())
        .args(["convert"])
        .arg(&missing)
        .args(["--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn sync_requires_save_folder_for_destination_save_mode() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let sub = dir.path().join("a.srt");
    std::fs::write(&sub, "1\n00:00:01,000 --> 00:00:02,000\nhi\n").unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["sync"])
        .arg(&sub)
        .arg(&sub)
        .args(["--save-mode", "select_destination_folder", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("--save-folder"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn legacy_engine_choices_and_hyphenated_engine_args_parse() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.mkv");
    let out = cli(dir.path())
        .args(["sync"])
        .arg(&missing)
        .arg(&missing)
        .args(["-t", "lapse", "--arg", "--gss"])
        .output()
        .unwrap();
    // Parsing succeeded (not a clap usage error); missing inputs fail validation.
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("invalid value"), "{stderr}");

    let folder = dir.path().join("empty");
    std::fs::create_dir_all(&folder).unwrap();
    let out = cli(dir.path())
        .args(["batch", "--folder"])
        .arg(&folder)
        .args(["--arg", "--gss", "--json"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}
