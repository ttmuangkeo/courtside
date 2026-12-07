//! Per-player baseline fantasy rate (stub; implemented in Task 3).

use chrono::{DateTime, Utc};
use courtside_domain::PlayerId;
use serde::Serialize;

use crate::history::History;
use crate::params::ModelParams;

/// A player's recency-weighted baseline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Baseline {
    /// Fantasy points per minute.
    pub rate: f64,
    pub minutes: f64,
    /// Played games the baseline is built from.
    pub games: u32,
}

impl Baseline {
    /// Baseline fantasy points: `rate * minutes`.
    pub fn fp(&self) -> f64 {
        self.rate * self.minutes
    }
}

#[allow(unused_variables)]
pub fn baseline(
    h: &History,
    p: PlayerId,
    as_of: DateTime<Utc>,
    params: &ModelParams,
) -> Option<Baseline> {
    // Stub: implemented in Task 3.
    None
}
