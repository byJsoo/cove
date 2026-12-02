use anyhow::Context;
use clap::{Parser, Subcommand};
use std::{path::PathBuf, time::Instant};

#[derive(Parser)]
#[command(name = "cove-harness")]
#[command(about = "Synthetic Library fixtures and native scan benchmarks")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    Generate {
        path: PathBuf,
        #[arg(long, default_value_t = 1_000)]
        count: usize,
    },
    Scan {
        path: PathBuf,
    },
    Bench {
        path: PathBuf,
        #[arg(long, default_value_t = 10)]
        iterations: usize,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Generate { path, count } => {
            cove_harness::write_synthetic_library(&path, count)
                .with_context(|| format!("writing synthetic Library to {}", path.display()))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "path": path,
                    "saves": count,
                }))?
            );
        }
        Command::Scan { path } => {
            println!(
                "{}",
                serde_json::to_string_pretty(&cove_harness::scan_summary(&path)?)?
            );
        }
        Command::Bench { path, iterations } => {
            let started = Instant::now();
            let mut last = None;
            for _ in 0..iterations {
                last = Some(cove_harness::scan_summary(&path)?);
            }
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "path": path,
                    "iterations": iterations,
                    "totalMs": elapsed,
                    "meanScanMs": elapsed / iterations as f64,
                    "lastScan": last,
                }))?
            );
        }
    }
    Ok(())
}
