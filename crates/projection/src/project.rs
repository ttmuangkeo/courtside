//! Game projection entry point: baseline + minutes + factor adjustments, with confidence and
//! plain-English reasons.
//!
//! # How a projection is built
//! For each side of the game, as of `game.tip_at`, every available (not OUT) rotation player with
//! a baseline gets:
//! 1. `baseline_fp = base.rate × base.minutes`.
//! 2. A `Minutes` adjustment `base.rate × (expected − base.minutes)`, where `expected` comes from
//!    [`expected_minutes`] (minutes freed by OUT teammates, redistributed). Omitted (and so not
//!    counted) when `|delta_fp| < 0.05`, i.e. when it would print as `+0.0`.
//! 3. Each other factor in [`Factor::ALL`] order (Usage, DvP, opponent starter out, pace,
//!    head-to-head, arena), priced at `expected` minutes. Usage moves the per-minute rate, so it
//!    doesn't double count the Minutes adjustment.
//!
//! Adjustments are additive: `projected_fp = max(0, baseline_fp + Σ delta_fp)` and
//! `delta = projected_fp − baseline_fp` (equal to `Σ delta_fp` unless the clamp bites). A factor
//! in `params.disabled` is simply left out; the others are priced exactly as if it were on.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use courtside_domain::{Game, GameId, PlayerId, TeamId, nba_game_date};
use serde::Serialize;

use crate::baseline::{Baseline, baseline};
use crate::factors::opp_starter::opp_starter_out;
use crate::factors::{Adjustment, Ctx, OppStarterModel, arena, dvp, h2h, pace, usage};
use crate::history::History;
use crate::minutes::{MinutesPlan, expected_minutes};
use crate::params::{Factor, ModelParams};
use crate::verdict::{MinutesOutlook, Verdict, verdict};

/// A Minutes adjustment smaller than this (in FP) is omitted: it would read `+0.0`.
const MIN_MINUTES_DELTA_FP: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// A last played game more than this many ET game days before the tip makes confidence `Low`.
const STALE_DAYS: i64 = 14;
/// `High` confidence needs a played game within this many ET game days of the tip.
const FRESH_DAYS: i64 = 7;

impl Confidence {
    /// `Low` with fewer than 8 baseline games, a minutes change over 8, or a last played game
    /// more than [`STALE_DAYS`] ET game days before `as_of`; `High` with at least 20 games, a change of at
    /// most 3 and a game within [`FRESH_DAYS`]; otherwise `Medium`.
    ///
    /// The age terms exist because the baseline counts games, not days: twenty games from last
    /// spring look exactly as solid as twenty from last week. A player back from a long absence
    /// (or the first games after an offseason) has an honest baseline but uncertain minutes
    /// and form, and the confidence should say so.
    fn of(base: &Baseline, expected_minutes: f64, as_of: DateTime<Utc>) -> Confidence {
        let shift = (expected_minutes - base.minutes).abs();
        // Whole ET game days, so a 7:30 PM tip a week after a 7:00 PM game is still 7 days.
        let days = (nba_game_date(as_of) - nba_game_date(base.last_played)).num_days();
        if base.games < 8 || shift > 8.0 || days > STALE_DAYS {
            Confidence::Low
        } else if base.games >= 20 && shift <= 3.0 && days <= FRESH_DAYS {
            Confidence::High
        } else {
            Confidence::Medium
        }
    }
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
    /// Start/sit call, from `projected_fp` and `delta`; confidence never gates it.
    pub verdict: Verdict,
    pub minutes: MinutesOutlook,
}

/// Project every available rotation player of both teams for `game`, as of its tip. See the
/// module docs for the model. Players in `outs`, outside the rotation, or without a baseline get
/// no projection. Sorted by `delta` descending, ties by player id.
pub fn project_game(
    h: &History,
    game: &Game,
    outs: &HashSet<PlayerId>,
    opp: &OppStarterModel,
    params: &ModelParams,
) -> Vec<Projection> {
    let as_of = game.tip_at;
    let mut out = Vec::new();
    for (team, opponent, home) in [(game.home, game.away, true), (game.away, game.home, false)] {
        let plan = expected_minutes(h, team, as_of, outs, params);
        // Rotation is sorted by id and `plan.expected` holds exactly the available rotation
        // players with a baseline.
        for p in h.rotation(
            team,
            as_of,
            params.rotation_window,
            params.rotation_max_age_days,
        ) {
            let Some(&expected) = plan.expected.get(&p) else {
                continue;
            };
            let Some(base) = baseline(h, p, as_of, params) else {
                continue;
            };
            let ctx = Ctx {
                h,
                game,
                player: p,
                team,
                opponent,
                home,
                as_of,
                base,
                expected_minutes: expected,
                outs,
                params,
            };
            out.push(project_player(&ctx, &plan, opp));
        }
    }
    out.sort_by(|a, b| b.delta.total_cmp(&a.delta).then(a.player.cmp(&b.player)));
    out
}

fn project_player(c: &Ctx, plan: &MinutesPlan, opp: &OppStarterModel) -> Projection {
    let enabled = |f: Factor| !c.params.disabled.contains(&f);
    let mut adjustments = Vec::new();
    if enabled(Factor::Minutes) {
        adjustments.extend(minutes_adjustment(c, plan));
    }
    for f in Factor::ALL.into_iter().filter(|&f| enabled(f)) {
        let adj = match f {
            Factor::Minutes => None,
            Factor::Usage => usage::usage(c),
            Factor::Dvp => dvp::dvp(c),
            Factor::OppStarterOut => opp_starter_out(c, opp),
            Factor::Pace => pace::pace(c),
            Factor::HeadToHead => h2h::h2h(c),
            Factor::Arena => arena::arena(c),
        };
        adjustments.extend(adj);
    }
    debug_assert!(
        adjustments.iter().all(|a| a.delta_fp.is_finite()),
        "non-finite adjustment: {adjustments:?}"
    );
    // Release safety net: never let a bad factor poison the projection.
    adjustments.retain(|a| a.delta_fp.is_finite());

    let baseline_fp = c.base.fp();
    let sum: f64 = adjustments.iter().map(|a| a.delta_fp).sum();
    let projected_fp = (baseline_fp + sum).max(0.0);
    let delta = projected_fp - baseline_fp;
    let call = verdict(projected_fp, delta, &adjustments, &c.params.verdict);
    let minutes = MinutesOutlook {
        usual: c.base.minutes,
        expected: c.expected_minutes,
        bump: c.expected_minutes - c.base.minutes >= c.params.verdict.bump_minutes,
        freed_by: plan.sources.clone(),
    };
    Projection {
        game: c.game.id,
        player: c.player,
        team: c.team,
        baseline_fp,
        projected_fp,
        delta,
        confidence: Confidence::of(&c.base, c.expected_minutes, c.as_of),
        adjustments,
        verdict: call,
        minutes,
    }
}

/// `base.rate × (expected − base.minutes)`, naming the OUT teammates whose minutes were freed.
/// `None` when `|delta_fp| < MIN_MINUTES_DELTA_FP` (including no change at all).
fn minutes_adjustment(c: &Ctx, plan: &MinutesPlan) -> Option<Adjustment> {
    let shift = c.expected_minutes - c.base.minutes;
    let delta_fp = c.base.rate * shift;
    if delta_fp.abs() < MIN_MINUTES_DELTA_FP {
        return None;
    }
    let mut reason = format!(
        "{delta_fp:+.1}: expected to play {:.1} minutes, {} from a usual {:.1}",
        c.expected_minutes,
        if shift > 0.0 { "up" } else { "down" },
        c.base.minutes,
    );
    if !plan.sources.is_empty() {
        let names: Vec<String> = plan
            .sources
            .iter()
            .map(|&(o, freed)| {
                let name =
                    c.h.player(o)
                        .map_or_else(|| format!("player {}", o.0), |pl| pl.name.clone());
                format!("{name} (usually {freed:.1} min)")
            })
            .collect();
        reason.push_str(&format!(
            ", because of minutes freed by OUT: {}",
            names.join(", ")
        ));
    }
    Some(Adjustment {
        factor: Factor::Minutes,
        delta_fp,
        n: c.base.games,
        kept: 1.0,
        reason,
    })
}

#[cfg(test)]
mod tests {
    use chrono::Duration;

    use super::*;

    fn as_of() -> DateTime<Utc> {
        "2025-01-31T00:00:00Z".parse().unwrap()
    }

    fn conf_aged(games: u32, shift: f64, days_ago: i64) -> Confidence {
        let base = Baseline {
            rate: 1.0,
            minutes: 20.0,
            games,
            last_played: as_of() - Duration::days(days_ago),
        };
        Confidence::of(&base, 20.0 + shift, as_of())
    }

    fn conf(games: u32, shift: f64) -> Confidence {
        conf_aged(games, shift, 2)
    }

    #[test]
    fn confidence_thresholds() {
        // Proves the spec boundaries: Low if games < 8 or |shift| > 8; High if games >= 20 and
        // |shift| <= 3; else Medium. Shifts are checked in both directions.
        for sign in [1.0, -1.0] {
            assert_eq!(conf(7, 0.0), Confidence::Low);
            assert_eq!(conf(8, 0.0), Confidence::Medium);
            assert_eq!(conf(19, 0.0), Confidence::Medium);
            assert_eq!(conf(20, 0.0), Confidence::High);
            assert_eq!(conf(20, sign * 3.0), Confidence::High);
            assert_eq!(conf(20, sign * 3.01), Confidence::Medium);
            assert_eq!(conf(20, sign * 8.0), Confidence::Medium);
            assert_eq!(conf(20, sign * 8.01), Confidence::Low);
            assert_eq!(conf(8, sign * 8.0), Confidence::Medium);
            assert_eq!(conf(8, sign * 8.01), Confidence::Low);
            assert_eq!(conf(7, sign * 3.0), Confidence::Low);
        }
    }

    #[test]
    fn confidence_falls_with_time_since_last_game() {
        // Proves the recency rule, in whole ET game days: High needs a played game within
        // FRESH_DAYS (7) of the tip; one more than STALE_DAYS (14) back is Low however long the
        // history is.
        assert_eq!(conf_aged(40, 0.0, 7), Confidence::High);
        assert_eq!(conf_aged(40, 0.0, 8), Confidence::Medium);
        assert_eq!(conf_aged(40, 0.0, 14), Confidence::Medium);
        assert_eq!(conf_aged(40, 0.0, 15), Confidence::Low);
        assert_eq!(conf_aged(40, 0.0, 200), Confidence::Low);
        // Staleness never raises confidence.
        assert_eq!(conf_aged(7, 0.0, 1), Confidence::Low);
        // Tip times within the day don't matter: 7:00 PM ET last game, 7:30 PM ET tip a week
        // later is 7 days (7.02 by the clock) and still High.
        let base = Baseline {
            rate: 1.0,
            minutes: 20.0,
            games: 40,
            last_played: "2025-01-24T00:00:00Z".parse().unwrap(),
        };
        let tip: DateTime<Utc> = "2025-01-31T00:30:00Z".parse().unwrap();
        assert_eq!(Confidence::of(&base, 20.0, tip), Confidence::High);
    }
}
