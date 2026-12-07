//! Operator tool: historical backfill and archive replay. Runs beside the
//! always-on service, against the same database and archive.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use courtside::Config;
use courtside_espn::{Archive, EspnClient, RateLimiter};
use courtside_ingest::{Ingestor, backfill, replay};
use courtside_store::Store;

/// The CLI is a separate process from the service on the same VM, and each
/// process has its own `RateLimiter`, so ESPN would see two independent 1 s
/// streams. Backing off to 2 s keeps the combined rate polite. (A
/// cross-process limiter is out of scope.)
const CLI_MIN_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Parser)]
#[command(name = "courtside-cli", about = "Courtside backfill and replay tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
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
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    courtside::init_tracing();
    let cfg = Config::from_env()?;

    // Never log database_url: it contains the password.
    let store = Store::connect(&cfg.database_url)
        .await
        .context("connect to database")?;
    store.migrate().await.context("run migrations")?;

    let client = EspnClient::new(
        cfg.espn_site_base.clone(),
        Arc::new(RateLimiter::new(CLI_MIN_INTERVAL)),
    );
    let archive = Archive::new(cfg.archive_dir.clone());
    let ingestor = Ingestor::new(client, Archive::new(cfg.archive_dir.clone()), store.clone());

    // Exit codes: 0 clean, 1 fatal error (anyhow), 2 finished but some work
    // failed, so a script or operator does not mistake a partial run for clean.
    match cli.command {
        Command::Backfill { from, to } => {
            let r = backfill(&ingestor, &store, from, to).await?;
            tracing::info!(?r, "backfill finished");
            println!(
                "backfill {from}..={to}: {} days attempted, {} summaries fetched, {} skipped, {} failed days, {} failed summaries",
                r.days, r.summaries_fetched, r.summaries_skipped, r.failed_days, r.failed_summaries
            );
            let failures = r.failed_days + r.failed_summaries;
            if failures > 0 {
                println!(
                    "{failures} failures - re-run the same command to resume; finished days are skipped"
                );
                std::process::exit(2);
            }
        }
        Command::Replay { rebuild } => {
            let r = replay(&ingestor, &store, &archive, rebuild).await?;
            tracing::info!(?r, "replay finished");
            println!("replay: {} rows, {} failed", r.rows, r.failed);
            if r.failed > 0 {
                println!("{} failures - see the warnings above", r.failed);
                std::process::exit(2);
            }
        }
    }
    Ok(())
}
