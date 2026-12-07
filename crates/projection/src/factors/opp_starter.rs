//! Opponent-starter-out effect (stub; implemented in Task 5).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use courtside_domain::PosGroup;

use super::{Adjustment, Ctx};
use crate::history::History;
use crate::params::ModelParams;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct OppStarterModel {
    pub beta: HashMap<PosGroup, (f64, u32)>,
}

#[allow(unused_variables)]
pub fn fit_opp_starter(h: &History, as_of: DateTime<Utc>, params: &ModelParams) -> OppStarterModel {
    // Stub: implemented in Task 5.
    OppStarterModel::default()
}

#[allow(unused_variables)]
pub fn opp_starter_out(c: &Ctx, m: &OppStarterModel) -> Option<Adjustment> {
    // Stub: implemented in Task 5.
    None
}
