//! The clap command line.

use std::path::PathBuf;

use chrono::NaiveDate;
use clap::{Parser, Subcommand};

use crate::backtest_cmd::{Mode, Override, parse_override};

#[derive(Debug, Parser)]
#[command(
    name = "courtside-cli",
    about = "Courtside backfill, replay, projection and backtest tools"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Fetch scoreboards and final box scores for a date range (inclusive).
    /// Safe to re-run: games whose final box is already stored are skipped,
    /// so re-running is how an interrupted backfill resumes.
    Backfill {
        /// First date, YYYY-MM-DD
        #[arg(long)]
        from: NaiveDate,
        /// Last date, YYYY-MM-DD
        #[arg(long)]
        to: NaiveDate,
    },
    /// Re-ingest every archived response into the database without calling
    /// ESPN (rebuilds tables after a parser fix or schema drift). Refuses to
    /// run against a populated database unless `--rebuild` is given.
    Replay {
        /// Truncate the derived tables first (never raw_responses). Stop the
        /// service before using this: injury history is order-sensitive.
        #[arg(long)]
        rebuild: bool,
    },
    /// Project every player in the games on one date (ET) and print a
    /// scorecard per game. Read-only.
    Project {
        /// Game date (America/New_York), YYYY-MM-DD
        #[arg(long)]
        date: NaiveDate,
        /// Print the projections as JSON instead of tables
        #[arg(long)]
        json: bool,
    },
    /// Backtest the model against final games in a date range (inclusive, ET
    /// dates) and print MAE vs. the baseline plus a per-factor ablation.
    /// Read-only (apart from the optional JSON file).
    Backtest {
        /// First date, YYYY-MM-DD
        #[arg(long)]
        from: NaiveDate,
        /// Last date, YYYY-MM-DD
        #[arg(long)]
        to: NaiveDate,
        /// How each game's OUT players are decided: `hindsight` (rotation
        /// players who didn't play) or `asof` (injury report as of the tip)
        #[arg(long, value_enum)]
        mode: Mode,
        /// Also write the report as pretty JSON to this path
        #[arg(long)]
        json: Option<PathBuf>,
        /// Override one tunable model parameter, `key=value` (repeatable):
        /// a `k_*` shrinkage constant or a half-life. For tuning sweeps.
        #[arg(long = "set", value_name = "KEY=VALUE", value_parser = parse_override)]
        set: Vec<Override>,
        /// Skip the per-factor ablation (one projection pass instead of
        /// eight), for quick parameter sweeps
        #[arg(long)]
        no_ablation: bool,
    },
}
