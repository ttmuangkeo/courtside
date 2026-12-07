//! Expected minutes with redistribution for absent players (stub; implemented in Task 3).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use courtside_domain::{PlayerId, TeamId};

use crate::history::History;
use crate::params::ModelParams;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MinutesPlan {
    pub expected: HashMap<PlayerId, f64>,
    pub redistributed: f64,
    pub sources: Vec<(PlayerId, f64)>,
}

#[allow(unused_variables)]
pub fn expected_minutes(
    h: &History,
    team: TeamId,
    as_of: DateTime<Utc>,
    outs: &HashSet<PlayerId>,
    params: &ModelParams,
) -> MinutesPlan {
    // Stub: implemented in Task 3.
    MinutesPlan::default()
}
