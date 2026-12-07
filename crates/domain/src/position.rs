use serde::{Deserialize, Serialize};

/// Coarse position bucket used for defense-vs-position and minute redistribution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PosGroup {
    G,
    F,
    C,
}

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

    /// Collapse to guard / forward / center (PG, SG, G -> G; SF, PF, F -> F; C -> C).
    pub fn group(&self) -> PosGroup {
        match self {
            Position::PG | Position::SG | Position::G => PosGroup::G,
            Position::SF | Position::PF | Position::F => PosGroup::F,
            Position::C => PosGroup::C,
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

    #[test]
    fn position_groups() {
        assert_eq!(Position::PG.group(), PosGroup::G);
        assert_eq!(Position::SG.group(), PosGroup::G);
        assert_eq!(Position::G.group(), PosGroup::G);
        assert_eq!(Position::SF.group(), PosGroup::F);
        assert_eq!(Position::PF.group(), PosGroup::F);
        assert_eq!(Position::F.group(), PosGroup::F);
        assert_eq!(Position::C.group(), PosGroup::C);
    }
}
