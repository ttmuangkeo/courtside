//! Historical backfill and archive replay.
//!
//! Both are built on the same property: ingesting is idempotent (upserts keyed
//! by ESPN ids; the archive dedupes by sha). That makes "re-run it" the resume
//! mechanism for backfill, and "feed the archive back through the parser" a
//! safe way to rebuild the tables after ESPN drifts or the parser improves.

use std::path::Path;
use std::time::Duration;

use chrono::NaiveDate;
use courtside_espn::{Archive, Endpoint, FetchError};
use courtside_store::Store;
use tokio::time::Instant;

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

/// How backfill rides out a period when ESPN cannot be reached at all.
///
/// A skipped day is a hole someone has to notice and re-run, and an outage
/// fails every day the same way, so skipping during one turns a 10-minute
/// network blip into hundreds of holes (that happened on the first real run,
/// when the laptop slept). Instead the same request is retried, waiting
/// `first_wait`, then doubling up to `max_wait`, until the outage has lasted
/// `give_up_after`; then the run stops with an error, and re-running resumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutagePolicy {
    pub first_wait: Duration,
    pub max_wait: Duration,
    pub give_up_after: Duration,
}

impl Default for OutagePolicy {
    /// 30 s, doubling to 5 min, for up to an hour: long enough for a router
    /// reboot or a VM migration, short enough that a dead run gets noticed.
    fn default() -> Self {
        Self {
            first_wait: Duration::from_secs(30),
            max_wait: Duration::from_secs(5 * 60),
            give_up_after: Duration::from_secs(60 * 60),
        }
    }
}

/// [`backfill_with`] using the default [`OutagePolicy`].
pub async fn backfill(
    ing: &Ingestor,
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
) -> anyhow::Result<BackfillReport> {
    backfill_with(ing, store, from, to, &OutagePolicy::default()).await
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
/// Failures come in two kinds, handled differently:
/// - **This request is bad** (404, unparseable payload): logged, counted and
///   skipped; the rest of the range is unaffected.
/// - **ESPN is unreachable** (5xx, timeouts, no network after the client's
///   own retries): the same request is retried per `outage`, and if the
///   outage outlasts it the run stops with an error rather than skipping.
///
/// Either way, re-running the same range picks up exactly what is missing. An
/// ESPN 429 is neither: the run pauses (globally, in the rate limiter) and
/// retries the same request.
pub async fn backfill_with(
    ing: &Ingestor,
    store: &Store,
    from: NaiveDate,
    to: NaiveDate,
    outage: &OutagePolicy,
) -> anyhow::Result<BackfillReport> {
    anyhow::ensure!(from <= to, "--from ({from}) must not be after --to ({to})");
    let mut report = BackfillReport::default();
    for date in from.iter_days().take_while(|d| *d <= to) {
        report.days += 1;
        if let Err(e) = fetch_through_outages(ing, &Endpoint::Scoreboard { date }, outage).await {
            if is_outage(&e) {
                return Err(e);
            }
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
            } else if let Err(e) =
                fetch_through_outages(ing, &Endpoint::Summary { game: game.id }, outage).await
            {
                if is_outage(&e) {
                    return Err(e);
                }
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

/// Run `ep`, retrying it for as long as `policy` allows while ESPN is
/// unreachable. Any other result, success or a request-specific failure,
/// returns at once. An error that [`is_outage`] is the policy giving up.
async fn fetch_through_outages(
    ing: &Ingestor,
    ep: &Endpoint,
    policy: &OutagePolicy,
) -> anyhow::Result<()> {
    let mut outage_began: Option<Instant> = None;
    let mut wait = policy.first_wait;
    loop {
        match ing.run_job_patiently(ep).await {
            Err(e) if is_outage(&e) => {
                let lasted = outage_began.get_or_insert_with(Instant::now).elapsed();
                if lasted >= policy.give_up_after {
                    return Err(e.context(format!(
                        "ESPN unreachable for {}s; stopping. Re-run the same command to resume",
                        lasted.as_secs()
                    )));
                }
                tracing::warn!(
                    endpoint = ep.name(),
                    params = %ep.params(),
                    error = %e,
                    retry_in_s = wait.as_secs_f64(),
                    outage_s = lasted.as_secs(),
                    "ESPN unreachable; retrying the same request"
                );
                tokio::time::sleep(wait.min(policy.give_up_after - lasted)).await;
                wait = (wait * 2).min(policy.max_wait);
            }
            res => return res,
        }
    }
}

/// Did `e` come from ESPN or the network being down, as opposed to this
/// particular request being bad?
fn is_outage(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<FetchError>()
            .is_some_and(FetchError::is_transient)
    })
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
