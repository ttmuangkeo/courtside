mod support;

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{GameId, PlayerId, PosGroup, ScoringSettings, TeamId};
use courtside_projection::History;
use courtside_projection::baseline::baseline;
use courtside_projection::factors::opp_starter::{
    OppStarterModel, fit_opp_starter, opp_starter_out,
};
use courtside_projection::factors::usage::usage;
use courtside_projection::factors::{Adjustment, Ctx};
use courtside_projection::params::{Factor, ModelParams};
use courtside_projection::stats::shrink;
use support::League;

/// Midnight UTC, `i` days after 2025-01-01, as RFC 3339.
fn day(i: usize) -> String {
    let t0 = DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    (t0 + Duration::days(i as i64)).to_rfc3339()
}

fn outs(ids: &[PlayerId]) -> HashSet<PlayerId> {
    ids.iter().copied().collect()
}

/// A `Ctx` for `player` in `game`, as of the game's tip, on the player's current team, with
/// the player's real baseline and the given expected minutes.
fn ctx<'a>(
    h: &'a History,
    game: GameId,
    player: PlayerId,
    outs: &'a HashSet<PlayerId>,
    params: &'a ModelParams,
    expected_minutes: f64,
) -> Ctx<'a> {
    let game = h.game(game).expect("target game");
    let as_of = game.tip_at;
    let team = h.current_team(player, as_of).expect("player has a team");
    let home = team == game.home;
    Ctx {
        h,
        game,
        player,
        team,
        opponent: if home { game.away } else { game.home },
        home,
        as_of,
        base: baseline(h, player, as_of, params).expect("baseline"),
        expected_minutes,
        outs,
        params,
    }
}

// ---------------------------------------------------------------------------------------------
// Usage (with/without)
// ---------------------------------------------------------------------------------------------

/// Adds `n` A-vs-B games starting at `first_day`, with `p` at 30 min and `p_fp` FP each game.
/// The star plays 30/30 when `star_plays`, otherwise alternates DNP / no line.
fn usage_games(
    lg: &mut League,
    (a, b): (TeamId, TeamId),
    (p, star): (PlayerId, PlayerId),
    first_day: usize,
    n: usize,
    p_fp: u16,
    star_plays: bool,
) {
    for i in 0..n {
        let g = lg.game(a, b, &day(first_day + i));
        lg.line(g, p, 30, p_fp);
        if star_plays {
            lg.line(g, star, 30, 30);
        } else if i % 2 == 0 {
            lg.dnp(g, star);
        }
    }
}

#[test]
fn usage_bump_when_star_out() {
    // Proves: FP/min 1.2 without the star vs 0.9 with him (10 games each) gives
    // delta = shrink(0.3, 10, k_usage) * expected_minutes, n = games without, and a signed reason.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("Podziemski", "SG", a);
    let star = lg.player("Curry", "PG", a);
    let opp = lg.player("Opp", "SF", b);
    // 10 games without the star (36 FP / 30 min = 1.2), then 10 with him (27 / 30 = 0.9), so
    // his last 5 team games average 30 min and he is not a long-term out.
    usage_games(&mut lg, (a, b), (p, star), 0, 10, 36, false);
    usage_games(&mut lg, (a, b), (p, star), 10, 10, 27, true);
    for g in 1..=20 {
        lg.line(GameId(g), opp, 30, 30);
    }
    let target = lg.game(a, b, &day(30));
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    // The opponent's player is OUT too, but he is not a teammate and must be ignored.
    let o = outs(&[star, opp]);

    let adj = usage(&ctx(&h, target, p, &o, &params, 30.0)).expect("usage adjustment");
    let want = shrink(0.3, 10, params.k_usage) * 30.0;
    assert_eq!(adj.factor, Factor::Usage);
    assert!(
        (adj.delta_fp - want).abs() < 1e-9,
        "delta {} != {want}",
        adj.delta_fp
    );
    assert_eq!(adj.n, 10);
    assert!(adj.reason.starts_with('+'), "reason: {}", adj.reason);
    assert!(adj.reason.contains("Curry"), "reason: {}", adj.reason);
    assert!(!adj.reason.contains("Opp"), "reason: {}", adj.reason);
}

#[test]
fn usage_ignores_long_term_out() {
    // Proves: a teammate who missed the team's last 5 games (avg 0 min < 15) yields no usage
    // bump, even though history holds a real with/without split.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "SG", a);
    let star = lg.player("Star", "PG", a);
    usage_games(&mut lg, (a, b), (p, star), 0, 10, 27, true);
    usage_games(&mut lg, (a, b), (p, star), 10, 5, 36, false);
    // The last 5 team games are DNP lines, so the star is still on the team (current_team)
    // and only his recent minutes exclude him.
    for i in 15..20 {
        let g = lg.game(a, b, &day(i));
        lg.line(g, p, 30, 36);
        lg.dnp(g, star);
    }
    let target = lg.game(a, b, &day(30));
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    assert_eq!(
        h.current_team(star, h.game(target).unwrap().tip_at),
        Some(a)
    );

    let o = outs(&[star]);
    assert_eq!(usage(&ctx(&h, target, p, &o, &params, 30.0)), None);

    // Control: drop the recent-minutes threshold and the same split does produce a bump, so the
    // `None` above comes from the long-term-out rule.
    let lenient = ModelParams {
        usage_min_teammate_minutes: 0.0,
        ..ModelParams::default()
    };
    assert!(usage(&ctx(&h, target, p, &o, &lenient, 30.0)).is_some());
}

#[test]
fn usage_ignores_games_on_old_team() {
    // Proves: games the player logged for his old team (even against his new team, with the
    // star in and out) are excluded; only games on `c.team` form the split.
    let mut lg = League::new();
    let x = lg.team("XXX");
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "SG", x);
    let star = lg.player("Star", "PG", a);
    // Old team: X vs A. These are A's games too, so they sit inside A's usage window. If they
    // counted, P's wildly different rates (2.0 without, 0.5 with) and 5 extra "without" games
    // would change both the effect and n.
    for i in 0..10 {
        let g = lg.game(a, x, &day(i));
        if i % 2 == 0 {
            lg.line(g, p, 30, 60);
            lg.dnp(g, star);
        } else {
            lg.line(g, p, 30, 15);
            lg.line(g, star, 30, 30);
        }
    }
    lg.trade(p, a);
    usage_games(&mut lg, (a, b), (p, star), 10, 10, 36, false);
    usage_games(&mut lg, (a, b), (p, star), 20, 10, 27, true);
    let target = lg.game(a, b, &day(40));
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();

    let o = outs(&[star]);
    let adj = usage(&ctx(&h, target, p, &o, &params, 30.0)).expect("usage adjustment");
    // New-team-only split: 1.2 without vs 0.9 with, 10 games without.
    let want = shrink(0.3, 10, params.k_usage) * 30.0;
    assert!(
        (adj.delta_fp - want).abs() < 1e-9,
        "delta {} != {want}",
        adj.delta_fp
    );
    assert_eq!(adj.n, 10);
}

// ---------------------------------------------------------------------------------------------
// Opponent starter out
// ---------------------------------------------------------------------------------------------

const OPP_DAYS: usize = 60;

struct OppLeague {
    lg: League,
    teams: Vec<TeamId>,
    guards: Vec<PlayerId>,
    centers: Vec<PlayerId>,
}

fn guard_absent(team: usize, d: usize) -> bool {
    (d + 3 * team) % 11 == 5
}

fn center_absent(team: usize, d: usize) -> bool {
    (d + 2 * team) % 7 == 4
}

/// Four teams, each with a starting guard and a starting center, playing a round-robin every day
/// for `OPP_DAYS` days. Each player's FP/min is 1.0, except a guard scores 1.2 FP/min when the
/// opposing starting guard is absent. Starters are absent sparsely (guards ~1 in 11 games,
/// centers ~1 in 7), alternating DNP lines and missing lines. Absent centers change nothing.
fn opp_league() -> OppLeague {
    let mut lg = League::new();
    let teams: Vec<TeamId> = ["AAA", "BBB", "CCC", "DDD"]
        .iter()
        .map(|abbr| lg.team(abbr))
        .collect();
    let guards: Vec<PlayerId> = (0..4)
        .map(|i| lg.player(&format!("Guard{i}"), "PG", teams[i]))
        .collect();
    let centers: Vec<PlayerId> = (0..4)
        .map(|i| lg.player(&format!("Center{i}"), "C", teams[i]))
        .collect();

    const PAIRINGS: [[(usize, usize); 2]; 3] =
        [[(0, 1), (2, 3)], [(0, 2), (1, 3)], [(0, 3), (1, 2)]];
    for d in 0..OPP_DAYS {
        let mins = 25 + 5 * (d % 3) as u16; // 25, 30 or 35: multiples of 5 keep 1.2x integral
        for &(x, y) in &PAIRINGS[d % 3] {
            let (home, away) = if d % 2 == 0 { (x, y) } else { (y, x) };
            let g = lg.game(teams[home], teams[away], &day(d));
            for (me, them) in [(home, away), (away, home)] {
                if guard_absent(me, d) {
                    if d % 2 == 0 {
                        lg.dnp(g, guards[me]);
                    }
                } else {
                    let fp = if guard_absent(them, d) {
                        mins * 6 / 5
                    } else {
                        mins
                    };
                    lg.line(g, guards[me], mins, fp);
                    lg.start(g, guards[me]);
                }
                if center_absent(me, d) {
                    if d % 2 == 1 {
                        lg.dnp(g, centers[me]);
                    }
                } else {
                    lg.line(g, centers[me], mins, mins);
                    lg.start(g, centers[me]);
                }
            }
        }
    }
    OppLeague {
        lg,
        teams,
        guards,
        centers,
    }
}

#[test]
fn opp_starter_beta_learned() {
    // Proves: the fit recovers +20% for guards facing a missing regular G starter, and ~0 for
    // centers facing a missing regular C (who are unaffected in the generated data).
    let OppLeague { lg, .. } = opp_league();
    let h = lg.build(&ScoringSettings::espn_standard());
    let as_of = DateTime::parse_from_rfc3339(&day(OPP_DAYS))
        .unwrap()
        .with_timezone(&Utc);

    let m = fit_opp_starter(&h, as_of, &ModelParams::default());
    let (beta_g, n_g) = m.beta[&PosGroup::G];
    let (beta_c, n_c) = m.beta[&PosGroup::C];
    eprintln!("learned beta[G] = ({beta_g:.6}, {n_g}), beta[C] = ({beta_c:.6}, {n_c})");
    assert!((beta_g - 0.20).abs() < 0.02, "beta[G] = {beta_g}");
    assert!(beta_c.abs() < 0.02, "beta[C] = {beta_c}");
    assert!(n_g > 0 && n_c > 0);
    assert!(!m.beta.contains_key(&PosGroup::F));

    // Nothing at or after as_of is used: fitting as of day 0 sees no games.
    let t0 = DateTime::parse_from_rfc3339(&day(0))
        .unwrap()
        .with_timezone(&Utc);
    assert_eq!(
        fit_opp_starter(&h, t0, &ModelParams::default()),
        OppStarterModel::default()
    );
}

#[test]
fn opp_starter_only_when_out() {
    // Proves: no adjustment while the opponent's regular G starter is available; with him in
    // `outs` the adjustment is shrink(beta, n, k_opp_starter) * rate * expected minutes.
    let OppLeague {
        mut lg,
        teams,
        guards,
        centers,
    } = opp_league();
    let target = lg.game(teams[0], teams[1], &day(OPP_DAYS));
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let m = fit_opp_starter(&h, h.game(target).unwrap().tip_at, &params);

    let none = outs(&[]);
    assert_eq!(
        opp_starter_out(&ctx(&h, target, guards[0], &none, &params, 30.0), &m),
        None
    );
    // The opponent's center being out does not move a guard.
    let center_out = outs(&[centers[1]]);
    assert_eq!(
        opp_starter_out(&ctx(&h, target, guards[0], &center_out, &params, 30.0), &m),
        None
    );

    let starter_out = outs(&[guards[1]]);
    let c = ctx(&h, target, guards[0], &starter_out, &params, 30.0);
    let adj: Adjustment = opp_starter_out(&c, &m).expect("opp starter adjustment");
    let (beta, n) = m.beta[&PosGroup::G];
    let want = shrink(beta, n, params.k_opp_starter) * c.base.rate * 30.0;
    assert_eq!(adj.factor, Factor::OppStarterOut);
    assert!(
        (adj.delta_fp - want).abs() < 1e-9,
        "delta {} != {want}",
        adj.delta_fp
    );
    assert_eq!(adj.n, n);
    assert!(adj.reason.starts_with('+'), "reason: {}", adj.reason);
    assert!(adj.reason.contains("Guard1"), "reason: {}", adj.reason);
}
