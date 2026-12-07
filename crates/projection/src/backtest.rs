//! Backtesting harness: does the full model beat the baseline-only projection?
//!
//! # What is measured
//! Every final game whose ET game date ([`nba_game_date`]) falls in `[from, to]` is projected as
//! of its tip with [`project_game`]. Each projection whose player has a *played* line in that
//! game is scored against his actual FP; scratches (projected but no played line) are skipped.
//! - `mae_model` = mean |projected − actual|; `mae_baseline` = mean |baseline − actual|.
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
//! one fit per month.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, NaiveTime, Utc};
use courtside_domain::{Game, PlayerId, nba_game_date};
use serde::Serialize;

use crate::factors::{OppStarterModel, fit_opp_starter};
use crate::history::History;
use crate::params::{Factor, ModelParams};
use crate::project::project_game;

/// The OUT set "in hindsight": rotation players of both teams (as of the tip, over
/// `params.rotation_window` games) without a *played* line in the game — no line, a DNP line or
/// a 0-minute line all count as out.
pub fn hindsight_outs(h: &History, game: &Game, params: &ModelParams) -> HashSet<PlayerId> {
    let lines = h.game_lines(game.id);
    let played = |p: PlayerId| {
        lines
            .binary_search_by_key(&p, |pg| pg.player)
            .is_ok_and(|i| lines[i].played)
    };
    [game.home, game.away]
        .into_iter()
        .flat_map(|t| h.rotation(t, game.tip_at, params.rotation_window))
        .filter(|&p| !played(p))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FactorAblation {
    pub factor: Factor,
    /// Model MAE with this factor disabled (everything else unchanged).
    pub mae_without: f64,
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
    /// Mean (projected − actual); positive = over-projects.
    pub bias_model: f64,
    /// One entry per factor, in [`Factor::ALL`] order.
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
    let games = games_on_dates(h, from, to);

    // One fit per month that has games, keyed by (year, month) of the ET game date.
    let mut models: BTreeMap<(i32, u32), OppStarterModel> = BTreeMap::new();
    for g in &games {
        models
            .entry(month_key(g))
            .or_insert_with_key(|&(y, m)| fit_opp_starter(h, month_start(y, m), params));
    }
    let cases: Vec<Case> = games
        .iter()
        .map(|&game| Case {
            game,
            outs: outs(game),
            model: &models[&month_key(game)],
        })
        .collect();

    let main = evaluate(h, &cases, params);
    let ablation = Factor::ALL
        .into_iter()
        .map(|factor| {
            let mut p = params.clone();
            p.disabled.insert(factor);
            FactorAblation {
                factor,
                mae_without: evaluate(h, &cases, &p).mae_model(),
            }
        })
        .collect();

    BacktestReport {
        mode: mode.to_string(),
        games: u32::try_from(cases.len()).unwrap_or(u32::MAX),
        player_games: main.n,
        mae_model: main.mae_model(),
        mae_baseline: main.mae_baseline(),
        bias_model: main.bias_model(),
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
    err_model: f64,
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
            let Some(actual) = lines
                .binary_search_by_key(&p.player, |pg| pg.player)
                .ok()
                .map(|i| &lines[i])
                .filter(|pg| pg.played)
                .map(|pg| pg.fp)
            else {
                continue;
            };
            let err = p.projected_fp - actual;
            t.n += 1;
            t.abs_model += err.abs();
            t.abs_baseline += (p.baseline_fp - actual).abs();
            t.err_model += err;
        }
    }
    t
}

/// Final games whose ET game date is in `[from, to]`, ascending by `(tip_at, id)`.
fn games_on_dates(h: &History, from: NaiveDate, to: NaiveDate) -> Vec<&Game> {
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

fn month_key(g: &Game) -> (i32, u32) {
    let d = nba_game_date(g.tip_at);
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
