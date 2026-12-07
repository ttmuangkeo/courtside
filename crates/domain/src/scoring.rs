use serde::{Deserialize, Serialize};

use crate::boxscore::StatLine;

/// Per-stat fantasy point weights for an ESPN points league.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoringSettings {
    pub pts: f64,
    pub fgm: f64,
    pub fga: f64,
    pub ftm: f64,
    pub fta: f64,
    pub tpm: f64,
    pub reb: f64,
    pub ast: f64,
    pub stl: f64,
    pub blk: f64,
    pub tov: f64,
}

impl ScoringSettings {
    /// ESPN's default points-league weights.
    pub fn espn_standard() -> Self {
        Self {
            pts: 1.0,
            fgm: 2.0,
            fga: -1.0,
            ftm: 1.0,
            fta: -1.0,
            tpm: 1.0,
            reb: 1.0,
            ast: 2.0,
            stl: 4.0,
            blk: 4.0,
            tov: -2.0,
        }
    }

    /// Fantasy points for a stat line (minutes, tpa, oreb, dreb, pf, +/- are unscored).
    pub fn fantasy_points(&self, s: &StatLine) -> f64 {
        f64::from(s.pts) * self.pts
            + f64::from(s.fgm) * self.fgm
            + f64::from(s.fga) * self.fga
            + f64::from(s.ftm) * self.ftm
            + f64::from(s.fta) * self.fta
            + f64::from(s.tpm) * self.tpm
            + f64::from(s.reb) * self.reb
            + f64::from(s.ast) * self.ast
            + f64::from(s.stl) * self.stl
            + f64::from(s.blk) * self.blk
            + f64::from(s.tov) * self.tov
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn espn_standard_scoring() {
        let s = StatLine {
            minutes: 34,
            pts: 25,
            fgm: 9,
            fga: 18,
            tpm: 3,
            tpa: 7,
            ftm: 4,
            fta: 5,
            oreb: 1,
            dreb: 6,
            reb: 7,
            ast: 6,
            stl: 2,
            blk: 1,
            tov: 3,
            pf: 2,
            plus_minus: 5,
        };
        assert_eq!(ScoringSettings::espn_standard().fantasy_points(&s), 52.0);
    }

    #[test]
    fn espn_standard_weights() {
        let w = ScoringSettings::espn_standard();
        assert_eq!(
            (
                w.pts, w.fgm, w.fga, w.ftm, w.fta, w.tpm, w.reb, w.ast, w.stl, w.blk, w.tov
            ),
            (1.0, 2.0, -1.0, 1.0, -1.0, 1.0, 1.0, 2.0, 4.0, 4.0, -2.0)
        );
    }
}
