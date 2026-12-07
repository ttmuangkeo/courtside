//! Factor adjustments layered on the baseline.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use courtside_domain::{Game, PlayerId, TeamId};
use serde::Serialize;

use crate::baseline::Baseline;
use crate::history::History;
use crate::params::{Factor, ModelParams};

pub mod arena;
pub mod dvp;
pub mod h2h;
pub mod opp_starter;
pub mod pace;
pub mod usage;

pub use opp_starter::{OppStarterModel, fit_opp_starter};

/// Everything a factor needs to price one player in one game.
#[derive(Debug, Clone, Copy)]
pub struct Ctx<'a> {
    pub h: &'a History,
    pub game: &'a Game,
    pub player: PlayerId,
    pub team: TeamId,
    pub opponent: TeamId,
    pub home: bool,
    pub as_of: DateTime<Utc>,
    pub base: Baseline,
    pub expected_minutes: f64,
    pub outs: &'a HashSet<PlayerId>,
    pub params: &'a ModelParams,
}

/// One factor's contribution to a projection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Adjustment {
    pub factor: Factor,
    pub delta_fp: f64,
    pub n: u32,
    pub reason: String,
}
