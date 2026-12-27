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
    root.join("resources")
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

#[test]
fn version_reports_workspace_version() {
    let dir = tempfile::tempdir().unwrap();
    let out = cli(dir.path()).args(["version"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        env!("CARGO_PKG_VERSION")
    );
}

#[test]
fn shift_success_json_unicode_spaces_and_original_preserved() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Türkçe 字幕 files");
    std::fs::create_dir_all(&folder).unwrap();
    let input = folder.join("film bölüm 1.srt");
    let original = "1\n00:00:01,000 --> 00:00:02,500\nMerhaba dünya\n";
    std::fs::write(&input, original).unwrap();
    let output_path = folder.join("çıktı dosyası.srt");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(dir.path().join("config.json"))
        .args(["shift", "--json", "--output-encoding", "utf8", "-o"])
        .arg(&output_path)
        .arg(&input)
        .arg("-1250")
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["milliseconds"], -1250);
    assert_eq!(value["input"], input.to_string_lossy().as_ref());
    assert_eq!(value["output"], output_path.to_string_lossy().as_ref());
    assert!(value["message"].as_str().is_some_and(|m| !m.is_empty()));
    assert!(value["elapsed_ms"].as_u64().is_some());
    assert_eq!(std::fs::read_to_string(&input).unwrap(), original);
    let shifted = std::fs::read_to_string(&output_path).unwrap();
    assert!(
        shifted.contains("00:00:00,000 --> 00:00:01,250"),
        "{shifted}"
    );
    assert!(shifted.contains("Merhaba dünya"));
}

#[test]
fn convert_success_json_schema_and_unicode_spaces() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("Türkçe 字幕 files");
    std::fs::create_dir_all(&folder).unwrap();
    let input = folder.join("bölüm 2.ass");
    std::fs::write(
        &input,
        "[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Merhaba\n",
    )
    .unwrap();
    let output_path = folder.join("çıktı 2.srt");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(dir.path().join("config.json"))
        .args(["convert", "--json", "--output-encoding", "utf8", "-o"])
        .arg(&output_path)
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["input"], input.to_string_lossy().as_ref());
    assert_eq!(value["output"], output_path.to_string_lossy().as_ref());
    assert!(value["message"].as_str().is_some_and(|m| !m.is_empty()));
    assert!(value["elapsed_ms"].as_u64().is_some());
    let converted = std::fs::read_to_string(&output_path).unwrap();
    assert!(
        converted.contains("00:00:01,000 --> 00:00:02,000"),
        "{converted}"
    );
    assert!(converted.contains("Merhaba"));
}

#[test]
#[allow(clippy::permissions_set_readonly_false)]
fn corrupt_truncated_and_readonly_inputs_fail_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");

    // Corrupt TTML XML: exit 1 with structured JSON failure.
    let bad_ttml = dir.path().join("broken.ttml");
    std::fs::write(&bad_ttml, "<tt><body><p begin=\"00:00:01.000\">").unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["convert", "--json"])
        .arg(&bad_ttml)
        .args(["-o"])
        .arg(dir.path().join("broken.srt"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], false);
    assert_eq!(value["output"], Value::Null);
    assert!(value["message"].as_str().is_some_and(|m| !m.is_empty()));

    // Truncated UTF-16 and binary garbage must never panic; failures are JSON.
    let truncated = dir.path().join("truncated.srt");
    std::fs::write(&truncated, [0xFF, 0xFE, 0x31, 0x00, 0x0A]).unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["shift", "--json", "-o"])
        .arg(dir.path().join("truncated_out.srt"))
        .arg(&truncated)
        .arg("250")
        .output()
        .unwrap();
    assert!(
        matches!(out.status.code(), Some(0 | 1)),
        "unexpected status: {out:?}"
    );
    assert!(stdout_json(&out).get("ok").is_some());

    let binary = dir.path().join("binary.smi");
    std::fs::write(&binary, [0x00, 0xFF, 0x10, 0x80, 0x7F]).unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["convert", "--json"])
        .arg(&binary)
        .args(["-o"])
        .arg(dir.path().join("binary.srt"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(stdout_json(&out)["ok"], false);

    // Read-only destination reports a clean failure and remains unmodified.
    let input = dir.path().join("input.srt");
    std::fs::write(&input, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
    let readonly = dir.path().join("readonly.srt");
    std::fs::write(&readonly, "keep me").unwrap();
    let mut perms = std::fs::metadata(&readonly).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&readonly, perms.clone()).unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["shift", "--json", "-o"])
        .arg(&readonly)
        .arg(&input)
        .arg("500")
        .output()
        .unwrap();
    perms.set_readonly(false);
    let _ = std::fs::set_permissions(&readonly, perms);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], false);
    assert_eq!(std::fs::read_to_string(&readonly).unwrap(), "keep me");
}

#[test]
fn corrupt_config_fails_cleanly_with_usage_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    std::fs::write(&cfg, "{not valid json").unwrap();

    for args in [
        vec!["config", "list", "--json"],
        vec!["config", "get", "sync_tool"],
    ] {
        let out = cli(dir.path())
            .args(["--config-file"])
            .arg(&cfg)
            .args(&args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("error:"), "{stderr}");
    }

    let sub = dir.path().join("a.srt");
    std::fs::write(&sub, "1\n00:00:01,000 --> 00:00:02,000\nHi\n").unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["shift"])
        .arg(&sub)
        .arg("100")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(!dir.path().join("a_+100ms.srt").exists());
}

#[test]
fn repair_command_fixes_overlaps_and_reports_json() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let input = dir.path().join("messy.srt");
    let original = "1\n00:00:01,000 --> 00:00:03,000\n[music] Hello\n\n2\n00:00:02,000 --> 00:00:04,000\nWorld\n";
    std::fs::write(&input, original).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["repair", "--json", "--strip-hi"])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["report"]["changed"], true);
    assert!(value["report"]["overlaps_fixed"].as_u64().unwrap() >= 1);
    assert_eq!(value["report"]["hi_annotations_removed"], 1);
    assert_eq!(std::fs::read_to_string(&input).unwrap(), original);

    let output = PathBuf::from(value["output"].as_str().unwrap());
    let text = std::fs::read_to_string(&output).unwrap();
    assert!(!text.contains("[music]"));
    assert!(text.contains("1\n00:00:01,000 --> 00:00:01,920"));
    assert!(text.contains("2\n00:00:02,000 --> 00:00:04,000"));
}

#[test]
fn repair_command_converts_ass_to_srt() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let input = dir.path().join("styled.ass");
    std::fs::write(
        &input,
        "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi\n",
    )
    .unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["repair", "--json"])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert!(
        value["output"]
            .as_str()
            .unwrap()
            .to_ascii_lowercase()
            .ends_with(".srt")
    );
    let text = std::fs::read_to_string(value["output"].as_str().unwrap()).unwrap();
    assert!(text.contains("Hi"));
}

#[test]
fn retime_command_scales_by_factor_and_fps_pair() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let input = dir.path().join("movie.srt");
    let original = "1\n00:00:10,000 --> 00:00:20,000\nHello\n";
    std::fs::write(&input, original).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["retime", "--json", "--factor", "0.5"])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    let text = std::fs::read_to_string(value["output"].as_str().unwrap()).unwrap();
    assert!(text.contains("00:00:05,000 --> 00:00:10,000"));
    assert_eq!(std::fs::read_to_string(&input).unwrap(), original);

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["retime", "--json", "--from-fps", "23.976", "--to-fps", "25"])
        .arg(&input)
        .args(["-o"])
        .arg(dir.path().join("fps.srt"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    let factor = value["factor"].as_f64().unwrap();
    assert!((factor - 0.95904).abs() < 0.0001);
    let text = std::fs::read_to_string(dir.path().join("fps.srt")).unwrap();
    assert!(text.contains("00:00:09,590 --> 00:00:19,181"));

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["retime", "--json", "--factor=-1"])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert_eq!(stdout_json(&out)["ok"], false);
}

#[test]
fn normalize_command_writes_clean_utf8_and_repairs_legacy_encoding() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let input = dir.path().join("legacy.srt");
    let raw = b"1\r\n00:00:01,000 --> 00:00:02,000\r\nb\xfdrakay\xfdm\r\n";
    std::fs::write(&input, raw).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["normalize", "--json", "--encoding", "windows-1254", "--bom"])
        .arg(&input)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["source_encoding"], "windows-1254");
    let bytes = std::fs::read(value["output"].as_str().unwrap()).unwrap();
    assert_eq!(&bytes[..3], &[0xEF, 0xBB, 0xBF]);
    assert!(
        std::str::from_utf8(&bytes[3..])
            .unwrap()
            .contains("b\u{0131}rakay\u{0131}m")
    );
}

#[test]
fn repair_and_sync_reject_image_based_subtitles_clearly() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let sup = dir.path().join("movie.sup");
    std::fs::write(&sup, b"PG").unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["repair", "--json"])
        .arg(&sup)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], false);
    let message = value["message"].as_str().unwrap();
    assert!(message.contains("image-based"), "{message}");
    assert!(message.contains("OCR"), "{message}");

    // A .sub paired with an .idx is VobSub (image-based), not MicroDVD text.
    let idx = dir.path().join("movie.idx");
    let paired_sub = dir.path().join("movie.sub");
    std::fs::write(&idx, "# VobSub index file").unwrap();
    std::fs::write(&paired_sub, b"\x00\x00\x01\xba").unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["retime", "--json", "--factor", "2"])
        .arg(&paired_sub)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        stdout_json(&out)["message"]
            .as_str()
            .unwrap()
            .contains("image-based")
    );
}

#[test]
fn batch_repair_flag_cleans_synced_output() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    std::fs::write(&cfg, r#"{"sync_tool":"ffsubsync"}"#).unwrap();
    let ref_srt = dir.path().join("episode.srt");
    let sub_srt = dir.path().join("episode.tr.srt");
    let body = "1\n00:00:01,000 --> 00:00:03,000\n[music] Hello\n\n2\n00:00:02,000 --> 00:00:04,000\nWorld\n\n3\n00:00:06,000 --> 00:00:08,000\nBye\n";
    std::fs::write(&ref_srt, body).unwrap();
    std::fs::write(&sub_srt, body).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["batch", "--pair"])
        .arg(&ref_srt)
        .arg(&sub_srt)
        .args(["--repair", "--strip-hi", "--json"])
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
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[0]["repair"]["changed"], true);
    assert!(
        lines[0]["repair"]["hi_annotations_removed"]
            .as_u64()
            .unwrap()
            >= 1
    );
    let output_path = lines[0]["output"].as_str().unwrap();
    let text = std::fs::read_to_string(output_path).unwrap();
    assert!(!text.contains("[music]"), "{text}");
    let cues =
        subsync_subtitle::convert::parse_cues(&text, subsync_core::SubtitleFormat::Srt).unwrap();
    for pair in cues.windows(2) {
        assert!(pair[0].end_ms <= pair[1].start_ms, "{cues:?}");
    }
}

#[test]
fn extract_lists_and_extracts_embedded_subtitle_streams() {
    let dir = tempfile::tempdir().unwrap();
    let srt = dir.path().join("embedded.srt");
    std::fs::write(&srt, "1\n00:00:01,000 --> 00:00:02,000\nHello embedded\n").unwrap();
    let video = dir.path().join("movie.mkv");
    let Ok(status) = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(&srt)
        .args(["-c:s", "srt"])
        .arg(&video)
        .status()
    else {
        return;
    };
    if !status.success() {
        return;
    }

    let out = cli(dir.path())
        .args(["extract", "--json", "--list"])
        .arg(&video)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    let streams = value["streams"].as_array().unwrap();
    assert_eq!(streams.len(), 1);
    assert_eq!(streams[0]["extractable"], true);
    assert_eq!(streams[0]["image_based"], false);
    assert_eq!(streams[0]["codec"], "subrip");
    let stream_index = streams[0]["stream_index"].as_u64().unwrap().to_string();

    let output = dir.path().join("out.srt");
    let out = cli(dir.path())
        .args(["extract", "--json", "--stream", &stream_index, "-o"])
        .arg(&output)
        .arg(&video)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(PathBuf::from(value["output"].as_str().unwrap()), output);
    assert!(
        std::fs::read_to_string(&output)
            .unwrap()
            .contains("Hello embedded")
    );
}

#[test]
fn watch_help_lists_expected_flags() {
    let dir = tempfile::tempdir().unwrap();
    let out = cli(dir.path()).args(["watch", "--help"]).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for flag in [
        "--recursive",
        "--interval-secs",
        "--max-cycles",
        "--repair",
        "--strip-hi",
        "--engine",
        "--save-mode",
        "--save-folder",
        "--continue-on-error",
    ] {
        assert!(stdout.contains(flag), "missing {flag} in:\n{stdout}");
    }
}

#[test]
fn watch_rejects_invalid_folder_and_zero_interval() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");

    let missing = dir.path().join("does-not-exist");
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&missing)
        .args(["--max-cycles", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let file_path = dir.path().join("not-a-dir.mkv");
    std::fs::write(&file_path, b"").unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&file_path)
        .args(["--max-cycles", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let watch_dir = dir.path().join("incoming");
    std::fs::create_dir_all(&watch_dir).unwrap();
    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&watch_dir)
        .args(["--interval-secs", "0", "--max-cycles", "1"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&watch_dir)
        .args([
            "--save-mode",
            "select_destination_folder",
            "--max-cycles",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
}

#[test]
fn watch_max_cycles_one_json_skips_generated_outputs_without_hanging() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let watch_dir = dir.path().join("media");
    std::fs::create_dir_all(&watch_dir).unwrap();
    std::fs::write(watch_dir.join("movie.mkv"), b"video").unwrap();
    std::fs::write(watch_dir.join("movie.synced.srt"), b"1\n").unwrap();
    std::fs::write(watch_dir.join("movie_repaired.srt"), b"1\n").unwrap();
    std::fs::write(watch_dir.join("movie_retimed.srt"), b"1\n").unwrap();
    std::fs::write(watch_dir.join("movie_utf8.srt"), b"1\n").unwrap();
    std::fs::write(watch_dir.join("backup_movie.srt"), b"1\n").unwrap();
    std::fs::write(watch_dir.join("notes.txt"), b"ignore me").unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&watch_dir)
        .args(["--max-cycles", "1", "--interval-secs", "1", "--json"])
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
    assert_eq!(lines.len(), 1, "{lines:?}");
    let summary = &lines[0]["summary"];
    assert_eq!(summary["cycles"], 1);
    assert_eq!(summary["total"], 0);
    assert_eq!(summary["ok"], 0);
    assert_eq!(summary["failed"], 0);
    assert_eq!(summary["skipped"], 0);
    assert_eq!(summary["needs_review"], 0);
}

#[test]
fn watch_syncs_once_and_does_not_loop_on_own_output() {
    let root = workspace_root();
    if !alass_available(&root) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    std::fs::write(&cfg, r#"{"sync_tool":"alass"}"#).unwrap();
    let watch_dir = dir.path().join("incoming");
    std::fs::create_dir_all(&watch_dir).unwrap();

    let sample = watch_dir.join("sample.srt");
    std::fs::write(
        &sample,
        "1\n00:00:01,000 --> 00:00:03,000\n[music] Hello\n\n2\n00:00:02,000 --> 00:00:04,000\nWorld\n",
    )
    .unwrap();
    let video = watch_dir.join("sample.mkv");
    let Ok(status) = Command::new("ffmpeg")
        .args(["-y", "-v", "error", "-i"])
        .arg(&sample)
        .args(["-c:s", "srt"])
        .arg(&video)
        .status()
    else {
        return;
    };
    if !status.success() {
        return;
    }

    let out = cli(&root)
        .args(["--config-file"])
        .arg(&cfg)
        .args(["watch"])
        .arg(&watch_dir)
        .args([
            "--max-cycles",
            "2",
            "--interval-secs",
            "1",
            "--engine",
            "alass",
            "--repair",
            "--strip-hi",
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
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0]["ok"], true);
    assert_eq!(lines[0]["skipped"], false);
    assert_eq!(lines[0]["repair"]["changed"], true);
    let synced_path = PathBuf::from(lines[0]["output"].as_str().unwrap());
    assert!(synced_path.is_file());
    assert!(
        synced_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .contains(".synced."),
        "{}",
        synced_path.display()
    );
    let synced_text = std::fs::read_to_string(&synced_path).unwrap();
    assert!(!synced_text.contains("[music]"), "{synced_text}");

    let summary = &lines[1]["summary"];
    assert_eq!(summary["cycles"], 2);
    assert_eq!(summary["total"], 1);
    assert_eq!(summary["ok"], 1);
    assert_eq!(summary["failed"], 0);
}

/// Parse SRT start timestamps in milliseconds (`HH:MM:SS,mmm --> ...`).
fn parse_srt_start_times_ms(srt: &str) -> Vec<i64> {
    let mut starts = Vec::new();
    for line in srt.lines() {
        if let Some((start, _)) = line.split_once("-->") {
            let start = start.trim().trim_start_matches('\u{feff}');
            let (hms, ms) = start
                .split_once(',')
                .or_else(|| start.split_once('.'))
                .unwrap_or_else(|| panic!("invalid SRT timestamp: {start}"));
            let parts: Vec<i64> = hms
                .split(':')
                .map(|p| {
                    p.parse::<i64>()
                        .unwrap_or_else(|_| panic!("invalid time component in {start}"))
                })
                .collect();
            assert_eq!(parts.len(), 3, "expected HH:MM:SS in {start}");
            let ms = ms.parse::<i64>().expect("valid ms");
            starts.push(parts[0] * 3_600_000 + parts[1] * 60_000 + parts[2] * 1_000 + ms);
        }
    }
    starts
}

/// Format milliseconds as `HH:MM:SS,mmm`.
fn fmt_srt_time(ms: i64) -> String {
    let clamped = ms.max(0);
    let h = clamped / 3_600_000;
    let m = (clamped % 3_600_000) / 60_000;
    let s = (clamped % 60_000) / 1_000;
    let rem = clamped % 1_000;
    format!("{h:02}:{m:02}:{s:02},{rem:03}")
}

/// Build a 16 kHz mono 16-bit PCM WAV containing distinct tone bursts at `windows_ms`.
fn write_synthetic_wav(path: &Path, total_ms: usize, windows_ms: &[(usize, usize)]) {
    let sample_rate = 16_000_usize;
    let total_samples = total_ms * sample_rate / 1_000;
    let mut pcm = Vec::with_capacity(total_samples * 2);
    for i in 0..total_samples {
        let t_ms = i * 1_000 / sample_rate;
        let active = windows_ms
            .iter()
            .any(|&(start, end)| t_ms >= start && t_ms < end);
        let sample: i16 = if active {
            let phase = 2.0 * std::f64::consts::PI * 440.0 * (i as f64) / (sample_rate as f64);
            (phase.sin() * 18_000.0) as i16
        } else {
            0
        };
        pcm.extend_from_slice(&sample.to_le_bytes());
    }
    let data_len = pcm.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_len).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // mono
    wav.extend_from_slice(&(sample_rate as u32).to_le_bytes());
    wav.extend_from_slice(&((sample_rate * 2) as u32).to_le_bytes()); // byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(&pcm);
    std::fs::write(path, wav).expect("write synthetic wav");
}

/// Build an intentionally shifted SRT from true speech/tone `windows_ms`.
fn build_shifted_srt(windows_ms: &[(usize, usize)], shift_ms: i64) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for (idx, &(start, end)) in windows_ms.iter().enumerate() {
        let s = start as i64 + shift_ms;
        let e = end as i64 + shift_ms;
        let _ = writeln!(
            out,
            "{}\n{} --> {}\nSynthetic cue {}\n",
            idx + 1,
            fmt_srt_time(s),
            fmt_srt_time(e),
            idx + 1
        );
    }
    out
}

#[test]
fn sync_engine_aligns_drifted_srt_to_synthetic_wav_end_to_end() {
    // Runs unconditionally (no ffmpeg needed): exercises real CLI + Symphonia
    // native audio decoding + rustfft cross-correlation + SRT writing.
    let windows: &[(usize, usize)] = &[
        (1_000, 2_500),
        (4_000, 5_100),
        (6_800, 8_600),
        (10_400, 11_900),
        (13_500, 15_500),
    ];
    let shift_ms = 2_500_i64;
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let wav = dir.path().join("synthetic_speech.wav");
    let input_srt = dir.path().join("drifted.srt");
    let output_srt = dir.path().join("aligned.srt");

    write_synthetic_wav(&wav, 20_000, windows);
    let drifted = build_shifted_srt(windows, shift_ms);
    std::fs::write(&input_srt, &drifted).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args([
            "sync",
            "--engine",
            "ffsubsync",
            "--output-encoding",
            "utf8",
            "--json",
            "-o",
        ])
        .arg(&output_srt)
        .arg(&wav)
        .arg(&input_srt)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true, "{value:?}");
    assert!(output_srt.is_file(), "synced SRT must exist");
    // Original file must remain untouched.
    assert_eq!(std::fs::read_to_string(&input_srt).unwrap(), drifted);

    let synced_text = std::fs::read_to_string(&output_srt).unwrap();
    let starts = parse_srt_start_times_ms(&synced_text);
    assert_eq!(starts.len(), windows.len(), "{synced_text}");
    for (idx, (&actual_ms, &(expected_ms, _))) in starts.iter().zip(windows.iter()).enumerate() {
        let error_ms = (actual_ms - expected_ms as i64).abs();
        assert!(
            error_ms <= 250,
            "cue {} misaligned: expected {} ms, got {} ms (err {} ms)\n{}",
            idx + 1,
            expected_ms,
            actual_ms,
            error_ms,
            synced_text
        );
    }
}

#[test]
fn sync_engine_aligns_drifted_srt_to_synthetic_mp4_video_end_to_end() {
    // Generates a real short H.264/MPEG4+AAC .mp4 video via ffmpeg from the
    // deterministic tone-burst track and runs the real SubSync engine on it.
    let ffmpeg_ok = Command::new("ffmpeg")
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ffmpeg_ok {
        eprintln!("skipping synthetic MP4 test: ffmpeg not available on PATH");
        return;
    }

    let windows: &[(usize, usize)] = &[
        (1_000, 2_500),
        (4_000, 5_100),
        (6_800, 8_600),
        (10_400, 11_900),
        (13_500, 15_500),
    ];
    let shift_ms = 2_500_i64;
    let dir = tempfile::tempdir().unwrap();
    let cfg = dir.path().join("config.json");
    let wav = dir.path().join("source.wav");
    let mp4 = dir.path().join("synthetic_movie.mp4");
    let input_srt = dir.path().join("synthetic_movie.srt");
    let output_srt = dir.path().join("synthetic_movie.synced.srt");

    write_synthetic_wav(&wav, 20_000, windows);
    let ff = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=160x90:r=10:d=20",
            "-i",
        ])
        .arg(&wav)
        .args([
            "-c:v",
            "mpeg4",
            "-q:v",
            "31",
            "-c:a",
            "aac",
            "-b:a",
            "32k",
            "-ar",
            "16000",
            "-ac",
            "1",
            "-shortest",
        ])
        .arg(&mp4)
        .output()
        .unwrap();
    assert!(
        ff.status.success(),
        "ffmpeg failed: {}",
        String::from_utf8_lossy(&ff.stderr)
    );
    assert!(mp4.is_file());

    let drifted = build_shifted_srt(windows, shift_ms);
    std::fs::write(&input_srt, &drifted).unwrap();

    let out = cli(dir.path())
        .args(["--config-file"])
        .arg(&cfg)
        .args([
            "sync",
            "--engine",
            "ffsubsync",
            "--output-encoding",
            "utf8",
            "--json",
            "-o",
        ])
        .arg(&output_srt)
        .arg(&mp4)
        .arg(&input_srt)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}\nstdout: {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let value = stdout_json(&out);
    assert_eq!(value["ok"], true, "{value:?}");
    let synced_text = std::fs::read_to_string(&output_srt).unwrap();
    let starts = parse_srt_start_times_ms(&synced_text);
    assert_eq!(starts.len(), windows.len(), "{synced_text}");
    for (idx, (&actual_ms, &(expected_ms, _))) in starts.iter().zip(windows.iter()).enumerate() {
        let error_ms = (actual_ms - expected_ms as i64).abs();
        assert!(
            error_ms <= 300,
            "MP4 cue {} misaligned: expected {} ms, got {} ms (err {} ms)\n{}",
            idx + 1,
            expected_ms,
            actual_ms,
            error_ms,
            synced_text
        );
    }
}
