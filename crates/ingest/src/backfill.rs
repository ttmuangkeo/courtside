//! Historical backfill and archive replay.
//!
//! Both are built on the same property: ingesting is idempotent (upserts keyed
//! by ESPN ids; the archive dedupes by sha). That makes "re-run it" the resume
//! mechanism for backfill, and "feed the archive back through the parser" a
//! safe way to rebuild the tables after ESPN drifts or the parser improves.

use std::path::Path;

use chrono::NaiveDate;
use courtside_espn::{Archive, Endpoint};
use courtside_store::Store;

use crate::Ingestor;

/// Rows fetched from `raw_responses` per page during replay.
const REPLAY_PAGE: i64 = 1000;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BackfillReport {
    pub days: u32,
    pub summaries_fetched: u32,
    pub summaries_skipped: u32,
    pub failed_days: u32,
    /// Final games whose summary fetch/ingest failed; a re-run retries them.
    pub failed_summaries: u32,
}

/// `days` counts days attempted (including failed ones), not days that succeeded.
///
/// Walk `from..=to` ascending: fetch each day's scoreboard, then the box score
/// of every final game whose final box we do not yet hold.
///
/// The skip test is `has_final_box`, not `has_box_lines`: live polls write
/// partial box lines for in-progress games, so "has any lines" would wrongly
/// skip a game whose final box was never captured.
///
/// Per-day and per-game failures are logged and skipped; re-running the same
/// range picks up exactly what is missing. An ESPN 429 is not a failure: the
/// run pauses (globally, in the rate limiter) and retries the same request.
pub async fn backfill(
    ing: &Ingestor,
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
) -> anyhow::Result<BackfillReport> {
    anyhow::ensure!(from <= to, "--from ({from}) must not be after --to ({to})");
    let mut report = BackfillReport::default();
    for date in from.iter_days().take_while(|d| *d <= to) {
        report.days += 1;
        if let Err(e) = ing.run_job_patiently(&Endpoint::Scoreboard { date }).await {
            tracing::warn!(%date, error = %e, "scoreboard failed; skipping day");
            report.failed_days += 1;
            continue;
        }
        let games = store.games_on(date).await?;
        let (mut fetched, mut skipped) = (0u32, 0u32);
        // Non-final games on past dates (postponed etc.) have no box to fetch.
        for game in games.iter().filter(|g| g.status.is_final()) {
            if store.has_final_box(game.id).await? {
                skipped += 1;
            } else if let Err(e) = ing
                .run_job_patiently(&Endpoint::Summary { game: game.id })
                .await
            {
                tracing::warn!(%date, game = game.id.0, error = %e, "summary failed; continuing");
                report.failed_summaries += 1;
            } else {
                fetched += 1;
            }
        }
        report.summaries_fetched += fetched;
        report.summaries_skipped += skipped;
        tracing::info!(%date, games = games.len(), fetched, skipped, "backfill day done");
    }
    Ok(report)
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReplayReport {
    pub rows: u64,
    pub failed: u64,
}

/// Re-ingest every archived response, in fetch order, without touching ESPN.
/// This is the safety net for ESPN schema drift: raw payloads are never lost,
/// so a fixed parser can rebuild the tables from them. Per-row failures (bad
/// payload, missing file, unknown endpoint) are counted and logged; only a
/// database failure while paging aborts the run.
///
/// Replay must start from empty derived tables. `injury_snapshots` is an
/// append-only history that compares each report with the player's latest
/// snapshot and assumes non-decreasing `observed_at`; replaying old payloads
/// into a live database would append back-dated rows and fake `Active`
/// recoveries. So a populated database is refused unless `rebuild` is set, in
/// which case the derived tables (not `raw_responses`) are truncated first.
/// The service should be stopped meanwhile.
pub async fn replay(
    ing: &Ingestor,
    store: &Store,
    archive: &Archive,
    rebuild: bool,
) -> anyhow::Result<ReplayReport> {
    if rebuild {
        store.truncate_derived().await?;
    } else if !store.derived_tables_empty().await? {
        anyhow::bail!(
            "derived tables are not empty; replaying into a live database would corrupt \
             the order-sensitive injury history. Stop the service and run `replay --rebuild`"
        );
    }
    let mut report = ReplayReport::default();
    let mut after = 0;
    loop {
        let page = store.raw_page(after, REPLAY_PAGE).await?;
        let Some(last) = page.last() else { break };
        after = last.id;
        for row in &page {
            report.rows += 1;
            let Some(ep) = Endpoint::from_parts(&row.endpoint, &row.params) else {
                tracing::warn!(id = row.id, endpoint = %row.endpoint, path = %row.path, "unknown endpoint; skipping");
                report.failed += 1;
                continue;
            };
            let result = match archive.load(Path::new(&row.path)) {
                Ok(bytes) => ing.ingest_body(&ep, &bytes, row.fetched_at).await,
                Err(e) => Err(e.into()),
            };
            if let Err(e) = result {
                tracing::warn!(id = row.id, endpoint = %row.endpoint, path = %row.path, error = %e, "replay row failed");
                report.failed += 1;
            }
        }
    }
    Ok(report)
}
