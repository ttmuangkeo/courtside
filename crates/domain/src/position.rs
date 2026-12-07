use serde::{Deserialize, Serialize};

/// Player position as ESPN reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Position {
    PG,
    SG,
    SF,
    PF,
    C,
    G,
    F,
}

impl Position {
    /// Parse an ESPN position abbreviation; unknown values yield `None`.
    pub fn from_espn(s: &str) -> Option<Position> {
        match s {
            "PG" => Some(Position::PG),
            "SG" => Some(Position::SG),
            "SF" => Some(Position::SF),
            "PF" => Some(Position::PF),
            "C" => Some(Position::C),
            "G" => Some(Position::G),
            "F" => Some(Position::F),
            _ => None,
        }
    }

    /// ESPN abbreviation for this position.
    pub fn as_str(&self) -> &'static str {
        match self {
            Position::PG => "PG",
            Position::SG => "SG",
            Position::SF => "SF",
            Position::PF => "PF",
            Position::C => "C",
            Position::G => "G",
            Position::F => "F",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_espn_known_and_unknown() {
        assert_eq!(Position::from_espn("PG"), Some(Position::PG));
        assert_eq!(Position::from_espn("XX"), None);
    }

    #[test]
    fn as_str_round_trips() {
        for p in [
            Position::PG,
            Position::SG,
            Position::SF,
            Position::PF,
            Position::C,
            Position::G,
            Position::F,
        ] {
            assert_eq!(Position::from_espn(p.as_str()), Some(p));
        }
    }
}
