// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 AutoSubSyncRust Contributors
// Provenance: ported from AutoSubSync main/cli.py (https://github.com/denizsafak/AutoSubSync, GPL-3.0-or-later)

//! Headless CLI (`assy-cli`) reusing the pure-Rust core crates with `--json` output support.

use anyhow::{Context, Result};
use autosubsync_core::{pair_paths, EngineId, OutputEncoding, SubtitleFormat, SyncStatus};
use autosubsync_engines::SyncRequest;
use autosubsync_subtitle::convert::convert_to_srt;
use autosubsync_subtitle::encoding::{decode_bytes, encode_text};
use autosubsync_subtitle::shift::shift_subtitle_text;
use autosubsync_synchronization::{classify_reference, default_engines, run_sync};
use clap::{Parser, Subcommand, ValueEnum};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

#[derive(Parser)]
#[command(
    name = "assy-cli",
    version,
    about = "AutoSubSyncRust headless subtitle synchronization CLI"
)]
struct Cli {
    /// Emit structured JSON on stdout.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Clone, Copy, ValueEnum)]
enum EngineArg {
    Alass,
    Ffsubsync,
}

impl From<EngineArg> for EngineId {
    fn from(v: EngineArg) -> Self {
        match v {
            EngineArg::Alass => Self::Alass,
            EngineArg::Ffsubsync => Self::Ffsubsync,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum OutputEncodingArg {
    Utf8Bom,
    Utf8,
    SameAsInput,
    Disabled,
}

impl From<OutputEncodingArg> for OutputEncoding {
    fn from(v: OutputEncodingArg) -> Self {
        match v {
            OutputEncodingArg::Utf8Bom => Self::Utf8Bom,
            OutputEncodingArg::Utf8 => Self::Utf8,
            OutputEncodingArg::SameAsInput => Self::SameAsInput,
            OutputEncodingArg::Disabled => Self::Disabled,
        }
    }
}

#[derive(Subcommand)]
enum Commands {
    /// Automatically synchronize a subtitle file against a video, audio, or reference subtitle.
    Sync {
        reference: PathBuf,
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        engine: Option<EngineArg>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long)]
        arg: Vec<String>,
    },
    /// Shift subtitle timestamps by a fixed number of milliseconds.
    Shift {
        subtitle: PathBuf,
        #[arg(allow_hyphen_values = true)]
        offset_ms: i64,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
    },
    /// Convert a subtitle file (VTT, ASS/SSA, SUB, TTML/DFXP) to SRT.
    Convert {
        subtitle: PathBuf,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(long)]
        encoding: Option<String>,
        #[arg(long)]
        lang: Option<String>,
        #[arg(long, value_enum, default_value = "utf8-bom")]
        output_encoding: OutputEncodingArg,
    },
    /// Pair reference media files and subtitle files by filename similarity.
    Pair {
        #[arg(long, required = true)]
        refs: Vec<String>,
        #[arg(long, required = true)]
        subs: Vec<String>,
    },
    /// Inspect compiled synchronization engines and their availability.
    Engines,
}

fn default_out_path(input: &Path, suffix: &str, new_ext: Option<&str>) -> PathBuf {
    let parent = input.parent().unwrap_or_else(|| Path::new("."));
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("subtitle");
    let ext = new_ext
        .or_else(|| input.extension().and_then(|e| e.to_str()))
        .unwrap_or("srt");
    parent.join(format!("{stem}{suffix}.{ext}"))
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Sync {
            reference,
            subtitle,
            output,
            engine,
            encoding,
            lang,
            arg,
        } => {
            let output_path =
                output.unwrap_or_else(|| default_out_path(&subtitle, "_synced", None));
            let req = SyncRequest {
                reference_kind: classify_reference(&reference),
                reference_path: reference,
                subtitle_path: subtitle,
                output_path,
                encoding_override: encoding,
                language_hint: lang,
                custom_args: arg,
            };
            let cancel = AtomicBool::new(false);
            let outcome = run_sync(&req, engine.map(Into::into), &cancel, None);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&outcome)?);
            } else {
                println!("{:?}: {}", outcome.status, outcome.message);
                if let Some(p) = &outcome.output_path {
                    println!("Output: {p}");
                }
            }
            if matches!(outcome.status, SyncStatus::Failed | SyncStatus::Cancelled) {
                std::process::exit(1);
            }
        }
        Commands::Shift {
            subtitle,
            offset_ms,
            output,
            encoding,
            lang,
            output_encoding,
        } => {
            let fmt = SubtitleFormat::from_path(&subtitle)
                .with_context(|| format!("Unsupported subtitle format: {}", subtitle.display()))?;
            let raw = std::fs::read(&subtitle)?;
            let (text, in_enc) = decode_bytes(&raw, encoding.as_deref(), lang.as_deref())?;
            let shifted = shift_subtitle_text(&text, fmt, offset_ms)?;
            let suffix = if offset_ms >= 0 {
                format!("_+{offset_ms}ms")
            } else {
                format!("_{offset_ms}ms")
            };
            let out_path = output.unwrap_or_else(|| default_out_path(&subtitle, &suffix, None));
            std::fs::write(
                &out_path,
                encode_text(&shifted, &output_encoding.into(), in_enc),
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"status": "success", "output_path": out_path, "offset_ms": offset_ms})
                );
            } else {
                println!("Shifted {:+} ms -> {}", offset_ms, out_path.display());
            }
        }
        Commands::Convert {
            subtitle,
            output,
            encoding,
            lang,
            output_encoding,
        } => {
            let fmt = SubtitleFormat::from_path(&subtitle)
                .with_context(|| format!("Unsupported subtitle format: {}", subtitle.display()))?;
            let raw = std::fs::read(&subtitle)?;
            let (text, in_enc) = decode_bytes(&raw, encoding.as_deref(), lang.as_deref())?;
            let srt = convert_to_srt(&text, fmt)?;
            let out_path = output.unwrap_or_else(|| default_out_path(&subtitle, "", Some("srt")));
            std::fs::write(
                &out_path,
                encode_text(&srt, &output_encoding.into(), in_enc),
            )?;
            if cli.json {
                println!(
                    "{}",
                    serde_json::json!({"status": "success", "output_path": out_path})
                );
            } else {
                println!("Converted -> {}", out_path.display());
            }
        }
        Commands::Pair { refs, subs } => {
            let res = pair_paths(&refs, &subs);
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                for (r, s) in &res.pairs {
                    println!("{r}  <->  {s}");
                }
            }
        }
        Commands::Engines => {
            let infos: Vec<_> = default_engines().into_iter().map(|e| e.info()).collect();
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&infos)?);
            } else {
                for info in infos {
                    println!(
                        "{:<12} [{}] ({}) {}",
                        info.id,
                        if info.available {
                            "available"
                        } else {
                            "missing"
                        },
                        info.stage,
                        info.detail
                    );
                }
            }
        }
    }
    Ok(())
}
