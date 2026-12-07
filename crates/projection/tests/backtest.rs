mod support;

use std::collections::HashSet;

use chrono::{DateTime, Duration, NaiveDate, Utc};
use courtside_domain::{GameId, PlayerId, ScoringSettings, nba_game_date};
use courtside_projection::factors::fit_opp_starter;
use courtside_projection::{
    BacktestReport, Factor, History, ModelParams, backtest, hindsight_outs, project_game,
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
    // Every player-game after each player's first `min_games` games is evaluated.
    assert!(r.player_games > 1200, "{r:?}");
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
