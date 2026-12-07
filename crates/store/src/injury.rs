//! Injury snapshots: an append-only history written only when something changes.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use courtside_domain::InjuryReport;

use crate::{Result, Store};

impl Store {
    /// Apply an injury report batch observed at `observed_at`; returns how many
    /// snapshots were appended. All-or-nothing (one transaction).
    ///
    /// * A report appends a snapshot only if its status or comment differs from
    ///   the player's latest snapshot (or the player has none). A team change
    ///   alone does not count as a change.
    /// * If a player appears twice in `reports`, the first occurrence wins.
    /// * With `full_league = true` the batch is the complete league list, so any
    ///   player whose latest status is not `Active` and who is absent from the
    ///   batch has recovered: append an `Active` snapshot for them. Per-game
    ///   lists (`full_league = false`) are partial and never clear anyone.
    pub async fn apply_injuries(
        &self,
        reports: &[InjuryReport],
        observed_at: DateTime<Utc>,
        full_league: bool,
    ) -> Result<usize> {
        let mut seen = HashSet::new();
        let reports: Vec<_> = reports.iter().filter(|r| seen.insert(r.player)).collect();
        let players: Vec<i64> = reports.iter().map(|r| r.player.0).collect();
        let teams: Vec<Option<i64>> = reports.iter().map(|r| r.team.map(|t| t.0)).collect();
        let statuses: Vec<String> = reports.iter().map(|r| r.status.as_str()).collect();
        let comments: Vec<Option<String>> = reports.iter().map(|r| r.comment.clone()).collect();

        let mut tx = self.pool.begin().await?;

        // Append where the incoming report differs from the player's latest
        // snapshot (DISTINCT ON picks the newest row per player). The LEFT JOIN
        // yields NULLs for players with no history, which always append.
        // IS DISTINCT FROM is NULL-safe, so null -> "x" and "x" -> null count.
        let changed = sqlx::query!(
            "WITH incoming AS (
                 SELECT * FROM UNNEST($1::bigint[], $2::bigint[], $3::text[], $4::text[])
                     AS i(player_id, team_id, status, comment)
             ), latest AS (
                 SELECT DISTINCT ON (player_id) player_id, status, comment
                 FROM injury_snapshots
                 WHERE player_id = ANY($1)
                 ORDER BY player_id, observed_at DESC, id DESC
             )
             INSERT INTO injury_snapshots (player_id, team_id, status, comment, observed_at)
             SELECT i.player_id, i.team_id, i.status, i.comment, $5
             FROM incoming i
             LEFT JOIN latest l ON l.player_id = i.player_id
             WHERE l.player_id IS NULL
                OR l.status IS DISTINCT FROM i.status
                OR l.comment IS DISTINCT FROM i.comment",
            &players,
            &teams as &[Option<i64>],
            &statuses,
            &comments as &[Option<String>],
            observed_at
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();

        // Clear-on-absence: latest status is not Active and the player is not in
        // this full-league batch -> they dropped off the list, i.e. are healthy.
        // The new row keeps the team from the latest snapshot.
        let cleared = if full_league {
            sqlx::query!(
                "INSERT INTO injury_snapshots (player_id, team_id, status, comment, observed_at)
                 SELECT l.player_id, l.team_id, 'Active', NULL, $2
                 FROM (
                     SELECT DISTINCT ON (player_id) player_id, team_id, status
                     FROM injury_snapshots
                     ORDER BY player_id, observed_at DESC, id DESC
                 ) l
                 WHERE l.status <> 'Active' AND l.player_id <> ALL($1)",
                &players,
                observed_at
            )
            .execute(&mut *tx)
            .await?
            .rows_affected()
        } else {
            0
        };

        tx.commit().await?;
        Ok((changed + cleared) as usize)
    }
}
