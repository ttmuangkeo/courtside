//! Pace: do the two teams play faster or slower than the league, giving every player more or
//! fewer possessions to score in?
//!
//! # Formula
//! Possessions for a team in a game = `Σ (FGA + 0.44·FTA − OREB + TOV)` over *all* of that team's
//! lines in the game (DNP lines are zeros, so they add nothing). A game with no lines for the
//! team is skipped.
//!
//! - Team pace = recency-weighted mean possessions over the team's last `pace_window` games that
//!   have lines (`ewma_weights(·, pace_half_life)`, index 0 = most recent); `n` = games used.
//! - `league_pace` = plain mean possessions over every team-game (two per game) in
//!   `[as_of - league_window_days, as_of)`.
//! - `e = shrink((pace_team + pace_opp) / 2 / league_pace − 1, min(n_team, n_opp), k_pace)`.
//! - `delta_fp = e × base.rate × expected_minutes`.
//!
//! Returns `None` when `base.rate <= 0`, either team has no usable games or `league_pace <= 0`.
//!
//! # Complexity
//! Typically O(P·R + G·R) for P = `pace_window`, G = games in the league window and R = lines per game:
//! a scan of each team's recent games plus one of the league window. The lookback scans back
//! past games with no lines for the team (to still find `pace_window` usable ones), so it is
//! unbounded in that degenerate case; P·R is the typical cost.

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{GameId, TeamId};

use super::{Adjustment, Ctx, pct};
use crate::history::History;
use crate::params::{Factor, ModelParams};
use crate::stats::{ewma_weights, ratio, shrink};

/// Possessions `team` used in `game`, or `None` when the game has no lines for the team.
fn possessions(h: &History, game: GameId, team: TeamId) -> Option<f64> {
    let mut any = false;
    let mut total = 0.0;
    for pg in h.game_lines(game).iter().filter(|pg| pg.team == team) {
        any = true;
        total += pg.fga + 0.44 * pg.fta - pg.oreb + pg.tov;
    }
    any.then_some(total)
}

/// Recency-weighted team pace as of `as_of` and the number of games behind it.
pub fn team_pace(
    h: &History,
    team: TeamId,
    as_of: DateTime<Utc>,
    params: &ModelParams,
) -> Option<(f64, u32)> {
    let poss: Vec<f64> = h
        .team_games(team, as_of)
        .iter()
        .rev()
        .filter_map(|&g| possessions(h, g, team))
        .take(params.pace_window)
        .collect();
    let w = ewma_weights(poss.len(), params.pace_half_life);
    let num: f64 = poss.iter().zip(&w).map(|(p, w)| p * w).sum();
    let pace = ratio(num, w.iter().sum())?;
    Some((pace, poss.len() as u32))
}

/// Plain mean possessions per team-game over `[as_of - league_window_days, as_of)`.
pub fn league_pace(h: &History, as_of: DateTime<Utc>, params: &ModelParams) -> Option<f64> {
    let from = as_of - Duration::days(params.league_window_days);
    let (mut total, mut count) = (0.0, 0u32);
    for &g in h.games_in(from, as_of) {
        let Some(game) = h.game(g) else { continue };
        for t in [game.home, game.away] {
            if let Some(p) = possessions(h, g, t) {
                total += p;
                count += 1;
            }
        }
    }
    ratio(total, f64::from(count))
}

pub fn pace(c: &Ctx) -> Option<Adjustment> {
    if c.base.rate <= 0.0 {
        return None;
    }
    let (p_team, n_team) = team_pace(c.h, c.team, c.as_of, c.params)?;
    let (p_opp, n_opp) = team_pace(c.h, c.opponent, c.as_of, c.params)?;
    let league_pace = league_pace(c.h, c.as_of, c.params)?;
    let matchup = (p_team + p_opp) / 2.0;

    let n = n_team.min(n_opp);
    let raw = ratio(matchup, league_pace)? - 1.0;
    let e = shrink(raw, n, c.params.k_pace);
    let delta_fp = e * c.base.rate * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    Some(Adjustment {
        factor: Factor::Pace,
        delta_fp,
        n,
        kept: shrink(1.0, n, c.params.k_pace),
        reason: format!(
            "{delta_fp:+.1}: these two teams play {} than average ({matchup:.1} vs \
             {league_pace:.1} possessions a game, last {n} games), so {} chances to score",
            pct(raw, "faster", "slower"),
            if raw >= 0.0 { "more" } else { "fewer" },
        ),
    })
}
