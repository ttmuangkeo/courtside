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
    pub rotation_window: usize,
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

impl Default for ModelParams {
    fn default() -> Self {
        Self {
            half_life_games: 10.0,
            lookback_games: 40,
            min_games: 3,
            max_minutes: 40.0,
            rotation_window: 10,
            out_recent_window: 5,
            same_group_affinity: 2.0,
            usage_min_teammate_minutes: 15.0,
            usage_window: 82,
            k_usage: 10.0,
            dvp_window: 15,
            dvp_half_life: 8.0,
            k_dvp: 10.0,
            league_window_days: 30,
            pace_window: 20,
            pace_half_life: 10.0,
            k_pace: 5.0,
            k_h2h: 20.0,
            k_arena: 20.0,
            k_opp_starter: 50.0,
            verdict: VerdictParams::default(),
            absent_statuses: vec![InjuryStatus::Out, InjuryStatus::Doubtful],
            disabled: HashSet::new(),
        }
    }
}
