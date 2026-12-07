//! Confirmed starting lineups.

use chrono::{DateTime, Utc};
use courtside_domain::{GameId, PlayerId, TeamId};

use crate::{Result, Store};

impl Store {
    /// Record starters for a game. Keeps the *earliest* `confirmed_at` per
    /// `(game, player)` (and the team/source of that earliest observation), so
    /// "when did we first know" is stable across repeated polls.
    pub async fn upsert_starters(
        &self,
        game: GameId,
        starters: &[(TeamId, PlayerId)],
        confirmed_at: DateTime<Utc>,
        source: &str,
    ) -> Result<()> {
        // Same observation time for the whole slice, so a repeated player is
        // identical either way; dedupe only to satisfy ON CONFLICT.
        // First occurrence wins; BTreeMap keeps the rows sorted by player id so
        // concurrent upserts lock rows in a consistent order (no deadlocks).
        let mut by_player = std::collections::BTreeMap::new();
        for (team, player) in starters {
            by_player.entry(*player).or_insert(*team);
        }
        let starters: Vec<_> = by_player.into_iter().map(|(p, t)| (t, p)).collect();
        let teams: Vec<i64> = starters.iter().map(|(t, _)| t.0).collect();
        let players: Vec<i64> = starters.iter().map(|(_, p)| p.0).collect();
        sqlx::query!(
            "INSERT INTO lineups (game_id, team_id, player_id, confirmed_at, source)
             SELECT $1, t, p, $4, $5 FROM UNNEST($2::bigint[], $3::bigint[]) AS u(t, p)
             ON CONFLICT (game_id, player_id) DO UPDATE
             SET team_id = EXCLUDED.team_id,
                 source = EXCLUDED.source,
                 confirmed_at = EXCLUDED.confirmed_at
             WHERE EXCLUDED.confirmed_at < lineups.confirmed_at",
            game.0,
            &teams,
            &players,
            confirmed_at,
            source
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
