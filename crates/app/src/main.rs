//! The always-on service: ingest loop plus the health/status API, sharing one
//! shutdown token.

use std::future::IntoFuture;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use courtside::Config;
use courtside_espn::{Archive, EspnClient, RateLimiter};
use courtside_ingest::Ingestor;
use courtside_store::Store;
use tokio_util::sync::CancellationToken;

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
    courtside::init_tracing();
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

    // Bind before spawning ingest: a port clash then fails startup cleanly
    // instead of leaving a poller running with no API.
    let listener = tokio::net::TcpListener::bind(cfg.bind_addr)
        .await
        .with_context(|| format!("bind {}", cfg.bind_addr))?;
    // Never log database_url: it contains the password.
    tracing::info!(bind_addr = %cfg.bind_addr, archive_dir = %cfg.archive_dir.display(), "courtside started");

    let token = CancellationToken::new();
    let mut ingest_task = tokio::spawn(ingestor.run_forever(token.clone()));

    // The signal only cancels the token; the server and ingest both watch it.
    let signal_token = token.clone();
    tokio::spawn(async move {
        shutdown_signal().await;
        tracing::info!("shutdown signal received");
        signal_token.cancel();
    });

    let serve = axum::serve(listener, courtside_api::router(store))
        .with_graceful_shutdown(token.clone().cancelled_owned())
        .into_future();
    tokio::pin!(serve);

    // Watch both halves. If only the server were awaited, a panicking or
    // returning ingest task would leave /healthz answering "ok" forever and
    // Docker would never restart the container. Whichever half ends first,
    // cancel the token, let the other half wind down, and only then report.
    let (serve_res, ingest_res): (std::io::Result<()>, Result<(), tokio::task::JoinError>) = tokio::select! {
        res = &mut serve => {
            token.cancel();
            (res, (&mut ingest_task).await)
        }
        joined = &mut ingest_task => {
            // An already-cancelled token means a normal signal-driven stop.
            let unexpected = !token.is_cancelled();
            if unexpected {
                tracing::error!(result = ?joined, "ingest task ended unexpectedly; shutting down");
            }
            token.cancel();
            let res = (&mut serve).await;
            if let Err(e) = &res {
                tracing::error!(error = %e, "server error during shutdown");
            }
            if unexpected {
                // Non-zero exit so `restart: unless-stopped` brings us back.
                tracing::info!("courtside stopped");
                anyhow::bail!("ingest task ended unexpectedly");
            }
            (res, joined)
        }
    };
    if let Err(e) = ingest_res {
        tracing::error!(error = %e, "ingest task ended abnormally");
    }
    serve_res.context("serve")?;
    tracing::info!("courtside stopped");
    Ok(())
}
