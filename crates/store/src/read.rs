//! Read-only queries behind the browsing API: teams, games, scores, series and
//! the "latest data" versions used for cache validation.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{Game, GameId, GameStatus, Team, TeamId, Venue, VenueId};

use crate::{Result, Store, StoreError};

impl Store {
    /// All teams, ordered by abbreviation.
    pub async fn teams(&self) -> Result<Vec<Team>> {
        let rows =
            sqlx::query!("SELECT id, abbreviation, name FROM teams ORDER BY abbreviation, id")
                .fetch_all(&self.pool)
                .await?;
        Ok(rows
            .into_iter()
            .map(|r| Team {
                id: TeamId(r.id),
                abbreviation: r.abbreviation,
                name: r.name,
            })
            .collect())
    }

    /// Teams that appear (home or away, any status) in at least `min_games`
    /// games dated on or after `since`, ordered by abbreviation. Hides teams
    /// that only show up in a stray game (e.g. exhibition opponents).
    pub async fn teams_with_games_since(
        &self,
        since: NaiveDate,
        min_games: i64,
    ) -> Result<Vec<Team>> {
        let rows = sqlx::query!(
            "SELECT t.id, t.abbreviation, t.name
             FROM teams t
             WHERE (SELECT COUNT(*) FROM games g
                    WHERE g.game_date >= $1 AND (g.home_id = t.id OR g.away_id = t.id)) >= $2
             ORDER BY t.abbreviation, t.id",
            since,
            min_games
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Team {
                id: TeamId(r.id),
                abbreviation: r.abbreviation,
                name: r.name,
            })
            .collect())
    }

    /// All venues, ordered by id.
    pub async fn venues(&self) -> Result<Vec<Venue>> {
        let rows = sqlx::query!("SELECT id, name, city FROM venues ORDER BY id")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .into_iter()
            .map(|r| Venue {
                id: VenueId(r.id),
                name: r.name,
                city: r.city,
            })
            .collect())
    }

    /// One game by id, or `None` if unknown.
    pub async fn game(&self, id: GameId) -> Result<Option<Game>> {
        let row = sqlx::query!(
            "SELECT id, tip_at, home_id, away_id, venue_id, status FROM games WHERE id = $1",
            id.0
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| Game {
            id: GameId(r.id),
            tip_at: r.tip_at,
            home: TeamId(r.home_id),
            away: TeamId(r.away_id),
            venue: r.venue_id.map(VenueId),
            status: GameStatus::from_espn(&r.status),
        }))
    }

    /// Final score per `(game, team)`: the sum of box-score points. Only games
    /// whose final box was captured are included, so an in-progress game with
    /// partial lines never reports a misleading score.
    pub async fn team_scores(&self, games: &[GameId]) -> Result<HashMap<(GameId, TeamId), u32>> {
        let ids: Vec<i64> = games.iter().map(|g| g.0).collect();
        let rows = sqlx::query!(
            r#"SELECT b.game_id, b.team_id, COALESCE(SUM(b.pts), 0)::bigint AS "pts!"
               FROM box_score_lines b
               JOIN games g ON g.id = b.game_id
               WHERE b.game_id = ANY($1) AND g.final_box_at IS NOT NULL
               GROUP BY b.game_id, b.team_id"#,
            &ids
        )
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter()
            .map(|r| {
                let pts = u32::try_from(r.pts).map_err(|_| StoreError::OutOfRange {
                    field: "team points",
                    value: r.pts,
                })?;
                Ok(((GameId(r.game_id), TeamId(r.team_id)), pts))
            })
            .collect()
    }

    /// A team's finished games (final box captured) that tipped strictly before
    /// `before`, newest first, at most `limit`.
    pub async fn team_finals(
        &self,
        team: TeamId,
        before: DateTime<Utc>,
        limit: i64,
    ) -> Result<Vec<Game>> {
        let rows = sqlx::query!(
            "SELECT id, tip_at, home_id, away_id, venue_id, status
             FROM games
             WHERE (home_id = $1 OR away_id = $1)
               AND final_box_at IS NOT NULL AND tip_at < $2
             ORDER BY tip_at DESC, id DESC
             LIMIT $3",
            team.0,
            before,
            limit
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Game {
                id: GameId(r.id),
                tip_at: r.tip_at,
                home: TeamId(r.home_id),
                away: TeamId(r.away_id),
                venue: r.venue_id.map(VenueId),
                status: GameStatus::from_espn(&r.status),
            })
            .collect())
    }

    /// Finished games between `a` and `b` (either side home) dated on or after
    /// `since` that tipped strictly before `before`, oldest first.
    pub async fn series(
        &self,
        a: TeamId,
        b: TeamId,
        since: NaiveDate,
        before: DateTime<Utc>,
    ) -> Result<Vec<Game>> {
        let rows = sqlx::query!(
            "SELECT id, tip_at, home_id, away_id, venue_id, status
             FROM games
             WHERE ((home_id = $1 AND away_id = $2) OR (home_id = $2 AND away_id = $1))
               AND final_box_at IS NOT NULL AND game_date >= $3 AND tip_at < $4
             ORDER BY tip_at, id",
            a.0,
            b.0,
            since,
            before
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| Game {
                id: GameId(r.id),
                tip_at: r.tip_at,
                home: TeamId(r.home_id),
                away: TeamId(r.away_id),
                venue: r.venue_id.map(VenueId),
                status: GameStatus::from_espn(&r.status),
            })
            .collect())
    }

    /// When the most recent final box score was captured, if any.
    pub async fn latest_final_box_at(&self) -> Result<Option<DateTime<Utc>>> {
        Ok(sqlx::query_scalar!("SELECT MAX(final_box_at) FROM games")
            .fetch_one(&self.pool)
            .await?)
    }

    /// When the most recent injury snapshot was observed, if any.
    pub async fn latest_injury_observed_at(&self) -> Result<Option<DateTime<Utc>>> {
        Ok(
            sqlx::query_scalar!("SELECT MAX(observed_at) FROM injury_snapshots")
                .fetch_one(&self.pool)
                .await?,
        )
    }
}
