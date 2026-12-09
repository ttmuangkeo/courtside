//! Operator tool: historical backfill, archive replay, projections and
//! backtests. Runs beside the always-on service, against the same database and
//! archive.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use clap::Parser;
use courtside::Config;
use courtside_cli::{Cli, Command, backtest_cmd, project_cmd};
use courtside_espn::{Archive, EspnClient, RateLimiter};
use courtside_ingest::{Ingestor, backfill, replay};
use courtside_store::Store;
use tracing_subscriber::EnvFilter;

/// The CLI is a separate process from the service on the same VM, and each
/// process has its own `RateLimiter`, so ESPN would see two independent 1 s
/// streams. Backing off to 2 s keeps the combined rate polite. (A
/// cross-process limiter is out of scope.)
const CLI_MIN_INTERVAL: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Project { .. } | Command::Backtest { .. } => init_stderr_tracing(),
        Command::Backfill { .. } | Command::Replay { .. } => courtside::init_tracing(),
    }
    let cfg = Config::from_env()?;

    // Never log database_url: it contains the password. The reporting commands
    // run against the live database and must not write it, so they get a
    // read-only pool (any write fails); backfill/replay get a normal one.
    let store = match cli.command {
        Command::Project { .. } | Command::Backtest { .. } => {
            Store::connect_read_only(&cfg.database_url).await
        }
        Command::Backfill { .. } | Command::Replay { .. } => {
            Store::connect(&cfg.database_url).await
        }
    }
    .context("connect to database")?;

    // Exit codes: 0 clean, 1 fatal error (anyhow), 2 finished but some work
    // failed (backfill/replay only), so a script or operator does not mistake a
    // partial run for clean. clap also exits 2 on a usage error, before any work.
    match cli.command {
        // Read-only: no migrations, no ESPN client, read-only pool.
        Command::Project { date, json } => project_cmd::run(&store, date, json).await?,
        Command::Backtest {
            from,
            to,
            mode,
            json,
            set,
            no_ablation,
        } => {
            let params = backtest_cmd::params_with(&set);
            backtest_cmd::run(&store, from, to, mode, json, &params, !no_ablation).await?
        }
        Command::Backfill { from, to } => {
            let ingestor = ingest_setup(&cfg, &store).await?;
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
            let ingestor = ingest_setup(&cfg, &store).await?;
            let archive = Archive::new(cfg.archive_dir.clone());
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

/// Backfill and replay only: run migrations and build the ESPN ingestor.
async fn ingest_setup(cfg: &Config, store: &Store) -> Result<Ingestor> {
    store.migrate().await.context("run migrations")?;
    let client = EspnClient::new(
        cfg.espn_site_base.clone(),
        Arc::new(RateLimiter::new(CLI_MIN_INTERVAL)),
    );
    Ok(Ingestor::new(
        client,
        Archive::new(cfg.archive_dir.clone()),
        store.clone(),
    ))
}

/// Logs to stderr for the reporting commands, so stdout carries only their
/// output (`project --json` stays parseable even if sqlx warns about a slow
/// query). Honours `RUST_LOG` like the service; plain text only.
fn init_stderr_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}
