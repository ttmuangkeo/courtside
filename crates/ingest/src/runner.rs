//! Fetch -> archive -> record -> parse -> store, plus the polling loop.
//!
//! Two ordering rules carry the design:
//!
//! * **Archive first.** Every response is written to the archive and recorded
//!   in `raw_responses` *before* it is parsed. A parser bug or a schema drift
//!   then costs nothing: the raw payload is safe and can be replayed through
//!   [`Ingestor::ingest_body`] once the parser is fixed.
//! * **Catalog before facts.** Venues, teams, players and games are upserted
//!   before the rows that refer to them (box lines, lineups, injuries), so
//!   the foreign keys (games -> teams/venues) always resolve.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use courtside_domain::{GameId, nba_game_date};
use courtside_espn::{
    Archive, Endpoint, EspnClient, FetchError, parse_injuries, parse_scoreboard, parse_summary,
};
use courtside_store::Store;
use tokio_util::sync::CancellationToken;

use crate::due_polls;

/// How often the loop re-evaluates what is due.
const TICK: Duration = Duration::from_secs(10);
/// `lineups.source` for starters taken from a summary's box score.
const STARTER_SOURCE: &str = "espn_boxscore";

pub struct Ingestor {
    client: EspnClient,
    archive: Archive,
    store: Store,
}

impl Ingestor {
    pub fn new(client: EspnClient, archive: Archive, store: Store) -> Self {
        Self {
            client,
            archive,
            store,
        }
    }

    /// Fetch `ep`, archive the raw body, record it, then parse it into the store.
    ///
    /// A parse (or store) failure is returned as `Err`, but the raw response is
    /// already archived and recorded by then, so nothing is lost. (Only a
    /// cancel or DB failure between archiving and recording leaves an orphan
    /// file that replay cannot see.)
    pub async fn run_job(&self, ep: &Endpoint) -> Result<()> {
        let fetched = self
            .client
            .fetch(ep)
            .await
            .with_context(|| format!("fetching {}", ep.name()))?;
        let rel = self
            .archive
            .store(&fetched)
            .context("archiving raw response")?;
        let rel_path = rel.to_string_lossy().into_owned();
        self.store
            .record_raw(
                ep.name(),
                &ep.params(),
                fetched.fetched_at,
                &fetched.sha256,
                &rel_path,
                fetched.body.len() as i64,
            )
            .await
            .context("recording raw response")?;

        // `ingest_body` doesn't know the archive path (replay feeds it bodies
        // from the archive), so the failure is logged here, where it is known.
        if let Err(e) = self
            .ingest_body(ep, &fetched.body, fetched.fetched_at)
            .await
        {
            tracing::error!(
                endpoint = ep.name(),
                params = %ep.params(),
                archive_path = %rel_path,
                error = %format!("{e:#}"),
                "ingest failed; raw response kept in archive"
            );
            return Err(e);
        }
        Ok(())
    }

    /// Parse `body` and write it to the store. Shared by live polling and
    /// replay of archived responses (`fetched_at` is when ESPN answered).
    pub async fn ingest_body(
        &self,
        ep: &Endpoint,
        body: &[u8],
        fetched_at: DateTime<Utc>,
    ) -> Result<()> {
        match ep {
            Endpoint::Scoreboard { .. } => {
                let data = parse_scoreboard(body)?;
                self.store.upsert_venues(&data.venues).await?;
                self.store.upsert_teams(&data.teams).await?;
                self.store.upsert_games(&data.games).await?;
            }
            Endpoint::Injuries => {
                let data = parse_injuries(body)?;
                self.store.upsert_players(&data.players).await?;
                if data.reports.is_empty() {
                    // The league-wide apply treats absence as recovery, so an
                    // empty list (an ESPN hiccup) would mark every injured
                    // player Active. Skip it rather than wipe the injury table.
                    tracing::warn!("league injury list is empty; not applying it");
                } else {
                    self.store
                        .apply_injuries(&data.reports, fetched_at, true)
                        .await?;
                }
            }
            Endpoint::Summary { .. } => {
                let data = parse_summary(body)?;
                if let Some(venue) = &data.venue {
                    self.store
                        .upsert_venues(std::slice::from_ref(venue))
                        .await?;
                }
                self.store.upsert_teams(&data.teams).await?;
                self.store.upsert_players(&data.players).await?;
                self.store.set_game_status(data.game, &data.status).await?;
                if !data.lines.is_empty() {
                    self.store.upsert_box_lines(&data.lines).await?;
                    // Only a final-status summary has the complete box, so only
                    // then is it marked captured (see `Store::mark_final_box`).
                    if data.status.is_final() {
                        self.store.mark_final_box(data.game, fetched_at).await?;
                    }
                }
                if !data.starters.is_empty() {
                    self.store
                        .upsert_starters(data.game, &data.starters, fetched_at, STARTER_SOURCE)
                        .await?;
                }
                // A per-game list is partial: it never clears anyone. And only a
                // game that is still live is news: the 5-minute league feed is
                // the source of truth for current status, while a final game's
                // list is history. Backfill fetches thousands of old final
                // summaries "now", and stamping their game-time statuses with
                // the fetch time would present them as current.
                if !data.status.is_final() && !data.injuries.is_empty() {
                    self.store
                        .apply_injuries(&data.injuries, fetched_at, false)
                        .await?;
                }
            }
        }
        Ok(())
    }

    /// Like [`Ingestor::run_job`], but an ESPN 429 is not a failure: the
    /// shared rate limiter is already paused (see `RateLimiter`), so log it
    /// and try the same request again; the retry's `acquire` waits out the
    /// pause. Used by backfill, which should slow down rather than skip days.
    /// There is no attempt cap: every 429 lengthens the pause (up to 15 min),
    /// so a long ESPN block costs time, not requests.
    pub async fn run_job_patiently(&self, ep: &Endpoint) -> Result<()> {
        loop {
            match self.run_job(ep).await {
                Err(e) if is_rate_limited(&e) => tracing::info!(
                    endpoint = ep.name(),
                    params = %ep.params(),
                    "rate limited; retrying after the global pause"
                ),
                res => return res,
            }
        }
    }

    /// Poll until `shutdown` fires. Every [`TICK`] it asks the pure scheduler
    /// what is due and runs those jobs one by one (the shared rate limiter
    /// spaces the requests). Failures are logged and never stop the loop;
    /// `last` is updated on failure too, so a broken endpoint is retried on
    /// its normal cadence instead of in a tight loop. The exception is an
    /// ESPN 429: the shared rate limiter is paused, so every job (this tick's
    /// remaining ones included) waits it out in `acquire`, and the rate-limited
    /// endpoint's `last` is left unchanged, so it stays due and is retried on
    /// the first tick after the pause instead of a full interval later.
    ///
    /// Jobs and the sleep are raced against `shutdown`: one fetch can sit in
    /// retry backoff for minutes and we still want to stop promptly. A job
    /// cut off is nearly always safe: a response is only lost if shutdown
    /// lands in the millisecond window between `archive.store` and
    /// `record_raw` (the file exists but has no `raw_responses` row, so replay
    /// cannot see it). Anything recorded but unparsed can be replayed.
    pub async fn run_forever(self: Arc<Self>, shutdown: CancellationToken) {
        let mut last: HashMap<Endpoint, DateTime<Utc>> = HashMap::new();
        loop {
            let due = match self.plan(&last).await {
                Ok(due) => due,
                Err(e) => {
                    tracing::error!(error = %format!("{e:#}"), "could not plan polls");
                    Vec::new()
                }
            };
            for ep in due {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    res = self.run_job(&ep) => {
                        if let Err(e) = &res
                            && is_rate_limited(e)
                        {
                            // The limiter already logged the pause; keep it due.
                            continue;
                        }
                        if let Err(e) = res {
                            tracing::warn!(
                                endpoint = ep.name(),
                                params = %ep.params(),
                                error = %format!("{e:#}"),
                                "poll job failed"
                            );
                        }
                        last.insert(ep, Utc::now());
                    }
                }
            }
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = tokio::time::sleep(TICK) => {}
            }
        }
    }

    /// Load today's and yesterday's games and ask the scheduler what is due.
    async fn plan(&self, last: &HashMap<Endpoint, DateTime<Utc>>) -> Result<Vec<Endpoint>> {
        let now = Utc::now();
        let today = nba_game_date(now);
        let mut games = self
            .store
            .games_on(today - chrono::Duration::days(1))
            .await?;
        games.extend(self.store.games_on(today).await?);

        // `has_box_lines` can't tell a partial in-progress box from the final
        // one, so "final box owed" is tracked explicitly (`final_box_at`).
        let mut needs_final_box: HashSet<GameId> = HashSet::new();
        for g in games.iter().filter(|g| g.status.is_final()) {
            if !self.store.has_final_box(g.id).await? {
                needs_final_box.insert(g.id);
            }
        }
        Ok(due_polls(now, &games, &needs_final_box, last))
    }
}

/// Whether a job failed because ESPN answered 429 (anywhere in the error chain).
fn is_rate_limited(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        matches!(
            c.downcast_ref::<FetchError>(),
            Some(FetchError::RateLimited { .. })
        )
    })
}
