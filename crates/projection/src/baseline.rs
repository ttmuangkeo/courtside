//! Per-player baseline fantasy rate.

use chrono::{DateTime, Utc};
use courtside_domain::PlayerId;
use serde::Serialize;

use crate::history::History;
use crate::params::ModelParams;
use crate::stats::{ewma_weights, ratio};

/// A player's recency-weighted baseline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Baseline {
    /// Fantasy points per minute.
    pub rate: f64,
    pub minutes: f64,
    /// Played games the baseline is built from.
    pub games: u32,
    /// Tip of the most recent of those games (confidence drops as it ages).
    pub last_played: DateTime<Utc>,
}

impl Baseline {
    /// Baseline fantasy points: `rate * minutes`.
    pub fn fp(&self) -> f64 {
        self.rate * self.minutes
    }
}

/// Recency-weighted baseline over the player's last `lookback_games` *played* games before
/// `as_of`. `rate = sum(w*fp) / sum(w*min)` (a ratio of weighted sums, so long games count more
/// than short ones) and `minutes = sum(w*min) / sum(w)`. `None` with fewer than `min_games`
/// played games or when no rate can be formed.
pub fn baseline(
    h: &History,
    p: PlayerId,
    as_of: DateTime<Utc>,
    params: &ModelParams,
) -> Option<Baseline> {
    let played: Vec<_> = h
        .player_log(p, as_of)
        .iter()
        .rev()
        .filter(|pg| pg.played)
        .take(params.lookback_games)
        .collect();
    if played.len() < params.min_games {
        return None;
    }
    let last_played = played.first()?.tip_at;
    let w = ewma_weights(played.len(), params.half_life_games);
    let (mut w_sum, mut w_min, mut w_fp) = (0.0, 0.0, 0.0);
    for (pg, wi) in played.iter().zip(&w) {
        w_sum += wi;
        w_min += wi * pg.minutes;
        w_fp += wi * pg.fp;
    }
    Some(Baseline {
        rate: ratio(w_fp, w_min)?,
        minutes: ratio(w_min, w_sum)?,
        games: u32::try_from(played.len()).ok()?,
        last_played,
    })
}
