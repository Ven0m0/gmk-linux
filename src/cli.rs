use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "gmk-linux", version, about = "Native Linux userspace driver for GMK joystick devices")]
struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List connected supported GMK devices.
    List,
    /// Inspect a supported device and optionally stream raw reports.
    Probe {
        #[arg(long)]
        device: Option<String>,
        #[arg(long)]
        dump: bool,
    },
    /// Run the configured virtual input device.
    Run {
        #[arg(long)]
        config: Option<PathBuf>,
    },
}

pub fn run() -> Result<()> {
    match Args::parse().command {
        Command::List => bail!("not implemented yet; follow PLAN.md"),
        Command::Probe { .. } => bail!("not implemented yet; follow PLAN.md"),
        Command::Run { .. } => bail!("not implemented yet; follow PLAN.md"),
    }
}
