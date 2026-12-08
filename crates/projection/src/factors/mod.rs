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
    /// Share of the factor's raw effect that made it into `delta_fp` after sample-size
    /// shrinkage, in `[0, 1]`: `n / (n + k)` for a single shrunk effect, `1.0` when nothing is
    /// shrunk (Minutes). Small means "thin sample, mostly ignored".
    pub kept: f64,
    /// `"{delta_fp:+.1}: "` followed by a plain-English sentence quoting the raw evidence (no
    /// team ids, no jargon beyond "FP" = fantasy points).
    pub reason: String,
}

/// `"41% worse"` / `"3% better"`: a raw relative change as a rounded percent with a word for its
/// direction (`up` when `raw >= 0`, else `down`).
pub(crate) fn pct(raw: f64, up: &str, down: &str) -> String {
    format!(
        "{:.0}% {}",
        (raw * 100.0).abs(),
        if raw >= 0.0 { up } else { down }
    )
}

/// `""` for 1, `"s"` otherwise.
pub(crate) fn plural(n: u32) -> &'static str {
    if n == 1 { "" } else { "s" }
}
