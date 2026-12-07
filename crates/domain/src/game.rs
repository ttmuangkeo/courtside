use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{GameId, PlayerId, TeamId, VenueId};
use crate::position::Position;

/// Game lifecycle status, mapped from ESPN `STATUS_*` constants.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameStatus {
    Scheduled,
    InProgress,
    Halftime,
    EndOfPeriod,
    Final,
    Postponed,
    Canceled,
    Delayed,
    /// Any ESPN status not named above, kept verbatim.
    Other(String),
}

impl GameStatus {
    /// Parse an ESPN status name (exact, uppercase).
    pub fn from_espn(s: &str) -> GameStatus {
        match s {
            "STATUS_SCHEDULED" => GameStatus::Scheduled,
            "STATUS_IN_PROGRESS" => GameStatus::InProgress,
            "STATUS_HALFTIME" => GameStatus::Halftime,
            "STATUS_END_PERIOD" => GameStatus::EndOfPeriod,
            "STATUS_FINAL" => GameStatus::Final,
            "STATUS_POSTPONED" => GameStatus::Postponed,
            "STATUS_CANCELED" => GameStatus::Canceled,
            "STATUS_DELAYED" => GameStatus::Delayed,
            other => GameStatus::Other(other.to_string()),
        }
    }

    /// Inverse of [`GameStatus::from_espn`].
    pub fn as_espn(&self) -> String {
        match self {
            GameStatus::Scheduled => "STATUS_SCHEDULED".to_string(),
            GameStatus::InProgress => "STATUS_IN_PROGRESS".to_string(),
            GameStatus::Halftime => "STATUS_HALFTIME".to_string(),
            GameStatus::EndOfPeriod => "STATUS_END_PERIOD".to_string(),
            GameStatus::Final => "STATUS_FINAL".to_string(),
            GameStatus::Postponed => "STATUS_POSTPONED".to_string(),
            GameStatus::Canceled => "STATUS_CANCELED".to_string(),
            GameStatus::Delayed => "STATUS_DELAYED".to_string(),
            GameStatus::Other(s) => s.clone(),
        }
    }

    /// True only for `Final`.
    pub fn is_final(&self) -> bool {
        matches!(self, GameStatus::Final)
    }

    /// True for games that will not be played (`Postponed` or `Canceled`).
    pub fn is_dead(&self) -> bool {
        matches!(self, GameStatus::Postponed | GameStatus::Canceled)
    }
}

/// An NBA team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: TeamId,
    pub abbreviation: String,
    pub name: String,
}

/// An arena.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Venue {
    pub id: VenueId,
    pub name: String,
    pub city: Option<String>,
}

/// A player and, when known, position and current team.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
    pub position: Option<Position>,
    pub team: Option<TeamId>,
}

/// A scheduled or played game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Game {
    pub id: GameId,
    pub tip_at: DateTime<Utc>,
    pub home: TeamId,
    pub away: TeamId,
    pub venue: Option<VenueId>,
    pub status: GameStatus,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halftime_and_unknown() {
        assert_eq!(
            GameStatus::from_espn("STATUS_HALFTIME"),
            GameStatus::Halftime
        );
        assert_eq!(
            GameStatus::from_espn("STATUS_WEIRD"),
            GameStatus::Other("STATUS_WEIRD".to_string())
        );
    }

    #[test]
    fn round_trips() {
        for s in [
            GameStatus::Scheduled,
            GameStatus::InProgress,
            GameStatus::Halftime,
            GameStatus::EndOfPeriod,
            GameStatus::Final,
            GameStatus::Postponed,
            GameStatus::Canceled,
            GameStatus::Delayed,
            GameStatus::Other("STATUS_WEIRD".to_string()),
        ] {
            assert_eq!(GameStatus::from_espn(&s.as_espn()), s);
        }
    }

    #[test]
    fn final_and_dead() {
        assert!(GameStatus::Final.is_final());
        assert!(!GameStatus::InProgress.is_final());
        assert!(GameStatus::Postponed.is_dead());
        assert!(GameStatus::Canceled.is_dead());
        assert!(!GameStatus::Delayed.is_dead());
        assert!(!GameStatus::Final.is_dead());
    }
}
