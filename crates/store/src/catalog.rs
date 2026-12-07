//! Catalog tables: teams, venues, players, games.
//!
//! Multi-row upserts bind parallel column arrays and expand them with
//! `UNNEST`, so each call is a single round trip. Postgres rejects an
//! `ON CONFLICT DO UPDATE` that touches the same key twice in one statement, so
//! every input slice is de-duplicated by key in Rust first (last one wins).

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    Game, GameId, GameStatus, Player, PlayerId, Team, TeamId, Venue, VenueId, nba_game_date,
};

use crate::{Result, Store};

/// Keep one item per key (the last occurrence wins), returned sorted by key.
/// A deterministic row order matters: concurrent upserts that touch overlapping
/// keys in different orders can deadlock (Postgres locks rows in statement order).
pub(crate) fn dedupe_last<T, K: Ord>(items: &[T], key: impl Fn(&T) -> K) -> Vec<&T> {
    let mut by_key: BTreeMap<K, &T> = BTreeMap::new();
    for item in items {
        by_key.insert(key(item), item);
    }
    by_key.into_values().collect()
}

/// Dedupe players by id, sorted by id. Later occurrences win for `name`, but a
/// `None` position/team never replaces an earlier `Some` (the same rule the
/// SQL upsert applies against existing rows).
fn merge_players(players: &[Player]) -> Vec<Player> {
    let mut by_id: BTreeMap<PlayerId, Player> = BTreeMap::new();
    for p in players {
        by_id
            .entry(p.id)
            .and_modify(|cur| {
                cur.name = p.name.clone();
                cur.position = p.position.or(cur.position);
                cur.team = p.team.or(cur.team);
            })
            .or_insert_with(|| p.clone());
    }
    by_id.into_values().collect()
}

/// Dedupe venues by id (sorted); a `None` city never replaces an earlier `Some`.
fn merge_venues(venues: &[Venue]) -> Vec<Venue> {
    let mut by_id: BTreeMap<VenueId, Venue> = BTreeMap::new();
    for v in venues {
        by_id
            .entry(v.id)
            .and_modify(|cur| {
                cur.name = v.name.clone();
                cur.city = v.city.clone().or(cur.city.take());
            })
            .or_insert_with(|| v.clone());
    }
    by_id.into_values().collect()
}

/// Dedupe games by id (sorted); a `None` venue never replaces an earlier `Some`.
fn merge_games(games: &[Game]) -> Vec<Game> {
    let mut by_id: BTreeMap<GameId, Game> = BTreeMap::new();
    for g in games {
        by_id
            .entry(g.id)
            .and_modify(|cur| {
                let venue = g.venue.or(cur.venue);
                *cur = g.clone();
                cur.venue = venue;
            })
            .or_insert_with(|| g.clone());
    }
    by_id.into_values().collect()
}

impl Store {
    /// Insert or update teams by id.
    pub async fn upsert_teams(&self, teams: &[Team]) -> Result<()> {
        let teams = dedupe_last(teams, |t| t.id);
        let ids: Vec<i64> = teams.iter().map(|t| t.id.0).collect();
        let abbrs: Vec<String> = teams.iter().map(|t| t.abbreviation.clone()).collect();
        let names: Vec<String> = teams.iter().map(|t| t.name.clone()).collect();
        sqlx::query!(
            "INSERT INTO teams (id, abbreviation, name)
             SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::text[])
             ON CONFLICT (id) DO UPDATE
             SET abbreviation = EXCLUDED.abbreviation, name = EXCLUDED.name",
            &ids,
            &abbrs,
            &names
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Insert or update venues by id.
    pub async fn upsert_venues(&self, venues: &[Venue]) -> Result<()> {
        let venues = merge_venues(venues);
        let ids: Vec<i64> = venues.iter().map(|v| v.id.0).collect();
        let names: Vec<String> = venues.iter().map(|v| v.name.clone()).collect();
        let cities: Vec<Option<String>> = venues.iter().map(|v| v.city.clone()).collect();
        sqlx::query!(
            "INSERT INTO venues (id, name, city)
             SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::text[])
             ON CONFLICT (id) DO UPDATE
             SET name = EXCLUDED.name, city = COALESCE(EXCLUDED.city, venues.city)",
            &ids,
            &names,
            &cities as &[Option<String>]
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Insert or update players by id. A missing (`None`) position or team never
    /// overwrites a value we already know.
    pub async fn upsert_players(&self, players: &[Player]) -> Result<()> {
        let players = merge_players(players);
        let ids: Vec<i64> = players.iter().map(|p| p.id.0).collect();
        let names: Vec<String> = players.iter().map(|p| p.name.clone()).collect();
        let positions: Vec<Option<String>> = players
            .iter()
            .map(|p| p.position.map(|pos| pos.as_str().to_string()))
            .collect();
        let teams: Vec<Option<i64>> = players.iter().map(|p| p.team.map(|t| t.0)).collect();
        sqlx::query!(
            "INSERT INTO players (id, name, position, team_id)
             SELECT * FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::bigint[])
             ON CONFLICT (id) DO UPDATE
             SET name = EXCLUDED.name,
                 position = COALESCE(EXCLUDED.position, players.position),
                 team_id = COALESCE(EXCLUDED.team_id, players.team_id)",
            &ids,
            &names,
            &positions as &[Option<String>],
            &teams as &[Option<i64>]
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Insert or update games by id; computes the stored ET `game_date` from `tip_at`.
    pub async fn upsert_games(&self, games: &[Game]) -> Result<()> {
        let games = merge_games(games);
        let ids: Vec<i64> = games.iter().map(|g| g.id.0).collect();
        let tips: Vec<_> = games.iter().map(|g| g.tip_at).collect();
        let dates: Vec<NaiveDate> = games.iter().map(|g| nba_game_date(g.tip_at)).collect();
        let homes: Vec<i64> = games.iter().map(|g| g.home.0).collect();
        let aways: Vec<i64> = games.iter().map(|g| g.away.0).collect();
        let venues: Vec<Option<i64>> = games.iter().map(|g| g.venue.map(|v| v.0)).collect();
        let statuses: Vec<String> = games.iter().map(|g| g.status.as_espn()).collect();
        sqlx::query!(
            "INSERT INTO games (id, tip_at, game_date, home_id, away_id, venue_id, status)
             SELECT * FROM UNNEST(
                 $1::bigint[], $2::timestamptz[], $3::date[], $4::bigint[],
                 $5::bigint[], $6::bigint[], $7::text[])
             ON CONFLICT (id) DO UPDATE
             SET tip_at = EXCLUDED.tip_at,
                 game_date = EXCLUDED.game_date,
                 home_id = EXCLUDED.home_id,
                 away_id = EXCLUDED.away_id,
                 venue_id = COALESCE(EXCLUDED.venue_id, games.venue_id),
                 status = EXCLUDED.status",
            &ids,
            &tips,
            &dates,
            &homes,
            &aways,
            &venues as &[Option<i64>],
            &statuses
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Update only a game's status. A no-op if the game row does not exist yet
    /// (e.g. a summary ingested before the scoreboard that introduces the game).
    pub async fn set_game_status(&self, game: GameId, status: &GameStatus) -> Result<()> {
        sqlx::query!(
            "UPDATE games SET status = $2 WHERE id = $1",
            game.0,
            status.as_espn()
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Record that the game's final box score was captured at `at`. Keeps the
    /// first value; a no-op if the game row does not exist.
    pub async fn mark_final_box(&self, game: GameId, at: DateTime<Utc>) -> Result<()> {
        sqlx::query!(
            "UPDATE games SET final_box_at = $2 WHERE id = $1 AND final_box_at IS NULL",
            game.0,
            at
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether the final box score has been captured (false if no such game).
    pub async fn has_final_box(&self, game: GameId) -> Result<bool> {
        let captured = sqlx::query_scalar!(
            r#"SELECT final_box_at IS NOT NULL AS "captured!" FROM games WHERE id = $1"#,
            game.0
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(captured.unwrap_or(false))
    }

    /// Games whose Eastern-time NBA date is `date`, ordered by tip time.
    pub async fn games_on(&self, date: NaiveDate) -> Result<Vec<Game>> {
        let rows = sqlx::query!(
            "SELECT id, tip_at, home_id, away_id, venue_id, status
             FROM games WHERE game_date = $1 ORDER BY tip_at, id",
            date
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
}
