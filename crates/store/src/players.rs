//! Read-only queries for players: profile, game log, injury history and the
//! derived "current team" / roster.
//!
//! Nothing ingests ESPN rosters, so `players.team_id` is only whatever team was
//! last written (and `upsert_players` never clears it). It is therefore not
//! trusted as the current team; see [`Store::roster`] for the rule used instead.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryStatus, Player, PlayerId, Position, StatLine,
    TeamId, VenueId,
};

use crate::{Result, Store, StoreError};

/// One injury snapshot: a player's status and comment as first observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjuryRow {
    pub status: InjuryStatus,
    pub comment: Option<String>,
    pub observed_at: DateTime<Utc>,
}

/// Checked `smallint` -> `u16` conversion for a stat column that must be set.
fn unsmall(field: &'static str, v: Option<i16>) -> Result<u16> {
    let v = v.ok_or(StoreError::NullStat { field })?;
    u16::try_from(v).map_err(|_| StoreError::OutOfRange {
        field,
        value: i64::from(v),
    })
}

impl Store {
    /// One player by id, or `None` if unknown. `team` is the raw
    /// `players.team_id`, which is not the current team; use
    /// [`Store::current_team`] for that.
    pub async fn player(&self, id: PlayerId) -> Result<Option<Player>> {
        let row = sqlx::query!(
            "SELECT id, name, position, team_id FROM players WHERE id = $1",
            id.0
        )
        .fetch_optional(&self.pool)
        .await?;
        Ok(row.map(|r| Player {
            id: PlayerId(r.id),
            name: r.name,
            position: r.position.as_deref().and_then(Position::from_espn),
            team: r.team_id.map(TeamId),
        }))
    }

    /// A player's box score lines (DNP lines included, `stats: None`) in final
    /// games (`final_box_at IS NOT NULL`) dated on or after `since`, newest
    /// first, each paired with its game.
    pub async fn player_lines(
        &self,
        id: PlayerId,
        since: NaiveDate,
    ) -> Result<Vec<(Game, BoxScoreLine)>> {
        let rows = sqlx::query!(
            "SELECT g.id AS game_id, g.tip_at, g.home_id, g.away_id, g.venue_id, g.status,
                    l.team_id, l.started, l.dnp, l.minutes, l.pts, l.fgm, l.fga, l.tpm, l.tpa,
                    l.ftm, l.fta, l.oreb, l.dreb, l.reb, l.ast, l.stl, l.blk, l.tov, l.pf,
                    l.plus_minus
             FROM box_score_lines l
             JOIN games g ON g.id = l.game_id
             WHERE l.player_id = $1 AND g.game_date >= $2 AND g.final_box_at IS NOT NULL
             ORDER BY g.tip_at DESC, g.id DESC",
            id.0,
            since
        )
        .fetch_all(&self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            // A DNP line has every stat column NULL; `minutes` is the sentinel.
            let stats = match r.minutes {
                None => None,
                Some(_) => Some(StatLine {
                    minutes: unsmall("minutes", r.minutes)?,
                    pts: unsmall("pts", r.pts)?,
                    fgm: unsmall("fgm", r.fgm)?,
                    fga: unsmall("fga", r.fga)?,
                    tpm: unsmall("tpm", r.tpm)?,
                    tpa: unsmall("tpa", r.tpa)?,
                    ftm: unsmall("ftm", r.ftm)?,
                    fta: unsmall("fta", r.fta)?,
                    oreb: unsmall("oreb", r.oreb)?,
                    dreb: unsmall("dreb", r.dreb)?,
                    reb: unsmall("reb", r.reb)?,
                    ast: unsmall("ast", r.ast)?,
                    stl: unsmall("stl", r.stl)?,
                    blk: unsmall("blk", r.blk)?,
                    tov: unsmall("tov", r.tov)?,
                    pf: unsmall("pf", r.pf)?,
                    plus_minus: r.plus_minus.ok_or(StoreError::NullStat {
                        field: "plus_minus",
                    })?,
                }),
            };
            let game = Game {
                id: GameId(r.game_id),
                tip_at: r.tip_at,
                home: TeamId(r.home_id),
                away: TeamId(r.away_id),
                venue: r.venue_id.map(VenueId),
                status: GameStatus::from_espn(&r.status),
            };
            let line = BoxScoreLine {
                game: game.id,
                player: id,
                team: TeamId(r.team_id),
                started: r.started,
                dnp: r.dnp,
                stats,
            };
            out.push((game, line));
        }
        Ok(out)
    }

    /// A player's injury snapshots, newest first.
    pub async fn injury_history(&self, id: PlayerId) -> Result<Vec<InjuryRow>> {
        let rows = sqlx::query!(
            "SELECT status, comment, observed_at
             FROM injury_snapshots
             WHERE player_id = $1
             ORDER BY observed_at DESC, id DESC",
            id.0
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| InjuryRow {
                status: InjuryStatus::from_espn(&r.status),
                comment: r.comment,
                observed_at: r.observed_at,
            })
            .collect())
    }

    /// Each player's injury snapshot as of `at`: the latest with
    /// `observed_at <= at`. Players with no snapshot by then are absent.
    pub async fn injury_rows_as_of(
        &self,
        at: DateTime<Utc>,
    ) -> Result<HashMap<PlayerId, InjuryRow>> {
        // Same DISTINCT ON as `injury_statuses_as_of`, keeping comment and time.
        let rows = sqlx::query!(
            "SELECT DISTINCT ON (player_id) player_id, status, comment, observed_at
             FROM injury_snapshots
             WHERE observed_at <= $1
             ORDER BY player_id, observed_at DESC, id DESC",
            at
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    PlayerId(r.player_id),
                    InjuryRow {
                        status: InjuryStatus::from_espn(&r.status),
                        comment: r.comment,
                        observed_at: r.observed_at,
                    },
                )
            })
            .collect())
    }

    /// Players on `team`, ordered by name (then id), for the season starting at
    /// `since`. A player is on `team` if
    ///
    /// * (a) their most recent box score line (by game `tip_at`) among games
    ///   dated on or after `since` is for `team`; or
    /// * (b) they have no such line, `players.team_id = team`, and an injury
    ///   snapshot observed at or after midnight America/New_York on `since`
    ///   exists (an injured player who has not played yet this season).
    ///
    /// The midnight-ET comparison is done in SQL (`AT TIME ZONE`).
    pub async fn roster(&self, team: TeamId, since: NaiveDate) -> Result<Vec<Player>> {
        Ok(self
            .current_rosters(since, Some(team), None)
            .await?
            .into_iter()
            .map(|(p, _)| p)
            .collect())
    }

    /// The team `id` is currently on, by the same rule as [`Store::roster`], or
    /// `None` if they are on no team by it (or unknown).
    pub async fn current_team(&self, id: PlayerId, since: NaiveDate) -> Result<Option<TeamId>> {
        Ok(self
            .current_rosters(since, None, Some(id))
            .await?
            .into_iter()
            .next()
            .map(|(_, team)| team))
    }

    /// The single definition of the roster rule: players with their current
    /// team, optionally filtered to one team and/or one player.
    async fn current_rosters(
        &self,
        since: NaiveDate,
        team: Option<TeamId>,
        player: Option<PlayerId>,
    ) -> Result<Vec<(Player, TeamId)>> {
        let rows = sqlx::query!(
            r#"WITH latest_line AS (
                   SELECT DISTINCT ON (l.player_id) l.player_id, l.team_id
                   FROM box_score_lines l
                   JOIN games g ON g.id = l.game_id
                   WHERE g.game_date >= $1
                   ORDER BY l.player_id, g.tip_at DESC, g.id DESC
               ), current AS (
                   SELECT player_id, team_id FROM latest_line
                   UNION ALL
                   SELECT p.id, p.team_id
                   FROM players p
                   WHERE p.team_id IS NOT NULL
                     AND NOT EXISTS (SELECT 1 FROM latest_line ll WHERE ll.player_id = p.id)
                     AND EXISTS (SELECT 1 FROM injury_snapshots s
                                 WHERE s.player_id = p.id
                                   AND s.observed_at >= ($1::date)::timestamp
                                                        AT TIME ZONE 'America/New_York')
               )
               SELECT p.id, p.name, p.position, c.team_id AS "team_id!"
               FROM current c
               JOIN players p ON p.id = c.player_id
               WHERE ($2::bigint IS NULL OR c.team_id = $2)
                 AND ($3::bigint IS NULL OR p.id = $3)
               ORDER BY p.name, p.id"#,
            since,
            team.map(|t| t.0),
            player.map(|p| p.0)
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    Player {
                        id: PlayerId(r.id),
                        name: r.name,
                        position: r.position.as_deref().and_then(Position::from_espn),
                        team: Some(TeamId(r.team_id)),
                    },
                    TeamId(r.team_id),
                )
            })
            .collect())
    }
}
