//! Row mapping shared by the read queries: games and box-score stat columns.

use chrono::{DateTime, Utc};
use courtside_domain::{Game, GameId, GameStatus, StatLine, TeamId, VenueId};

use crate::{Result, StoreError};

/// A [`Game`] from the columns of a `games` row.
pub(crate) fn game_from_row(
    id: i64,
    tip_at: DateTime<Utc>,
    home_id: i64,
    away_id: i64,
    venue_id: Option<i64>,
    status: &str,
) -> Game {
    Game {
        id: GameId(id),
        tip_at,
        home: TeamId(home_id),
        away: TeamId(away_id),
        venue: venue_id.map(VenueId),
        status: GameStatus::from_espn(status),
    }
}

/// The nullable stat columns of a `box_score_lines` row.
pub(crate) struct StatCols {
    pub minutes: Option<i16>,
    pub pts: Option<i16>,
    pub fgm: Option<i16>,
    pub fga: Option<i16>,
    pub tpm: Option<i16>,
    pub tpa: Option<i16>,
    pub ftm: Option<i16>,
    pub fta: Option<i16>,
    pub oreb: Option<i16>,
    pub dreb: Option<i16>,
    pub reb: Option<i16>,
    pub ast: Option<i16>,
    pub stl: Option<i16>,
    pub blk: Option<i16>,
    pub tov: Option<i16>,
    pub pf: Option<i16>,
    pub plus_minus: Option<i16>,
}

/// [`StatCols`] from a query row that selected every stat column by name.
macro_rules! stat_cols {
    ($r:expr) => {{
        let r = &$r;
        $crate::rows::StatCols {
            minutes: r.minutes,
            pts: r.pts,
            fgm: r.fgm,
            fga: r.fga,
            tpm: r.tpm,
            tpa: r.tpa,
            ftm: r.ftm,
            fta: r.fta,
            oreb: r.oreb,
            dreb: r.dreb,
            reb: r.reb,
            ast: r.ast,
            stl: r.stl,
            blk: r.blk,
            tov: r.tov,
            pf: r.pf,
            plus_minus: r.plus_minus,
        }
    }};
}
pub(crate) use stat_cols;

/// The stats of a box-score line; `None` for a DNP line. A DNP line has every
/// stat column NULL, so `minutes` is the sentinel; any other NULL on a line
/// with minutes is a corrupt row.
pub(crate) fn stat_line(c: StatCols) -> Result<Option<StatLine>> {
    if c.minutes.is_none() {
        return Ok(None);
    }
    Ok(Some(StatLine {
        minutes: unsmall("minutes", c.minutes)?,
        pts: unsmall("pts", c.pts)?,
        fgm: unsmall("fgm", c.fgm)?,
        fga: unsmall("fga", c.fga)?,
        tpm: unsmall("tpm", c.tpm)?,
        tpa: unsmall("tpa", c.tpa)?,
        ftm: unsmall("ftm", c.ftm)?,
        fta: unsmall("fta", c.fta)?,
        oreb: unsmall("oreb", c.oreb)?,
        dreb: unsmall("dreb", c.dreb)?,
        reb: unsmall("reb", c.reb)?,
        ast: unsmall("ast", c.ast)?,
        stl: unsmall("stl", c.stl)?,
        blk: unsmall("blk", c.blk)?,
        tov: unsmall("tov", c.tov)?,
        pf: unsmall("pf", c.pf)?,
        plus_minus: c.plus_minus.ok_or(StoreError::NullStat {
            field: "plus_minus",
        })?,
    }))
}

/// Checked `smallint` -> `u16` conversion for a stat column that must be set.
fn unsmall(field: &'static str, v: Option<i16>) -> Result<u16> {
    let v = v.ok_or(StoreError::NullStat { field })?;
    u16::try_from(v).map_err(|_| StoreError::OutOfRange {
        field,
        value: i64::from(v),
    })
}
