mod support;

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{Game, GameId, PlayerId, ScoringSettings, StatLine, TeamId};
use courtside_projection::factors::{arena::arena, dvp::dvp, h2h::h2h, pace::pace};
use courtside_projection::stats::shrink;
use courtside_projection::{Adjustment, Baseline, Ctx, Factor, History, ModelParams};
use support::{League, stat};

const RATE: f64 = 1.0;
const MINUTES: f64 = 30.0;

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

/// Tip time `hours` after the start of the test season.
fn tip(hours: i64) -> String {
    (t0() + Duration::hours(hours)).to_rfc3339()
}

fn build(lg: &League) -> History {
    lg.build(&ScoringSettings::espn_standard())
}

fn base(rate: f64) -> Baseline {
    Baseline {
        rate,
        minutes: MINUTES,
        games: 20,
    }
}

/// Run `f` with a context for `player` in `game` (as-of its tip time).
fn with_ctx<R>(
    h: &History,
    game: GameId,
    player: PlayerId,
    team: TeamId,
    opponent: TeamId,
    rate: f64,
    f: impl FnOnce(&Ctx) -> R,
) -> R {
    let g: &Game = h.game(game).unwrap();
    let outs = HashSet::new();
    let params = ModelParams::default();
    let c = Ctx {
        h,
        game: g,
        player,
        team,
        opponent,
        home: g.home == team,
        as_of: g.tip_at,
        base: base(rate),
        expected_minutes: MINUTES,
        outs: &outs,
        params: &params,
    };
    f(&c)
}

/// Recover the relative effect from an adjustment: `delta_fp / (rate * minutes)`.
fn effect(a: &Adjustment, rate: f64) -> f64 {
    a.delta_fp / (rate * MINUTES)
}

fn assert_reason_prefix(a: &Adjustment) {
    assert!(
        a.reason.starts_with(&format!("{:+.1}: ", a.delta_fp)),
        "bad reason: {}",
        a.reason
    );
}

// ---------------------------------------------------------------- DvP

struct DvpWorld {
    h: History,
    target: GameId,
    a: TeamId,
    b: TeamId,
    a_center: PlayerId,
    a_pg: PlayerId,
    a_pf: PlayerId,
    a_sf: PlayerId,
    a_sg: PlayerId,
}

/// Team B (the opponent) plays 15 games vs C: C's center scores 1.2 FP/min, everyone else
/// 1.0 (C's PF scores 1.5, C's SF 1.0). D vs E play 15 games where every center is 1.0.
/// Optionally a blowout (C's center at 100 FP in 30 min) happens right after the target tip.
fn dvp_world(future_blowout: bool) -> DvpWorld {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let d = lg.team("DDD");
    let e = lg.team("EEE");
    let a_center = lg.player("A center", "C", a);
    let a_pg = lg.player("A pg", "PG", a);
    let a_pf = lg.player("A pf", "PF", a);
    let a_sf = lg.player("A sf", "SF", a);
    let a_sg = lg.player("A sg", "SG", a);
    let b_center = lg.player("B center", "C", b);
    let b_sg = lg.player("B sg", "SG", b);
    let c_center = lg.player("C center", "C", c);
    let c_pg = lg.player("C pg", "PG", c);
    let c_pf = lg.player("C pf", "PF", c);
    let c_sf = lg.player("C sf", "SF", c);
    let d_center = lg.player("D center", "C", d);
    let e_center = lg.player("E center", "C", e);

    for i in 0..15 {
        // Alternate home/away so "opposing" is not just "the away team".
        let g = if i % 2 == 0 {
            lg.game(b, c, &tip(i * 6))
        } else {
            lg.game(c, b, &tip(i * 6))
        };
        lg.line(g, c_center, 30, 36);
        lg.line(g, c_pg, 30, 30);
        lg.line(g, c_pf, 30, 45);
        lg.line(g, c_sf, 30, 30);
        // B's own players must not count as "allowed by B"; give them wild rates.
        lg.line(g, b_center, 30, 30);
        lg.line(g, b_sg, 30, 90);
    }
    for i in 15..30 {
        let g = lg.game(d, e, &tip(i * 6));
        lg.line(g, d_center, 30, 30);
        lg.line(g, e_center, 30, 30);
    }
    let target = lg.game(a, b, &tip(40 * 6));
    if future_blowout {
        let g = lg.game(b, c, &tip(40 * 6 + 1));
        lg.line(g, c_center, 30, 100);
    }
    DvpWorld {
        h: build(&lg),
        target,
        a,
        b,
        a_center,
        a_pg,
        a_pf,
        a_sf,
        a_sg,
    }
}

#[test]
fn dvp_soft_defense_positive() {
    let w = dvp_world(false);
    let adj = with_ctx(&w.h, w.target, w.a_center, w.a, w.b, RATE, dvp).unwrap();
    assert_eq!(adj.factor, Factor::Dvp);
    assert_eq!(adj.n, 15);
    // Allowed 1.2; league centers: (15*(36+30) + 15*60) / (15*60 + 15*60) = 1.05.
    let raw = 1.2 / 1.05 - 1.0;
    let expect = shrink(raw, 15, 10.0);
    assert!(adj.delta_fp > 0.0);
    assert!((effect(&adj, RATE) - expect).abs() < 1e-9, "{adj:?}");
    assert_reason_prefix(&adj);
    assert!(adj.reason.contains("centers"), "{}", adj.reason);

    // Same team's guard faces a defense that is exactly average against PGs.
    let g = with_ctx(&w.h, w.target, w.a_pg, w.a, w.b, RATE, dvp).unwrap();
    assert!(g.delta_fp.abs() < 1e-9, "{g:?}");
}

#[test]
fn dvp_exact_position_buckets() {
    let w = dvp_world(false);
    // The SF bucket must not be polluted by C's PF scoring 1.5 FP/min.
    let sf = with_ctx(&w.h, w.target, w.a_sf, w.a, w.b, RATE, dvp).unwrap();
    assert!(sf.delta_fp.abs() < 1e-9, "SF must not see PF lines: {sf:?}");
    let pf = with_ctx(&w.h, w.target, w.a_pf, w.a, w.b, RATE, dvp).unwrap();
    // The only PF in the league is C's PF at 1.5 FP/min, all against B: allowed == league.
    assert!(pf.delta_fp.abs() < 1e-9, "{pf:?}");
    assert_eq!(pf.n, 15);
}

#[test]
fn dvp_excludes_the_opponents_own_players() {
    let w = dvp_world(false);
    // The only shooting guard in B's games is B's own; none is "allowed" by B.
    assert!(with_ctx(&w.h, w.target, w.a_sg, w.a, w.b, RATE, dvp).is_none());
}

#[test]
fn dvp_uses_only_past_games() {
    let clean = dvp_world(false);
    let leaky = dvp_world(true);
    let a = with_ctx(
        &clean.h,
        clean.target,
        clean.a_center,
        clean.a,
        clean.b,
        RATE,
        dvp,
    );
    let b = with_ctx(
        &leaky.h,
        leaky.target,
        leaky.a_center,
        leaky.a,
        leaky.b,
        RATE,
        dvp,
    );
    assert_eq!(a, b);
    assert!(a.is_some());
}

// --------------------------------------------------------------- pace

/// 110 possessions: 70 + 0.44*25 - 10 + 4 = 75 plus 30 + 5 = 35.
fn fast_lines(lg: &mut League, g: GameId, p1: PlayerId, p2: PlayerId) {
    lg.line_stats(g, p1, poss_stat(70, 25, 10, 4));
    lg.line_stats(g, p2, poss_stat(30, 0, 0, 5));
}

/// 90 possessions: 55 + 35.
fn slow_lines(lg: &mut League, g: GameId, p1: PlayerId, p2: PlayerId) {
    lg.line_stats(g, p1, poss_stat(50, 25, 10, 4));
    lg.line_stats(g, p2, poss_stat(30, 0, 0, 5));
}

fn poss_stat(fga: u16, fta: u16, oreb: u16, tov: u16) -> StatLine {
    StatLine {
        fga,
        fta,
        oreb,
        tov,
        ..stat(30, 20)
    }
}

#[test]
fn pace_fast_matchup_positive() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let d = lg.team("DDD");
    let a1 = lg.player("a1", "PG", a);
    let a2 = lg.player("a2", "C", a);
    let b1 = lg.player("b1", "PG", b);
    let b2 = lg.player("b2", "C", b);
    let c1 = lg.player("c1", "PG", c);
    let c2 = lg.player("c2", "C", c);
    let d1 = lg.player("d1", "PG", d);
    let d2 = lg.player("d2", "C", d);
    // A and B each run 110 possessions in 10 games; C and D run 90 in 10 games.
    // League mean over 40 team-games is exactly 100, so both teams are 10% fast.
    for i in 0..10 {
        let g = lg.game(a, b, &tip(i * 6));
        fast_lines(&mut lg, g, a1, a2);
        fast_lines(&mut lg, g, b1, b2);
        let g = lg.game(c, d, &tip(i * 6 + 1));
        slow_lines(&mut lg, g, c1, c2);
        slow_lines(&mut lg, g, d1, d2);
    }
    let target = lg.game(a, b, &tip(100 * 6));
    let h = build(&lg);

    let adj = with_ctx(&h, target, a1, a, b, RATE, pace).unwrap();
    assert_eq!(adj.factor, Factor::Pace);
    assert_eq!(adj.n, 10);
    let expect = shrink(0.10, 10, 5.0);
    assert!((effect(&adj, RATE) - expect).abs() < 1e-9, "{adj:?}");
    assert!(adj.delta_fp > 0.0);
    assert_reason_prefix(&adj);
}

// ---------------------------------------------------------------- H2H

#[test]
fn h2h_single_game_barely_moves() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let x = lg.player("x", "PG", a);
    // One game vs B at 2x the baseline rate; other opponents, DNPs and the future don't count.
    let g1 = lg.game(a, b, &tip(0));
    lg.line(g1, x, 30, 60);
    let g2 = lg.game(a, c, &tip(6));
    lg.line(g2, x, 30, 300);
    let g3 = lg.game(c, b, &tip(12));
    let _ = g3;
    let target = lg.game(b, a, &tip(100));
    let future = lg.game(a, b, &tip(101));
    lg.line(future, x, 30, 900);
    let h = build(&lg);

    let adj = with_ctx(&h, target, x, a, b, RATE, h2h).unwrap();
    assert_eq!(adj.factor, Factor::HeadToHead);
    assert_eq!(adj.n, 1);
    let e = effect(&adj, RATE);
    assert!(e > 0.0 && e < 0.05, "e = {e}");
    assert!((e - shrink(1.0, 1, 20.0)).abs() < 1e-9);
    assert_reason_prefix(&adj);
}

#[test]
fn h2h_ignores_dnps_and_needs_a_game() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let x = lg.player("x", "PG", a);
    let g1 = lg.game(a, b, &tip(0));
    lg.dnp(g1, x);
    let target = lg.game(a, b, &tip(100));
    let h = build(&lg);
    assert!(with_ctx(&h, target, x, a, b, RATE, h2h).is_none());
    assert!(with_ctx(&h, target, x, a, b, 0.0, h2h).is_none());
}

// -------------------------------------------------------------- Arena

struct ArenaWorld {
    h: History,
    away_target: GameId,
    home_target: GameId,
    a: TeamId,
    b: TeamId,
    x: PlayerId,
}

fn arena_world() -> ArenaWorld {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let x = lg.player("x", "PG", a);
    // Three road visits to B's arena at 1.5 FP/min.
    for i in 0..3 {
        let g = lg.game(b, a, &tip(i * 6));
        lg.line(g, x, 30, 45);
    }
    // Home games (even against B) and another road arena must not count.
    for i in 3..6 {
        let g = lg.game(a, b, &tip(i * 6));
        lg.line(g, x, 30, 90);
    }
    let g = lg.game(c, a, &tip(40));
    lg.line(g, x, 30, 15);
    let away_target = lg.game(b, a, &tip(100));
    let home_target = lg.game(a, b, &tip(110));
    ArenaWorld {
        h: build(&lg),
        away_target,
        home_target,
        a,
        b,
        x,
    }
}

#[test]
fn arena_home_is_none() {
    let w = arena_world();
    assert!(with_ctx(&w.h, w.home_target, w.x, w.a, w.b, RATE, arena).is_none());
}

#[test]
fn arena_away_uses_visits_only() {
    let w = arena_world();
    let adj = with_ctx(&w.h, w.away_target, w.x, w.a, w.b, RATE, arena).unwrap();
    assert_eq!(adj.factor, Factor::Arena);
    assert_eq!(adj.n, 3);
    assert!(
        (effect(&adj, RATE) - shrink(0.5, 3, 20.0)).abs() < 1e-9,
        "{adj:?}"
    );
    assert_reason_prefix(&adj);
}

#[test]
fn arena_none_without_venue_or_visits() {
    let w = arena_world();
    // Road trip to a brand-new arena: no visits yet.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let x = lg.player("x", "PG", a);
    let target = lg.game(b, a, &tip(0));
    let h = build(&lg);
    assert!(with_ctx(&h, target, x, a, b, RATE, arena).is_none());

    // Unknown venue.
    let g = w.h.game(w.away_target).unwrap();
    let mut no_venue = g.clone();
    no_venue.venue = None;
    let outs = HashSet::new();
    let params = ModelParams::default();
    let c = Ctx {
        h: &w.h,
        game: &no_venue,
        player: w.x,
        team: w.a,
        opponent: w.b,
        home: false,
        as_of: g.tip_at,
        base: base(RATE),
        expected_minutes: MINUTES,
        outs: &outs,
        params: &params,
    };
    assert!(arena(&c).is_none());
}

// ------------------------------------------------------------ no data

#[test]
fn no_data_is_none_not_nan() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let x = lg.player("x", "C", a);
    let target = lg.game(a, b, &tip(0));
    let h = build(&lg);

    assert!(with_ctx(&h, target, x, a, b, RATE, dvp).is_none());
    assert!(with_ctx(&h, target, x, a, b, RATE, pace).is_none());
    assert!(with_ctx(&h, target, x, a, b, RATE, h2h).is_none());
    assert!(with_ctx(&h, target, x, a, b, RATE, arena).is_none());
}

#[test]
fn dvp_unknown_position_is_none() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let x = lg.player("x", "??", a);
    let cp = lg.player("cp", "C", c);
    let g = lg.game(b, c, &tip(0));
    lg.line(g, cp, 30, 30);
    let target = lg.game(a, b, &tip(100));
    let h = build(&lg);
    assert!(with_ctx(&h, target, x, a, b, RATE, dvp).is_none());
}
