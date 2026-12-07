use serde::{Deserialize, Serialize};

use crate::ids::{GameId, PlayerId, TeamId};

/// One player's counting stats for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatLine {
    pub minutes: u16,
    pub pts: u16,
    pub fgm: u16,
    pub fga: u16,
    pub tpm: u16,
    pub tpa: u16,
    pub ftm: u16,
    pub fta: u16,
    pub oreb: u16,
    pub dreb: u16,
    pub reb: u16,
    pub ast: u16,
    pub stl: u16,
    pub blk: u16,
    pub tov: u16,
    pub pf: u16,
    pub plus_minus: i16,
}

/// A player's box-score row: stats, or a DNP reason when they did not play.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoxScoreLine {
    pub game: GameId,
    pub player: PlayerId,
    pub team: TeamId,
    pub started: bool,
    pub dnp: Option<String>,
    pub stats: Option<StatLine>,
}
