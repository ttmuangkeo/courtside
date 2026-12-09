//! Tunable model parameters and the factor identifiers used for ablation.

use std::collections::HashSet;

use courtside_domain::InjuryStatus;
use serde::Serialize;

use crate::verdict::VerdictParams;

/// The adjustment factors layered on top of the baseline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Factor {
    Minutes,
    Usage,
    Dvp,
    OppStarterOut,
    Pace,
    HeadToHead,
    Arena,
}

impl Factor {
    /// Every factor, in declaration order (ablation iterates this).
    pub const ALL: [Factor; 7] = [
        Factor::Minutes,
        Factor::Usage,
        Factor::Dvp,
        Factor::OppStarterOut,
        Factor::Pace,
        Factor::HeadToHead,
        Factor::Arena,
    ];
}

/// All model knobs. See the Phase 2 plan for what each one means.
#[derive(Debug, Clone)]
pub struct ModelParams {
    pub half_life_games: f64,
    pub lookback_games: usize,
    pub min_games: usize,
    pub max_minutes: f64,
    /// Minutes in a regulation game for one team (5 × 48); OUT players free at most what the
    /// available players' baselines leave of it (see `expected_minutes`).
    pub team_minutes: f64,
    pub rotation_window: usize,
    /// Team games older than this many days before `as_of` don't count toward the rotation
    /// (see [`crate::History::rotation`]).
    pub rotation_max_age_days: i64,
    pub out_recent_window: usize,
    pub same_group_affinity: f64,
    pub usage_min_teammate_minutes: f64,
    pub usage_window: usize,
    pub k_usage: f64,
    pub dvp_window: usize,
    pub dvp_half_life: f64,
    pub k_dvp: f64,
    pub league_window_days: i64,
    pub pace_window: usize,
    pub pace_half_life: f64,
    pub k_pace: f64,
    pub k_h2h: f64,
    pub k_arena: f64,
    pub k_opp_starter: f64,
    /// Start/sit thresholds.
    pub verdict: VerdictParams,
    /// Injury statuses treated as not playing (as-of mode).
    pub absent_statuses: Vec<InjuryStatus>,
    /// Factors switched off (for ablation).
    pub disabled: HashSet<Factor>,
}

/// The `k_*` and half-life values were tuned on the 2024-25 regular season (hindsight OUTs)
/// and reported once on the 2025-26 holdout; see `docs/backtests/2026-12-phase2.md`.
impl Default for ModelParams {
    fn default() -> Self {
        Self {
            half_life_games: 7.0,
            lookback_games: 40,
            min_games: 3,
            max_minutes: 40.0,
            team_minutes: 240.0,
            rotation_window: 10,
            rotation_max_age_days: 30,
            out_recent_window: 5,
            same_group_affinity: 2.0,
            usage_min_teammate_minutes: 15.0,
            usage_window: 82,
            k_usage: 200.0,
            dvp_window: 15,
            dvp_half_life: 8.0,
            k_dvp: 30.0,
            league_window_days: 30,
            pace_window: 20,
            pace_half_life: 10.0,
            k_pace: 1.0,
            k_h2h: 40.0,
            k_arena: 100.0,
            k_opp_starter: 200.0,
            verdict: VerdictParams::default(),
            absent_statuses: vec![InjuryStatus::Out, InjuryStatus::Doubtful],
            disabled: HashSet::new(),
        }
    }
}

impl ModelParams {
    /// The knobs `set` accepts: the shrinkage constants and half-lives, the only values the
    /// Phase 2 plan allows tuning on real data.
    pub const TUNABLE: [&'static str; 9] = [
        "half_life_games",
        "dvp_half_life",
        "pace_half_life",
        "k_usage",
        "k_dvp",
        "k_pace",
        "k_h2h",
        "k_arena",
        "k_opp_starter",
    ];

    /// Override one tunable knob (see [`ModelParams::TUNABLE`]). The value must be finite and
    /// positive: a half-life or shrinkage constant of 0 or less has no meaning.
    pub fn set(&mut self, key: &str, value: f64) -> Result<(), String> {
        if !(value.is_finite() && value > 0.0) {
            return Err(format!("{key}={value}: must be a positive number"));
        }
        let slot = match key {
            "half_life_games" => &mut self.half_life_games,
            "dvp_half_life" => &mut self.dvp_half_life,
            "pace_half_life" => &mut self.pace_half_life,
            "k_usage" => &mut self.k_usage,
            "k_dvp" => &mut self.k_dvp,
            "k_pace" => &mut self.k_pace,
            "k_h2h" => &mut self.k_h2h,
            "k_arena" => &mut self.k_arena,
            "k_opp_starter" => &mut self.k_opp_starter,
            _ => {
                return Err(format!(
                    "{key}: not tunable (one of {})",
                    Self::TUNABLE.join(", ")
                ));
            }
        };
        *slot = value;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_accepts_only_tunable_positive_values() {
        let mut p = ModelParams::default();
        for key in ModelParams::TUNABLE {
            p.set(key, 7.5).unwrap();
        }
        assert_eq!(
            (p.half_life_games, p.dvp_half_life, p.pace_half_life),
            (7.5, 7.5, 7.5)
        );
        assert_eq!(
            (
                p.k_usage,
                p.k_dvp,
                p.k_pace,
                p.k_h2h,
                p.k_arena,
                p.k_opp_starter
            ),
            (7.5, 7.5, 7.5, 7.5, 7.5, 7.5)
        );
        assert!(p.set("max_minutes", 48.0).is_err());
        assert!(p.set("k_dvp", 0.0).is_err());
        assert!(p.set("k_dvp", f64::NAN).is_err());
        assert_eq!(p.k_dvp, 7.5);
    }
}
