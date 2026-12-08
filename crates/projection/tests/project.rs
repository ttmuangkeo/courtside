mod support;

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{GameId, PlayerId, ScoringSettings, StatLine, TeamId};
use courtside_projection::factors::fit_opp_starter;
use courtside_projection::{
    Call, Confidence, Factor, History, ModelParams, Projection, baseline, project_game,
    verdict::verdict,
};
use support::League;

/// `hours` hours after 2025-01-01T00:00Z, as RFC 3339.
fn tip(hours: i64) -> String {
    let t0 = DateTime::parse_from_rfc3339("2025-01-01T00:00:00Z")
        .unwrap()
        .with_timezone(&Utc);
    (t0 + Duration::hours(hours)).to_rfc3339()
}

fn outs(ids: &[PlayerId]) -> HashSet<PlayerId> {
    ids.iter().copied().collect()
}

/// Project `game` as of its tip, fitting the opponent-starter model on the same history.
fn project(
    h: &History,
    game: GameId,
    outs: &HashSet<PlayerId>,
    params: &ModelParams,
) -> Vec<Projection> {
    let game = h.game(game).expect("target game");
    let model = fit_opp_starter(h, game.tip_at, params);
    project_game(h, game, outs, &model, params)
}

fn find(ps: &[Projection], p: PlayerId) -> &Projection {
    ps.iter()
        .find(|x| x.player == p)
        .unwrap_or_else(|| panic!("no projection for {p:?}"))
}

fn adj_delta(p: &Projection, f: Factor) -> Option<f64> {
    p.adjustments
        .iter()
        .find(|a| a.factor == f)
        .map(|a| a.delta_fp)
}

// ---------------------------------------------------------------------------------------------
// Deterministic synthetic seasons
// ---------------------------------------------------------------------------------------------

/// Tiny deterministic PRNG (64-bit LCG, Knuth's constants).
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as u32
    }

    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u16, hi: u16) -> u16 {
        lo + (self.next() % u32::from(hi - lo + 1)) as u16
    }
}

/// A plausible box line around `minutes` (shot attempts and possessions vary, so pace is live).
fn random_stat(rng: &mut Lcg, minutes: u16) -> StatLine {
    let fga = rng.range(minutes / 4, minutes / 2);
    let fgm = rng.range(0, fga);
    let tpa = rng.range(0, fga / 2);
    let tpm = rng.range(0, tpa.min(fgm));
    let fta = rng.range(0, 8);
    let ftm = rng.range(0, fta);
    let oreb = rng.range(0, 3);
    let dreb = rng.range(0, 8);
    StatLine {
        minutes,
        pts: 2 * fgm + tpm + ftm,
        fgm,
        fga,
        tpm,
        tpa,
        ftm,
        fta,
        oreb,
        dreb,
        reb: oreb + dreb,
        ast: rng.range(0, 9),
        stl: rng.range(0, 3),
        blk: rng.range(0, 3),
        tov: rng.range(0, 5),
        pf: rng.range(0, 5),
        plus_minus: 0,
    }
}

const POSITIONS: [&str; 6] = ["PG", "SG", "SF", "PF", "C", "G"];

struct Season {
    lg: League,
    teams: Vec<TeamId>,
    /// Per team: six players, the first five start.
    rosters: Vec<Vec<PlayerId>>,
    /// Per round: its games.
    rounds: Vec<Vec<GameId>>,
}

/// `n_teams` (even) teams of six playing a circle-method round robin, one round per day.
/// Each player gets a DNP ~8% of the time; the first five start whenever they play.
fn season(n_teams: usize, n_rounds: usize, seed: u64) -> Season {
    let mut lg = League::new();
    let mut rng = Lcg(seed);
    let teams: Vec<TeamId> = (0..n_teams).map(|i| lg.team(&format!("T{i}"))).collect();
    let rosters: Vec<Vec<PlayerId>> = teams
        .iter()
        .enumerate()
        .map(|(i, &t)| {
            POSITIONS
                .iter()
                .enumerate()
                .map(|(j, pos)| lg.player(&format!("P{i}-{j}"), pos, t))
                .collect()
        })
        .collect();

    let mut order: Vec<usize> = (0..n_teams).collect();
    let mut rounds = Vec::new();
    for r in 0..n_rounds {
        let mut games = Vec::new();
        for i in 0..n_teams / 2 {
            let (a, b) = (order[i], order[n_teams - 1 - i]);
            let (home, away) = if r % 2 == 0 { (a, b) } else { (b, a) };
            let g = lg.game(teams[home], teams[away], &tip(24 * r as i64));
            for side in [home, away] {
                for (j, &p) in rosters[side].iter().enumerate() {
                    if rng.next() % 100 < 8 {
                        lg.dnp(g, p);
                        continue;
                    }
                    let minutes = if j < 5 {
                        rng.range(24, 38)
                    } else {
                        rng.range(8, 20)
                    };
                    lg.line_stats(g, p, random_stat(&mut rng, minutes));
                    if j < 5 {
                        lg.start(g, p);
                    }
                }
            }
            games.push(g);
        }
        order[1..].rotate_right(1);
        rounds.push(games);
    }
    Season {
        lg,
        teams,
        rosters,
        rounds,
    }
}

/// OUTs for a game in round `r`: one home and one away player, rotating through the roster.
fn season_outs(s: &Season, h: &History, g: GameId, r: usize) -> HashSet<PlayerId> {
    let game = h.game(g).unwrap();
    let roster = |t: TeamId| &s.rosters[s.teams.iter().position(|&x| x == t).unwrap()];
    outs(&[roster(game.home)[r % 6], roster(game.away)[(r + 2) % 6]])
}

// ---------------------------------------------------------------------------------------------
// Star out
// ---------------------------------------------------------------------------------------------

struct StarWorld {
    h: History,
    target: GameId,
    curry: PlayerId,
    poole: PlayerId,
    opp_pg: PlayerId,
}

/// A vs B, 30 games. Curry (PG, 34 min) misses the first 10, when Poole (SG, 24 min) scores
/// 30 FP instead of 24. Everyone else's rate never changes. Game 31 is the target.
fn star_world() -> StarWorld {
    let mut lg = League::new();
    let a = lg.team("GSW");
    let b = lg.team("BOS");
    let curry = lg.player("Curry", "PG", a);
    let poole = lg.player("Poole", "SG", a);
    let wiggins = lg.player("Wiggins", "SF", a);
    let looney = lg.player("Looney", "C", a);
    let opp_pg = lg.player("White", "PG", b);
    let opp_sf = lg.player("Tatum", "SF", b);
    let opp_c = lg.player("Horford", "C", b);
    for i in 0..30 {
        let (home, away) = if i % 2 == 0 { (a, b) } else { (b, a) };
        let g = lg.game(home, away, &tip(24 * i));
        if i < 10 {
            lg.dnp(g, curry);
            lg.line(g, poole, 24, 30);
        } else {
            lg.line(g, curry, 34, 40);
            lg.line(g, poole, 24, 24);
        }
        lg.line(g, wiggins, 30, 30);
        lg.line(g, looney, 28, 28);
        lg.line(g, opp_pg, 34, 34);
        lg.line(g, opp_sf, 32, 32);
        lg.line(g, opp_c, 30, 30);
    }
    let target = lg.game(a, b, &tip(24 * 30));
    StarWorld {
        h: lg.build(&ScoringSettings::espn_standard()),
        target,
        curry,
        poole,
        opp_pg,
    }
}

#[test]
fn star_out_bench_gets_bump_and_verdict() {
    // Proves: with Curry OUT, Poole's minutes outlook shows the bump and names Curry; every
    // projection's verdict/usual minutes agree with the pure functions; confidence never gates
    // the call; and with nobody OUT no one has a bump or freed minutes.
    let w = star_world();
    let params = ModelParams::default();
    let as_of = w.h.game(w.target).expect("target game").tip_at;
    let ps = project(&w.h, w.target, &outs(&[w.curry]), &params);
    let poole = find(&ps, w.poole);

    let m = &poole.minutes;
    assert!(m.expected > m.usual, "{m:?}");
    assert_eq!(m.bump, m.expected - m.usual >= 4.0, "{m:?}");
    assert!(
        m.freed_by
            .iter()
            .any(|&(o, mins)| o == w.curry && mins > 0.0),
        "{m:?}"
    );

    for p in &ps {
        assert_eq!(
            p.verdict,
            verdict(p.projected_fp, p.delta, &p.adjustments, &params.verdict)
        );
        let usual = baseline(&w.h, p.player, as_of, &params).unwrap().minutes;
        assert_eq!(p.minutes.usual, usual);
    }

    assert!(
        poole.delta >= 3.0,
        "the bench player should get a real bump, delta {}",
        poole.delta
    );
    {
        assert_eq!(poole.verdict.call, Call::Start);
        assert_eq!(poole.confidence, Confidence::Low);
    }

    let none = project(&w.h, w.target, &outs(&[]), &params);
    assert!(
        none.iter()
            .all(|p| !p.minutes.bump && p.minutes.freed_by.is_empty()),
        "{none:?}"
    );
}

#[test]
fn star_out_teammate_rises() {
    // Proves: with Curry OUT, the same-group teammate gets more minutes (named after Curry) and a
    // positive with/without usage bump, and ends up with the biggest delta on his team.
    let w = star_world();
    let params = ModelParams::default();
    let ps = project(&w.h, w.target, &outs(&[w.curry]), &params);
    let poole = find(&ps, w.poole);

    let minutes = poole
        .adjustments
        .iter()
        .find(|a| a.factor == Factor::Minutes)
        .expect("minutes adjustment");
    assert!(minutes.delta_fp > 0.0, "minutes: {minutes:?}");
    assert!(minutes.reason.contains("Curry"), "{}", minutes.reason);
    assert!(adj_delta(poole, Factor::Usage).unwrap() > 0.0, "{poole:?}");
    assert_eq!(poole.adjustments[0].factor, Factor::Minutes);

    let team_max = ps
        .iter()
        .filter(|p| p.team == poole.team)
        .map(|p| p.delta)
        .fold(f64::NEG_INFINITY, f64::max);
    assert_eq!(poole.delta, team_max, "{ps:#?}");
    assert!(
        (poole.projected_fp - (poole.baseline_fp + poole.delta)).abs() < 1e-9,
        "{poole:?}"
    );
    // Sorted by delta, descending.
    assert!(ps.windows(2).all(|w| w[0].delta >= w[1].delta), "{ps:#?}");
}

#[test]
fn outs_not_projected() {
    // Proves: OUT players (on either side) get no projection; everyone else in both rotations does.
    let w = star_world();
    let params = ModelParams::default();
    let ps = project(&w.h, w.target, &outs(&[w.curry, w.opp_pg]), &params);
    assert!(
        ps.iter()
            .all(|p| p.player != w.curry && p.player != w.opp_pg)
    );
    assert_eq!(ps.len(), 5, "{ps:#?}");
    assert!(ps.iter().all(|p| p.game == w.target));
}

#[test]
fn negligible_minutes_shift_omitted() {
    // Proves: a Minutes adjustment under 0.05 FP (it would read "+0.0") is omitted — and so not
    // counted — while a slightly larger one is kept. A fringe SF who played 1 minute in the last
    // 5 games is OUT, freeing 0.2 minutes: Wiggins (SF, double weight) gets 0.08 FP, Poole and
    // Looney under 0.04.
    let mut lg = League::new();
    let a = lg.team("GSW");
    let b = lg.team("BOS");
    let curry = lg.player("Curry", "PG", a);
    let poole = lg.player("Poole", "SG", a);
    let wiggins = lg.player("Wiggins", "SF", a);
    let looney = lg.player("Looney", "C", a);
    let fringe = lg.player("Fringe", "SF", a);
    let opp = lg.player("White", "PG", b);
    for i in 0..30 {
        let g = lg.game(a, b, &tip(24 * i));
        lg.line(g, curry, 34, 40);
        lg.line(g, poole, 24, 24);
        lg.line(g, wiggins, 30, 30);
        lg.line(g, looney, 28, 28);
        lg.line(g, opp, 34, 34);
        if i == 27 {
            lg.line(g, fringe, 1, 0);
        }
    }
    let target = lg.game(a, b, &tip(24 * 30));
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let ps = project(&h, target, &outs(&[fringe]), &params);

    for p in [poole, looney] {
        let p = find(&ps, p);
        assert_eq!(adj_delta(p, Factor::Minutes), None, "{p:?}");
        let sum: f64 = p.adjustments.iter().map(|a| a.delta_fp).sum();
        assert!((p.projected_fp - p.baseline_fp - sum).abs() < 1e-9, "{p:?}");
    }
    let w = find(&ps, wiggins);
    let m = w
        .adjustments
        .iter()
        .find(|a| a.factor == Factor::Minutes)
        .expect("Wiggins keeps his Minutes adjustment");
    assert!(m.reason.starts_with("+0.1: "), "{}", m.reason);
    assert!(m.reason.contains("Fringe"), "{}", m.reason);
}

// ---------------------------------------------------------------------------------------------
// Ablation
// ---------------------------------------------------------------------------------------------

#[test]
fn disabled_factor_skipped() {
    // Proves: disabling Dvp drops exactly the Dvp adjustment and moves projected_fp by exactly
    // its delta; every other adjustment is unchanged.
    // Team B's defense is soft on point guards: PGs score 1.5 FP/min against B, 1.0 otherwise.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let a_pg = lg.player("Apg", "PG", a);
    let a_c = lg.player("Acenter", "C", a);
    let b_pg = lg.player("Bpg", "PG", b);
    let c_pg = lg.player("Cpg", "PG", c);
    for i in 0..12 {
        let g = lg.game(a, b, &tip(72 * i));
        lg.line(g, a_pg, 30, 45);
        lg.line(g, a_c, 30, 30);
        lg.line(g, b_pg, 30, 30);
        let g = lg.game(c, b, &tip(72 * i + 24));
        lg.line(g, c_pg, 30, 45);
        lg.line(g, b_pg, 30, 30);
        let g = lg.game(a, c, &tip(72 * i + 48));
        lg.line(g, a_pg, 30, 30);
        lg.line(g, a_c, 30, 30);
        lg.line(g, c_pg, 30, 30);
    }
    let target = lg.game(a, b, &tip(72 * 12));
    let h = lg.build(&ScoringSettings::espn_standard());

    let on = ModelParams::default();
    let mut off = ModelParams::default();
    off.disabled.insert(Factor::Dvp);
    let with = project(&h, target, &HashSet::new(), &on);
    let without = project(&h, target, &HashSet::new(), &off);

    let pw = find(&with, a_pg);
    let dvp = adj_delta(pw, Factor::Dvp).expect("dvp adjustment");
    assert!(dvp > 0.5, "dvp {dvp}");
    assert!(pw.projected_fp > dvp, "clamp must not bite: {pw:?}");

    assert!(without.iter().all(|p| adj_delta(p, Factor::Dvp).is_none()));
    let po = find(&without, a_pg);
    assert!(
        (pw.projected_fp - po.projected_fp - dvp).abs() < 1e-9,
        "{} - {} != {dvp}",
        pw.projected_fp,
        po.projected_fp
    );
    let rest: Vec<_> = pw
        .adjustments
        .iter()
        .filter(|a| a.factor != Factor::Dvp)
        .collect();
    assert_eq!(rest, po.adjustments.iter().collect::<Vec<_>>());
}

// ---------------------------------------------------------------------------------------------
// Whole-season properties
// ---------------------------------------------------------------------------------------------

#[test]
fn all_finite() {
    // Proves: over a 30-team synthetic season with OUTs, every number is finite and no
    // projection is negative.
    let s = season(30, 22, 7);
    let h = s.lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let mut count = 0;
    for r in 18..22 {
        let tip_at = h.game(s.rounds[r][0]).unwrap().tip_at;
        let model = fit_opp_starter(&h, tip_at, &params);
        for &g in &s.rounds[r] {
            let o = season_outs(&s, &h, g, r);
            for p in project_game(&h, h.game(g).unwrap(), &o, &model, &params) {
                assert!(p.baseline_fp.is_finite(), "{p:?}");
                assert!(p.projected_fp.is_finite() && p.projected_fp >= 0.0, "{p:?}");
                assert!(p.delta.is_finite(), "{p:?}");
                assert!(
                    p.adjustments.iter().all(|a| a.delta_fp.is_finite()),
                    "{p:?}"
                );
                count += 1;
            }
        }
    }
    assert!(count > 500, "only {count} projections");
}

#[test]
fn reasons_have_numbers() {
    // Proves: every adjustment's reason starts with a signed number ("+2.4: ..." / "-0.3: ..."),
    // reads as plain English (no team ids or "FP/min"), and reports a `kept` share in [0, 1].
    let s = season(8, 24, 11);
    let h = s.lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let mut seen = HashSet::new();
    for r in 20..24 {
        for &g in &s.rounds[r] {
            let o = season_outs(&s, &h, g, r);
            for p in project(&h, g, &o, &params) {
                for a in &p.adjustments {
                    let mut chars = a.reason.chars();
                    let sign = chars.next();
                    assert!(matches!(sign, Some('+' | '-')), "{}", a.reason);
                    assert!(
                        chars.next().is_some_and(|c| c.is_ascii_digit()),
                        "{}",
                        a.reason
                    );
                    // Plain English: no raw team ids, no "FP/min" shorthand.
                    assert!(!a.reason.contains("team "), "team id in: {}", a.reason);
                    assert!(!a.reason.contains("FP/min"), "jargon in: {}", a.reason);
                    assert!(
                        (0.0..=1.0).contains(&a.kept),
                        "kept {} for {:?}",
                        a.kept,
                        a.factor
                    );
                    if a.factor == Factor::Minutes {
                        assert_eq!(a.kept, 1.0, "Minutes is never shrunk");
                        assert!(
                            !a.reason.starts_with("+0.0") && !a.reason.starts_with("-0.0"),
                            "negligible Minutes adjustment kept: {}",
                            a.reason
                        );
                    }
                    seen.insert(a.factor);
                }
            }
        }
    }
    // The season is rich enough to exercise every factor's reason.
    for f in Factor::ALL {
        assert!(seen.contains(&f), "{f:?} never fired");
    }
}

#[test]
fn no_leakage_end_to_end() {
    // Proves (Review Focus 1): adding games after g — including a trade that changes a
    // player's *current* `Player.team` — leaves g's projections bit-for-bit identical.
    let target_round = 20;
    let past = season(6, target_round + 1, 3);
    let mut future = season(6, 30, 3);

    // After the season, trade one of the target game's home starters to its away team and give
    // him lines there.
    let h_past = past.lg.build(&ScoringSettings::espn_standard());
    let target = past.rounds[target_round][0];
    let tg = h_past.game(target).unwrap().clone();
    let home_idx = past.teams.iter().position(|&t| t == tg.home).unwrap();
    let moved = past.rosters[home_idx][0];
    future.lg.trade(moved, tg.away);
    for i in 0..5 {
        let g = future.lg.game(tg.away, tg.home, &tip(24 * (40 + i)));
        future.lg.line(g, moved, 40, 90);
    }
    let h_future = future.lg.build(&ScoringSettings::espn_standard());
    assert_eq!(future.rounds[target_round][0], target);
    assert_eq!(h_future.player(moved).unwrap().team, Some(tg.away));

    let params = ModelParams::default();
    let o = season_outs(&past, &h_past, target, target_round);
    let a = project(&h_past, target, &o, &params);
    let b = project(&h_future, target, &o, &params);
    assert!(!a.is_empty());
    assert!(a.iter().any(|p| p.player == moved));
    assert_eq!(a, b);
}
