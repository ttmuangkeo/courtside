//! Backtesting harness (stub; implemented in Task 7).

use std::collections::HashSet;

use chrono::NaiveDate;
use courtside_domain::{Game, PlayerId};
use serde::Serialize;

use crate::history::History;
use crate::params::{Factor, ModelParams};

#[allow(unused_variables)]
pub fn hindsight_outs(h: &History, game: &Game, params: &ModelParams) -> HashSet<PlayerId> {
    // Stub: implemented in Task 7.
    HashSet::new()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FactorAblation {
    pub factor: Factor,
    pub mae_without: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BacktestReport {
    pub mode: String,
    pub games: u32,
    pub player_games: u32,
    pub mae_model: f64,
    pub mae_baseline: f64,
    pub bias_model: f64,
    pub ablation: Vec<FactorAblation>,
}

#[allow(unused_variables)]
pub fn backtest(
    h: &History,
    from: NaiveDate,
    to: NaiveDate,
    mode: &str,
    outs: &dyn Fn(&Game) -> HashSet<PlayerId>,
    params: &ModelParams,
) -> BacktestReport {
    // Stub: implemented in Task 7.
    BacktestReport {
        mode: mode.to_string(),
        games: 0,
        player_games: 0,
        mae_model: 0.0,
        mae_baseline: 0.0,
        bias_model: 0.0,
        ablation: Vec::new(),
    }
}
