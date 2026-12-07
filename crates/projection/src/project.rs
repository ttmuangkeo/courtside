//! Game projection entry point (stub; implemented in Task 6).

use std::collections::HashSet;

use courtside_domain::{Game, GameId, PlayerId, TeamId};
use serde::Serialize;

use crate::factors::{Adjustment, OppStarterModel};
use crate::history::History;
use crate::params::ModelParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Projection {
    pub game: GameId,
    pub player: PlayerId,
    pub team: TeamId,
    pub baseline_fp: f64,
    pub projected_fp: f64,
    pub delta: f64,
    pub confidence: Confidence,
    pub adjustments: Vec<Adjustment>,
}

#[allow(unused_variables)]
pub fn project_game(
    h: &History,
    game: &Game,
    outs: &HashSet<PlayerId>,
    opp: &OppStarterModel,
    params: &ModelParams,
) -> Vec<Projection> {
    // Stub: implemented in Task 6.
    Vec::new()
}
