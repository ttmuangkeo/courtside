//! Read-side queries feeding the projection engine: finished-game history and
//! point-in-time injury statuses.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryStatus, Player, PlayerId, Position, StatLine,
    TeamId, VenueId,
};

use crate::{Result, Store, StoreError};

/// Everything the projection engine needs to build its history index.
#[derive(Debug, Clone, Default)]
pub struct HistoryRows {
    /// Finished games (final box score captured), ordered by tip time.
    pub games: Vec<Game>,
    /// Every box score line of those games, DNP lines included.
    pub lines: Vec<BoxScoreLine>,
    /// All known players.
    pub players: Vec<Player>,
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
    /// Games with `game_date >= since` whose final box score was captured, all
    /// of their box score lines, and all players.
    pub async fn history_rows(&self, since: NaiveDate) -> Result<HistoryRows> {
        // Filter on `final_box_at IS NOT NULL`, not on `status`: a game can be
        // marked final before its complete box is stored, and in-progress games
        // carry partial lines that would corrupt rolling averages.
        let games = sqlx::query!(
            "SELECT id, tip_at, home_id, away_id, venue_id, status
             FROM games
             WHERE game_date >= $1 AND final_box_at IS NOT NULL
             ORDER BY tip_at, id",
            since
        )
        .fetch_all(&self.pool)
        .await?
        .into_iter()
        .map(|r| Game {
            id: GameId(r.id),
            tip_at: r.tip_at,
            home: TeamId(r.home_id),
            away: TeamId(r.away_id),
            venue: r.venue_id.map(VenueId),
            status: GameStatus::from_espn(&r.status),
        })
        .collect();

        let rows = sqlx::query!(
            "SELECT l.game_id, l.player_id, l.team_id, l.started, l.dnp, l.minutes, l.pts,
                    l.fgm, l.fga, l.tpm, l.tpa, l.ftm, l.fta, l.oreb, l.dreb, l.reb, l.ast,
                    l.stl, l.blk, l.tov, l.pf, l.plus_minus
             FROM box_score_lines l
             JOIN games g ON g.id = l.game_id
             WHERE g.game_date >= $1 AND g.final_box_at IS NOT NULL
             ORDER BY l.game_id, l.player_id",
            since
        )
        .fetch_all(&self.pool)
        .await?;
        let mut lines = Vec::with_capacity(rows.len());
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
            lines.push(BoxScoreLine {
                game: GameId(r.game_id),
                player: PlayerId(r.player_id),
                team: TeamId(r.team_id),
                started: r.started,
                dnp: r.dnp,
                stats,
            });
        }

        let players = sqlx::query!("SELECT id, name, position, team_id FROM players ORDER BY id")
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(|r| Player {
                id: PlayerId(r.id),
                name: r.name,
                position: r.position.as_deref().and_then(Position::from_espn),
                team: r.team_id.map(TeamId),
            })
            .collect();

        Ok(HistoryRows {
            games,
            lines,
            players,
        })
    }

    /// Each player's injury status as of `at`: the latest snapshot with
    /// `observed_at <= at`. Players with no snapshot by then are absent.
    pub async fn injury_statuses_as_of(
        &self,
        at: DateTime<Utc>,
    ) -> Result<HashMap<PlayerId, InjuryStatus>> {
        // DISTINCT ON picks the newest row per player; served by index
        // `injury_snapshots_player_idx (player_id, observed_at DESC)`.
        let rows = sqlx::query!(
            "SELECT DISTINCT ON (player_id) player_id, status
             FROM injury_snapshots
             WHERE observed_at <= $1
             ORDER BY player_id, observed_at DESC, id DESC",
            at
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (PlayerId(r.player_id), InjuryStatus::from_espn(&r.status)))
            .collect())
    }
}
