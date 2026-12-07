//! The always-on service: ingest loop plus the health/status API, sharing one
//! shutdown token.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use courtside::Config;
use courtside_espn::{Archive, EspnClient, RateLimiter};
use courtside_ingest::Ingestor;
use courtside_store::Store;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

fn init_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if std::env::var("LOG_FORMAT").as_deref() == Ok("json") {
        builder.json().init();
    } else {
        builder.init();
    }
}

/// Resolves on SIGINT (dev ctrl-c) or SIGTERM (container stop).
async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();
    let cfg = Config::from_env()?;

    let store = Store::connect(&cfg.database_url)
        .await
        .context("connect to database")?;
    store.migrate().await.context("run migrations")?;

    // One limiter for the whole process keeps us at >= 1 s between ESPN calls.
    let limiter = Arc::new(RateLimiter::new(Duration::from_secs(1)));
    let client = EspnClient::new(cfg.espn_site_base.clone(), limiter);
    let ingestor = Arc::new(Ingestor::new(
        client,
        Archive::new(cfg.archive_dir.clone()),
        store.clone(),
    ));

    let token = CancellationToken::new();
    let ingest_task = tokio::spawn(ingestor.run_forever(token.clone()));

    let listener = tokio::net::TcpListener::bind(cfg.bind_addr)
        .await
        .with_context(|| format!("bind {}", cfg.bind_addr))?;
    // Never log database_url: it contains the password.
    tracing::info!(bind_addr = %cfg.bind_addr, archive_dir = %cfg.archive_dir.display(), "courtside started");

    let serve_token = token.clone();
    axum::serve(listener, courtside_api::router(store))
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            tracing::info!("shutdown signal received");
            serve_token.cancel();
        })
        .await
        .context("serve")?;

    // Also covers the server exiting on its own: stop ingest either way.
    token.cancel();
    if let Err(e) = ingest_task.await {
        tracing::error!(error = %e, "ingest task ended abnormally");
    }
    tracing::info!("courtside stopped");
    Ok(())
}
