//! Backtesting harness: does the full model beat the baseline-only projection?
//!
//! # What is measured
//! Every final game whose ET game date ([`nba_game_date`]) falls in `[from, to]` is projected as
//! of its tip with [`project_game`]. Each projection whose player has a *played* line in that
//! game is scored against his actual FP; scratches (projected but no played line) are skipped.
//! - `mae_model` = mean |projected − actual|; `mae_baseline` = mean |baseline − actual|.
//! - `rmse_model` / `rmse_baseline` = sqrt(mean (projected − actual)²): like MAE but a few big
//!   misses weigh more than many small ones.
//! - `bias_model` = mean (projected − actual): positive means the model over-projects.
//!
//! With no evaluated player-games every metric is `0.0` (never NaN).
//!
//! # Opponent-starter model: one fit per month
//! [`fit_opp_starter`] scans the whole history, so it is fitted once per calendar month (of the
//! ET game date) with `as_of` = 00:00 UTC on the 1st of that month, and shared by every game in
//! the month. That instant is 19:00 or 20:00 ET on the last day of the previous month, so it is
//! before every tip whose ET date is in the month: the model never sees the game it serves (or
//! anything after it). It is up to a month stale, which is the price of not refitting per game.
//!
//! # Ablation
//! For each factor in [`Factor::ALL`] the same games are re-projected with that factor disabled,
//! reusing the same OUT sets and monthly models (the fit doesn't depend on `params.disabled`),
//! and the resulting model MAE is recorded. A factor helps when `mae_without > mae_model`. Total
//! cost: `1 + Factor::ALL.len()` projection passes over the range, one `outs` call per game and
//! one fit per month. [`backtest_model_only`] skips the ablation (one pass), for parameter
//! sweeps.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use courtside_domain::{Game, PlayerId, nba_game_date};
use serde::Serialize;

use crate::factors::{OppStarterModel, fit_opp_starter};
use crate::history::{History, PlayerGame};
use crate::params::{Factor, ModelParams};
use crate::project::project_game;

/// The OUT set "in hindsight": rotation players of both teams (as of the tip, over
/// `params.rotation_window` games) without a *played* line in the game — no line, a DNP line or
/// a 0-minute line all count as out.
pub fn hindsight_outs(h: &History, game: &Game, params: &ModelParams) -> HashSet<PlayerId> {
    let lines = h.game_lines(game.id);
    [game.home, game.away]
        .into_iter()
        .flat_map(|t| {
            h.rotation(
                t,
                game.tip_at,
                params.rotation_window,
                params.rotation_max_age_days,
            )
        })
        .filter(|&p| played_line(lines, p).is_none())
        .collect()
}

/// `p`'s line among one game's `lines` (sorted by player id) when he *played* in it. The single
/// "did he play" rule shared by [`hindsight_outs`] and scoring, so the two can't drift.
fn played_line(lines: &[PlayerGame], p: PlayerId) -> Option<&PlayerGame> {
    lines
        .binary_search_by_key(&p, |pg| pg.player)
        .ok()
        .map(|i| &lines[i])
        .filter(|pg| pg.played)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FactorAblation {
    pub factor: Factor,
    /// Model MAE with this factor disabled (everything else unchanged).
    pub mae_without: f64,
    /// Model bias with this factor disabled: compare with `bias_model` to see which way the
    /// factor pushes projections.
    pub bias_without: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BacktestReport {
    /// How OUTs were decided (e.g. "hindsight" or "asof"); recorded only.
    pub mode: String,
    /// Final games in the date range (each one projected).
    pub games: u32,
    /// Evaluated player-games: projections whose player played in the game.
    pub player_games: u32,
    pub mae_model: f64,
    pub mae_baseline: f64,
    pub rmse_model: f64,
    pub rmse_baseline: f64,
    /// Mean (projected − actual); positive = over-projects.
    pub bias_model: f64,
    /// Mean (baseline − actual).
    pub bias_baseline: f64,
    /// One entry per factor, in [`Factor::ALL`] order; empty from [`backtest_model_only`].
    pub ablation: Vec<FactorAblation>,
}

/// Backtest every final game with ET date in `[from, to]` (inclusive). `outs` decides each
/// game's OUT set and is called exactly once per game. See the module docs.
pub fn backtest(
    h: &History,
    from: NaiveDate,
    to: NaiveDate,
    mode: &str,
    outs: &dyn Fn(&Game) -> HashSet<PlayerId>,
    params: &ModelParams,
) -> BacktestReport {
    run(h, from, to, mode, outs, params, true)
}

/// [`backtest`] without the ablation passes: same games, same scoring, `ablation` empty.
pub fn backtest_model_only(
    h: &History,
    from: NaiveDate,
    to: NaiveDate,
    mode: &str,
    outs: &dyn Fn(&Game) -> HashSet<PlayerId>,
    params: &ModelParams,
) -> BacktestReport {
    run(h, from, to, mode, outs, params, false)
}

fn run(
    h: &History,
    from: NaiveDate,
    to: NaiveDate,
    mode: &str,
    outs: &dyn Fn(&Game) -> HashSet<PlayerId>,
    params: &ModelParams,
    ablate: bool,
) -> BacktestReport {
    let games = backtest_games(h, from, to);

    // One fit per month that has games, keyed by (year, month) of the ET game date.
    let mut models: BTreeMap<(i32, u32), OppStarterModel> = BTreeMap::new();
    for g in &games {
        models
            .entry(month_key(g.tip_at))
            .or_insert_with_key(|&(y, m)| fit_opp_starter(h, month_start(y, m), params));
    }
    let cases: Vec<Case> = games
        .iter()
        .map(|&game| Case {
            game,
            outs: outs(game),
            model: &models[&month_key(game.tip_at)],
        })
        .collect();

    let main = evaluate(h, &cases, params);
    let factors: &[Factor] = if ablate { &Factor::ALL } else { &[] };
    let ablation = factors
        .iter()
        .copied()
        .map(|factor| {
            let mut p = params.clone();
            p.disabled.insert(factor);
            let t = evaluate(h, &cases, &p);
            FactorAblation {
                factor,
                mae_without: t.mae_model(),
                bias_without: t.bias_model(),
            }
        })
        .collect();

    BacktestReport {
        mode: mode.to_string(),
        games: u32::try_from(cases.len()).unwrap_or(u32::MAX),
        player_games: main.n,
        mae_model: main.mae_model(),
        mae_baseline: main.mae_baseline(),
        rmse_model: main.mean(main.sq_model).sqrt(),
        rmse_baseline: main.mean(main.sq_baseline).sqrt(),
        bias_model: main.bias_model(),
        bias_baseline: main.mean(main.err_baseline),
        ablation,
    }
}

/// One game to project, with its precomputed OUT set and opponent-starter model.
struct Case<'a> {
    game: &'a Game,
    outs: HashSet<PlayerId>,
    model: &'a OppStarterModel,
}

/// Error sums over evaluated player-games, accumulated in a fixed order (games ascending by
/// `(tip_at, id)`, projections in `project_game`'s order), so results are reproducible.
#[derive(Debug, Default)]
struct Totals {
    n: u32,
    abs_model: f64,
    abs_baseline: f64,
    sq_model: f64,
    sq_baseline: f64,
    err_model: f64,
    err_baseline: f64,
}

impl Totals {
    fn mean(&self, sum: f64) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            sum / f64::from(self.n)
        }
    }

    fn mae_model(&self) -> f64 {
        self.mean(self.abs_model)
    }

    fn mae_baseline(&self) -> f64 {
        self.mean(self.abs_baseline)
    }

    fn bias_model(&self) -> f64 {
        self.mean(self.err_model)
    }
}

/// One projection pass over `cases` with `params`, scored against actual FP. Shared by the main
/// run and every ablation run.
fn evaluate(h: &History, cases: &[Case], params: &ModelParams) -> Totals {
    let mut t = Totals::default();
    for c in cases {
        let lines = h.game_lines(c.game.id);
        for p in project_game(h, c.game, &c.outs, c.model, params) {
            let Some(actual) = played_line(lines, p.player).map(|pg| pg.fp) else {
                continue;
            };
            let err = p.projected_fp - actual;
            let err_base = p.baseline_fp - actual;
            t.n += 1;
            t.abs_model += err.abs();
            t.abs_baseline += err_base.abs();
            t.sq_model += err * err;
            t.sq_baseline += err_base * err_base;
            t.err_model += err;
            t.err_baseline += err_base;
        }
    }
    t
}

/// The games [`backtest`] projects: final games in `h` whose ET game date ([`nba_game_date`]) is
/// in `[from, to]` (inclusive), ascending by `(tip_at, id)`. Empty when `from > to`. Public so a
/// caller precomputing per-game inputs (e.g. as-of OUT sets) covers exactly the same games.
pub fn backtest_games(h: &History, from: NaiveDate, to: NaiveDate) -> Vec<&Game> {
    if from > to {
        return Vec::new();
    }
    // The ET date of a tip is within a day of its UTC date, so pad the UTC window by a day
    // before `from` and two after `to` (the end is exclusive), then filter exactly.
    let lo = utc_midnight(from)
        .checked_sub_signed(Duration::days(1))
        .unwrap_or(DateTime::<Utc>::MIN_UTC);
    let hi = utc_midnight(to)
        .checked_add_signed(Duration::days(2))
        .unwrap_or(DateTime::<Utc>::MAX_UTC);
    h.games_in(lo, hi)
        .iter()
        .filter_map(|&id| h.game(id))
        .filter(|g| (from..=to).contains(&nba_game_date(g.tip_at)))
        .collect()
}

/// `(year, month)` of the tip's ET game date: the month whose model serves the game.
fn month_key(tip_at: DateTime<Utc>) -> (i32, u32) {
    let d = nba_game_date(tip_at);
    (d.year(), d.month())
}

/// 00:00 UTC on the 1st of the month: before every tip whose ET date is in that month. (The
/// month always comes from a real date, so the fallback — an empty fit — is unreachable.)
fn month_start(year: i32, month: u32) -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(year, month, 1).map_or(DateTime::<Utc>::MIN_UTC, utc_midnight)
}

fn utc_midnight(d: NaiveDate) -> DateTime<Utc> {
    d.and_time(NaiveTime::MIN).and_utc()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    #[test]
    fn month_key_and_as_of_at_et_boundary() {
        // Proves: a tip at 00:30Z on the 1st is still the previous month in ET, so it is served
        // by the previous month's model, and every model's as_of is <= the tips it serves —
        // in winter (EST) and summer (EDT), and across a year boundary.
        let cases = [
            ("2025-03-01T00:30:00Z", (2025, 2)),  // 19:30 EST Feb 28
            ("2025-03-01T05:30:00Z", (2025, 3)),  // 00:30 EST Mar 1
            ("2025-11-01T03:30:00Z", (2025, 10)), // 23:30 EDT Oct 31
            ("2025-11-01T04:30:00Z", (2025, 11)), // 00:30 EDT Nov 1
            ("2026-01-01T00:30:00Z", (2025, 12)), // 19:30 EST Dec 31
            ("2026-01-01T05:00:00Z", (2026, 1)),  // 00:00 EST Jan 1
        ];
        for (tip, want) in cases {
            let tip = t(tip);
            let key = month_key(tip);
            assert_eq!(key, want, "{tip}");
            let as_of = month_start(key.0, key.1);
            assert!(as_of <= tip, "as_of {as_of} after tip {tip}");
        }
        assert_eq!(month_start(2025, 2), t("2025-02-01T00:00:00Z"));
        // The earliest possible tip of an ET month (00:00 EDT on the 1st) is still >= as_of.
        assert!(month_start(2025, 7) <= t("2025-07-01T04:00:00Z"));
    }
}
