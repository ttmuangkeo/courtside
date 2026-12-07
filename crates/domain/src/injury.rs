use serde::{Deserialize, Serialize};

use crate::ids::{PlayerId, TeamId};

/// Injury designation as ESPN reports it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InjuryStatus {
    Out,
    Doubtful,
    Questionable,
    Probable,
    DayToDay,
    Suspended,
    Active,
    /// Any designation not named above, kept verbatim.
    Other(String),
}

impl InjuryStatus {
    /// Parse an ESPN injury status, case-insensitively.
    pub fn from_espn(s: &str) -> InjuryStatus {
        match s.to_ascii_lowercase().as_str() {
            "out" => InjuryStatus::Out,
            "doubtful" => InjuryStatus::Doubtful,
            "questionable" => InjuryStatus::Questionable,
            "probable" => InjuryStatus::Probable,
            "day-to-day" => InjuryStatus::DayToDay,
            "suspension" => InjuryStatus::Suspended,
            "active" => InjuryStatus::Active,
            _ => InjuryStatus::Other(s.to_string()),
        }
    }

    /// ESPN's canonical spelling; round-trips through [`InjuryStatus::from_espn`].
    pub fn as_str(&self) -> String {
        match self {
            InjuryStatus::Out => "Out".to_string(),
            InjuryStatus::Doubtful => "Doubtful".to_string(),
            InjuryStatus::Questionable => "Questionable".to_string(),
            InjuryStatus::Probable => "Probable".to_string(),
            InjuryStatus::DayToDay => "Day-To-Day".to_string(),
            InjuryStatus::Suspended => "Suspension".to_string(),
            InjuryStatus::Active => "Active".to_string(),
            InjuryStatus::Other(s) => s.clone(),
        }
    }
}

/// A player's current injury report entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InjuryReport {
    pub player: PlayerId,
    pub team: Option<TeamId>,
    pub status: InjuryStatus,
    pub comment: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_insensitive_parse() {
        assert_eq!(
            InjuryStatus::from_espn("Day-To-Day"),
            InjuryStatus::DayToDay
        );
        assert_eq!(InjuryStatus::from_espn("out"), InjuryStatus::Out);
        assert_eq!(
            InjuryStatus::from_espn("SUSPENSION"),
            InjuryStatus::Suspended
        );
        assert_eq!(
            InjuryStatus::from_espn("Weird Thing"),
            InjuryStatus::Other("Weird Thing".to_string())
        );
    }

    #[test]
    fn as_str_round_trips() {
        for s in [
            InjuryStatus::Out,
            InjuryStatus::Doubtful,
            InjuryStatus::Questionable,
            InjuryStatus::Probable,
            InjuryStatus::DayToDay,
            InjuryStatus::Suspended,
            InjuryStatus::Active,
            InjuryStatus::Other("Weird Thing".to_string()),
        ] {
            assert_eq!(InjuryStatus::from_espn(&s.as_str()), s);
        }
    }
}
