mod support;

use std::cell::Cell;
use std::collections::HashSet;

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use courtside_domain::{Game, GameId, PlayerId, ScoringSettings, nba_game_date};
use courtside_projection::factors::fit_opp_starter;
use courtside_projection::{
    BacktestReport, Factor, History, ModelParams, backtest, backtest_model_only, hindsight_outs,
    project_game,
};
use support::League;

/// 00:00Z on 2025-01-02 plus `days` days: 19:00 ET on 2025-01-01 + `days`, so the ET game date
/// is 2025-01-01 + `days`.
fn tip(days: i64) -> String {
    let t0 = DateTime::parse_from_rfc3339("2025-01-02T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    (t0 + Duration::days(days)).to_rfc3339()
}

fn date(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

fn game_date(h: &History, g: GameId) -> NaiveDate {
    nba_game_date(h.game(g).unwrap().tip_at)
}

/// Backtest `[from, to]` with hindsight OUTs.
fn run(h: &History, from: NaiveDate, to: NaiveDate, params: &ModelParams) -> BacktestReport {
    backtest(
        h,
        from,
        to,
        "hindsight",
        &|g| hindsight_outs(h, g, params),
        params,
    )
}

fn ablation(r: &BacktestReport, f: Factor) -> f64 {
    r.ablation
        .iter()
        .find(|a| a.factor == f)
        .unwrap_or_else(|| panic!("no ablation entry for {f:?}: {r:?}"))
        .mae_without
}

#[test]
fn perfect_baseline_world() {
    // Proves: when every player scores exactly his constant rate × constant minutes (rates are
    // per position, so DvP/H2H/arena see nothing either), both the model and the baseline are
    // exact — MAE 0, bias 0 — over a range spanning three calendar months (three refits), and
    // every ablation pass is exact too.
    let mut lg = League::new();
    let teams: Vec<_> = (0..4).map(|i| lg.team(&format!("T{i}"))).collect();
    // (position, minutes, fp): PG 1.5 FP/min, SG 1.0, SF 1.25, C 0.75.
    let spec = [
        ("PG", 30, 45),
        ("SG", 28, 28),
        ("SF", 32, 40),
        ("C", 24, 18),
    ];
    let rosters: Vec<Vec<_>> = teams
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            spec.iter()
                .enumerate()
                .map(|(j, (pos, ..))| lg.player(&format!("P{i}-{j}"), pos, t))
                .collect()
        })
        .collect();
    // Two games a day (circle-method round robin), 80 days: 2025-01-01 .. 2025-03-21 ET.
    let mut order = [0usize, 1, 2, 3];
    for d in 0..80 {
        for (a, b) in [(order[0], order[3]), (order[1], order[2])] {
            let (home, away) = if d % 2 == 0 { (a, b) } else { (b, a) };
            let g = lg.game(teams[home], teams[away], &tip(d));
            for side in [home, away] {
                for (j, &p) in rosters[side].iter().enumerate() {
                    lg.line(g, p, spec[j].1, spec[j].2);
                }
            }
        }
        order[1..].rotate_right(1);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let r = run(&h, date(2025, 1, 1), date(2025, 3, 31), &params);

    assert_eq!(r.mode, "hindsight");
    assert_eq!(r.games, 160, "{r:?}");
    // Each of the 16 players plays all 80 of his team's games and is projected (and evaluated)
    // from his 4th on, once he has `min_games` = 3 played games: 16 × 77.
    assert_eq!(r.player_games, 16 * 77, "{r:?}");
    assert!(r.mae_model.abs() < 1e-9, "{r:?}");
    assert!(r.mae_baseline.abs() < 1e-9, "{r:?}");
    assert!(r.bias_model.abs() < 1e-9, "{r:?}");
    let factors: Vec<Factor> = r.ablation.iter().map(|a| a.factor).collect();
    assert_eq!(factors, Factor::ALL.to_vec());
    assert!(
        r.ablation.iter().all(|a| a.mae_without.abs() < 1e-9),
        "{r:?}"
    );
}

#[test]
fn hindsight_outs_are_missing_rotation() {
    // Proves: a rotation player (of either team) with no line, a DNP-CD line or a 0-minute line
    // in the game is OUT; players who played are not; a player outside the rotation is not.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let a_played = lg.player("Aplayed", "PG", a);
    let a_missing = lg.player("Amissing", "SG", a);
    let a_dnp = lg.player("Adnp", "SF", a);
    let a_zero = lg.player("Azero", "C", a);
    let a_never = lg.player("Anever", "PF", a);
    let b_played = lg.player("Bplayed", "PG", b);
    let b_missing = lg.player("Bmissing", "C", b);
    for d in 0..5 {
        let g = lg.game(a, b, &tip(d));
        for p in [a_played, a_missing, a_dnp, a_zero, b_played, b_missing] {
            lg.line(g, p, 30, 30);
        }
        lg.dnp(g, a_never);
    }
    let target = lg.game(b, a, &tip(5));
    lg.line(target, a_played, 30, 30);
    lg.dnp(target, a_dnp);
    lg.line(target, a_zero, 0, 0);
    lg.dnp(target, a_never);
    lg.line(target, b_played, 30, 30);
    let h = lg.build(&ScoringSettings::espn_standard());

    let params = ModelParams::default();
    let outs = hindsight_outs(&h, h.game(target).unwrap(), &params);
    let want: HashSet<PlayerId> = [a_missing, a_dnp, a_zero, b_missing].into_iter().collect();
    assert_eq!(outs, want);
}

#[test]
fn scratches_excluded() {
    // Proves: a player who is projected (not in `outs`) but has no played line in the game — no
    // line at all, or a DNP line — is not counted in `player_games`, and his projection doesn't
    // enter the MAE. Everyone else scores exactly his baseline, so the MAE is exactly 0; counting
    // a scratch against an actual of 0 would make it large.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let a1 = lg.player("A1", "PG", a);
    let a2 = lg.player("A2", "SG", a);
    let a3 = lg.player("A3", "C", a);
    let b1 = lg.player("B1", "PG", b);
    let b2 = lg.player("B2", "SG", b);
    let b3 = lg.player("B3", "C", b);
    for d in 0..10 {
        let (home, away) = if d % 2 == 0 { (a, b) } else { (b, a) };
        let g = lg.game(home, away, &tip(d));
        for p in [a1, a2, a3, b1, b2, b3] {
            lg.line(g, p, 30, 30);
        }
    }
    let target = lg.game(a, b, &tip(10));
    lg.line(target, a1, 30, 30);
    lg.line(target, a3, 30, 30);
    lg.line(target, b1, 30, 30);
    lg.line(target, b2, 30, 30);
    lg.dnp(target, b3);
    // a2: no line at all.
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();

    // Both scratches really are projected when nobody is declared OUT.
    let game = h.game(target).unwrap();
    let model = fit_opp_starter(&h, game.tip_at, &params);
    let ps = project_game(&h, game, &HashSet::new(), &model, &params);
    assert_eq!(ps.len(), 6, "{ps:#?}");
    assert!(ps.iter().any(|p| p.player == a2 && p.projected_fp > 20.0));
    assert!(ps.iter().any(|p| p.player == b3 && p.projected_fp > 20.0));

    let day = game_date(&h, target);
    let r = backtest(&h, day, day, "asof", &|_| HashSet::new(), &params);
    assert_eq!(r.mode, "asof");
    assert_eq!(r.games, 1, "{r:?}");
    assert_eq!(r.player_games, 4, "{r:?}");
    assert!(r.mae_model.abs() < 1e-9, "{r:?}");
    assert!(r.mae_baseline.abs() < 1e-9, "{r:?}");
}

#[test]
fn rmse_and_model_only() {
    // Proves RMSE = sqrt(mean(err^2)) next to MAE and bias, by hand: everyone has a flat 30 FP
    // baseline, and in the target game the four players who play score 34, 30, 27 and 30, so
    // the errors are -4, 0, +3, 0: MAE 1.75, RMSE sqrt(25/4) = 2.5, bias -0.25 (the baseline
    // makes the same errors). `backtest_model_only` scores identically and skips ablation.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let a1 = lg.player("A1", "PG", a);
    let a3 = lg.player("A3", "C", a);
    let b1 = lg.player("B1", "PG", b);
    let b2 = lg.player("B2", "SG", b);
    for d in 0..10 {
        let (home, away) = if d % 2 == 0 { (a, b) } else { (b, a) };
        let g = lg.game(home, away, &tip(d));
        for p in [a1, a3, b1, b2] {
            lg.line(g, p, 30, 30);
        }
    }
    let target = lg.game(a, b, &tip(10));
    lg.line(target, a1, 30, 34);
    lg.line(target, a3, 30, 30);
    lg.line(target, b1, 30, 27);
    lg.line(target, b2, 30, 30);
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let day = game_date(&h, target);

    let r = run(&h, day, day, &params);
    assert_eq!(r.player_games, 4, "{r:?}");
    assert!((r.mae_model - 1.75).abs() < 1e-9, "{r:?}");
    assert!((r.rmse_model - 2.5).abs() < 1e-9, "{r:?}");
    assert!((r.rmse_baseline - 2.5).abs() < 1e-9, "{r:?}");
    assert!((r.bias_model + 0.25).abs() < 1e-9, "{r:?}");
    assert!((r.bias_baseline + 0.25).abs() < 1e-9, "{r:?}");
    assert!(
        r.ablation
            .iter()
            .all(|a| (a.bias_without + 0.25).abs() < 1e-9)
    );
    assert_eq!(r.ablation.len(), Factor::ALL.len());

    let quick = backtest_model_only(
        &h,
        day,
        day,
        "hindsight",
        &|g| hindsight_outs(&h, g, &params),
        &params,
    );
    assert!(quick.ablation.is_empty());
    assert_eq!(
        BacktestReport {
            ablation: r.ablation.clone(),
            ..quick
        },
        r
    );
}

#[test]
fn empty_range_is_finite() {
    // Proves: a range with no games reports zeros (not NaN), with an ablation entry per factor.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("A1", "PG", a);
    let g = lg.game(a, b, &tip(0));
    lg.line(g, p, 30, 30);
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let r = run(&h, date(2025, 6, 1), date(2025, 6, 30), &params);
    assert_eq!((r.games, r.player_games), (0, 0));
    assert_eq!((r.mae_model, r.mae_baseline, r.bias_model), (0.0, 0.0, 0.0));
    assert_eq!((r.rmse_model, r.rmse_baseline), (0.0, 0.0));
    assert_eq!(r.ablation.len(), Factor::ALL.len());
    assert!(r.ablation.iter().all(|a| a.mae_without == 0.0));
}

#[test]
fn injury_signal_beats_baseline() {
    // Proves (spec success metric): when a star sits, his teammates really do play more — and
    // his same-group backup also scores more per minute — so the full model (minutes
    // redistribution + with/without usage) beats the baseline-only projection, and switching
    // Usage off makes it worse.
    //
    // A vs B, one game a day for 120 days. Star (PG, 32 min @ 1.25 FP/min) sits every 5th game
    // (a DNP line), so his recent-5 average stays at 25.6 min (a short-term absence, still in
    // the rotation). Without him: Backup (SG) 24 → 36 min and 1.0 → 1.25 FP/min; Wing (SF)
    // 30 → 36 min and Big (C) 28 → 32 min at their usual 1.0 FP/min. Team B never changes, and
    // each position scores the same per minute on both teams (PG 1.25, others 1.0), so DvP has
    // no real signal to find.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let star = lg.player("Star", "PG", a);
    let backup = lg.player("Backup", "SG", a);
    let wing = lg.player("Wing", "SF", a);
    let big = lg.player("Big", "C", a);
    let b_pg = lg.player("Bpg", "PG", b);
    let b_sf = lg.player("Bsf", "SF", b);
    let b_c = lg.player("Bc", "C", b);
    for d in 0..120 {
        let (home, away) = if d % 2 == 0 { (a, b) } else { (b, a) };
        let g = lg.game(home, away, &tip(d));
        if d % 5 == 4 {
            lg.dnp(g, star);
            lg.line(g, backup, 36, 45);
            lg.line(g, wing, 36, 36);
            lg.line(g, big, 32, 32);
        } else {
            lg.line(g, star, 32, 40);
            lg.line(g, backup, 24, 24);
            lg.line(g, wing, 30, 30);
            lg.line(g, big, 28, 28);
        }
        lg.line(g, b_pg, 32, 40);
        lg.line(g, b_sf, 30, 30);
        lg.line(g, b_c, 28, 28);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    // The last 60 days (2025-03-02 .. 2025-04-30 ET), so usage has a long history to learn from.
    let r = run(&h, date(2025, 3, 2), date(2025, 4, 30), &params);

    assert_eq!(r.games, 60, "{r:?}");
    assert_eq!(r.player_games, 60 * 7 - 12, "{r:?}");
    assert!(r.mae_model < r.mae_baseline, "{r:#?}");
    let usage = ablation(&r, Factor::Usage);
    assert!(usage > r.mae_model, "{r:#?}");
    assert!(r.mae_model.is_finite() && r.bias_model.is_finite());
}

/// Tiny deterministic PRNG (64-bit LCG, Knuth's constants).
struct Lcg(u64);

impl Lcg {
    /// Uniform in `0..n`.
    fn below(&mut self, n: u16) -> u16 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) % u64::from(n)) as u16
    }
}

/// Model MAE computed by hand: each game in `games` projected with hindsight OUTs and an
/// opponent-starter model fitted as of `fit_as_of(game)`. Also returns how many projections
/// carried an `OppStarterOut` adjustment.
fn hand_mae(
    h: &History,
    games: &[GameId],
    params: &ModelParams,
    fit_as_of: impl Fn(&Game) -> DateTime<Utc>,
) -> (f64, usize) {
    let (mut sum, mut n, mut fired) = (0.0, 0u32, 0);
    for &g in games {
        let game = h.game(g).unwrap();
        let outs = hindsight_outs(h, game, params);
        let model = fit_opp_starter(h, fit_as_of(game), params);
        for p in project_game(h, game, &outs, &model, params) {
            fired += p
                .adjustments
                .iter()
                .filter(|a| a.factor == Factor::OppStarterOut)
                .count();
            let Some(line) = h
                .game_lines(g)
                .iter()
                .find(|pg| pg.player == p.player && pg.played)
            else {
                continue;
            };
            sum += (p.projected_fp - line.fp).abs();
            n += 1;
        }
    }
    (sum / f64::from(n), fired)
}

/// 00:00 UTC on the 1st of the game's ET month.
fn et_month_start(game: &Game) -> DateTime<Utc> {
    let d = nba_game_date(game.tip_at);
    date(d.year(), d.month(), 1)
        .and_hms_opt(0, 0, 0)
        .unwrap()
        .and_utc()
}

#[test]
fn monthly_refit_as_of_and_outs_reuse() {
    // Proves: each game is projected with the opponent-starter model fitted as of 00:00 UTC on
    // the 1st of its *ET* month — the backtest's model MAE equals, to the bit, the MAE computed
    // by hand with exactly those fits, while fitting at each game's tip (later, with more data)
    // gives a different MAE, so the assertion would catch a later as_of. Every tip is 00:00Z,
    // i.e. 19:00 ET the day before, so a 1st-of-month UTC tip belongs to the previous ET month
    // (keying by UTC month would also break the equality). Also proves `outs` is called exactly
    // once per game across the main run and all ablation passes.
    //
    // Four teams (PG, SF, C, all starters) in a round robin, 74 days (2025-01-01 .. 03-15 ET).
    // Each C sits every 4th day; a C facing a missing C scores +10 FP, so OppStarterOut fires.
    // FP is noisy, so the fitted effect keeps moving as games accrue.
    let mut lg = League::new();
    let mut rng = Lcg(42);
    let teams: Vec<_> = (0..4).map(|i| lg.team(&format!("T{i}"))).collect();
    let rosters: Vec<Vec<_>> = teams
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            ["PG", "SF", "C"]
                .iter()
                .map(|pos| lg.player(&format!("P{i}-{pos}"), pos, t))
                .collect()
        })
        .collect();
    let mut order = [0usize, 1, 2, 3];
    let mut games = Vec::new();
    for d in 0..74 {
        for (a, b) in [(order[0], order[3]), (order[1], order[2])] {
            let (home, away) = if d % 2 == 0 { (a, b) } else { (b, a) };
            let g = lg.game(teams[home], teams[away], &tip(d));
            let c_sits = |side: usize| (d as usize + side).is_multiple_of(4);
            for (side, other) in [(home, away), (away, home)] {
                for (j, &p) in rosters[side].iter().enumerate() {
                    if j == 2 && c_sits(side) {
                        lg.dnp(g, p);
                        continue;
                    }
                    let minutes = 28 + rng.below(7);
                    let boost = if j == 2 && c_sits(other) { 10 } else { 0 };
                    lg.line(g, p, minutes, minutes + rng.below(9) + boost);
                    lg.start(g, p);
                }
            }
            games.push(g);
        }
        order[1..].rotate_right(1);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let (from, to) = (date(2025, 2, 1), date(2025, 3, 15));
    let in_range: Vec<GameId> = games
        .iter()
        .copied()
        .filter(|&g| (from..=to).contains(&game_date(&h, g)))
        .collect();
    assert_eq!(in_range.len(), 2 * (28 + 15));
    // The boundary case is in range: a 00:00Z tip on Mar 1 is Feb 28 in ET.
    assert!(in_range.iter().any(|&g| {
        let game = h.game(g).unwrap();
        game.tip_at.day() == 1 && game.tip_at.month() == 3 && game_date(&h, g).month() == 2
    }));

    let calls = Cell::new(0usize);
    let outs = |g: &Game| {
        calls.set(calls.get() + 1);
        hindsight_outs(&h, g, &params)
    };
    let r = backtest(&h, from, to, "hindsight", &outs, &params);
    assert_eq!(r.games as usize, in_range.len(), "{r:?}");
    assert_eq!(
        calls.get(),
        r.games as usize,
        "outs must be called once per game"
    );

    let (at_month_start, fired) = hand_mae(&h, &in_range, &params, et_month_start);
    assert!(fired > 20, "OppStarterOut fired only {fired} times");
    assert!(
        (r.mae_model - at_month_start).abs() < 1e-12,
        "backtest {} vs hand (month-start fits) {at_month_start}",
        r.mae_model
    );
    let (at_tip, _) = hand_mae(&h, &in_range, &params, |g| g.tip_at);
    assert!(
        (r.mae_model - at_tip).abs() > 1e-9,
        "a later as_of must change the MAE: {} vs {at_tip}",
        r.mae_model
    );
}
