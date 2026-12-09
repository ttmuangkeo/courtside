mod support;

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use courtside_domain::{GameId, PlayerId, ScoringSettings, TeamId};
use courtside_projection::baseline::baseline;
use courtside_projection::minutes::expected_minutes;
use courtside_projection::params::ModelParams;
use courtside_projection::stats::ewma_weights;
use support::League;

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

/// The day after the last of up to 10 January games, so every game is inside the rotation's
/// age cut.
fn as_of() -> DateTime<Utc> {
    t("2025-01-11T00:00:00Z")
}

/// `n` consecutive games between `a` (home) and `b`, one per day in January 2025.
fn games(lg: &mut League, a: TeamId, b: TeamId, n: usize) -> Vec<GameId> {
    (0..n)
        .map(|i| lg.game(a, b, &format!("2025-01-{:02}T00:00:00Z", i + 1)))
        .collect()
}

fn outs(ids: &[PlayerId]) -> HashSet<PlayerId> {
    ids.iter().copied().collect()
}

#[test]
fn baseline_ratio_of_sums() {
    // Proves rate is a ratio of weighted sums (not a mean of per-game rates).
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "PG", a);
    let gs = games(&mut lg, a, b, 2);
    lg.line(gs[0], p, 30, 30);
    lg.line(gs[1], p, 10, 20);
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams {
        min_games: 2,
        ..ModelParams::default()
    };

    let bl = baseline(&h, p, as_of(), &params).expect("baseline");
    let w = ewma_weights(2, params.half_life_games);
    // index 0 = most recent game (10 min, 20 fp)
    let rate = (w[0] * 20.0 + w[1] * 30.0) / (w[0] * 10.0 + w[1] * 30.0);
    let minutes = (w[0] * 10.0 + w[1] * 30.0) / (w[0] + w[1]);
    assert!((bl.rate - rate).abs() < 1e-9);
    assert!((bl.minutes - minutes).abs() < 1e-9);
    assert_eq!(bl.games, 2);
}

#[test]
fn baseline_needs_min_games() {
    // Proves fewer than min_games played games yields no baseline.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "PG", a);
    let gs = games(&mut lg, a, b, 2);
    lg.line(gs[0], p, 30, 30);
    lg.line(gs[1], p, 30, 30);
    let h = lg.build(&ScoringSettings::espn_standard());

    assert!(baseline(&h, p, as_of(), &ModelParams::default()).is_none());
}

#[test]
fn baseline_ignores_dnp() {
    // Proves DNP games neither count toward min_games nor dilute the baseline.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "PG", a);
    let gs = games(&mut lg, a, b, 5);
    lg.line(gs[0], p, 20, 20);
    lg.dnp(gs[1], p);
    lg.line(gs[2], p, 20, 20);
    lg.dnp(gs[3], p);
    lg.line(gs[4], p, 20, 20);
    let h = lg.build(&ScoringSettings::espn_standard());

    let bl = baseline(&h, p, as_of(), &ModelParams::default()).expect("baseline");
    assert_eq!(bl.games, 3);
    assert!((bl.rate - 1.0).abs() < 1e-9);
    assert!((bl.minutes - 20.0).abs() < 1e-9);
}

#[test]
fn out_starter_minutes_go_mostly_to_same_group() {
    // Proves same-position-group players receive freed minutes at the affinity ratio (2:1).
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let out = lg.player("OutG", "PG", a);
    let g = lg.player("G", "SG", a);
    let f = lg.player("F", "PF", a);
    for gm in games(&mut lg, a, b, 5) {
        lg.line(gm, out, 30, 30);
        lg.line(gm, g, 15, 15);
        lg.line(gm, f, 15, 15);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();

    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &params);
    let gain_g = plan.expected[&g] - 15.0;
    let gain_f = plan.expected[&f] - 15.0;
    assert!((gain_g - 20.0).abs() < 1e-9, "gain_g = {gain_g}");
    assert!((gain_f - 10.0).abs() < 1e-9, "gain_f = {gain_f}");
    assert!((gain_g / gain_f - 2.0).abs() < 1e-9);
    assert!((plan.redistributed - 30.0).abs() < 1e-9);
    assert_eq!(plan.sources.len(), 1);
    assert_eq!(plan.sources[0].0, out);
    assert!((plan.sources[0].1 - 30.0).abs() < 1e-9);
    assert!(!plan.expected.contains_key(&out));
}

#[test]
fn long_term_out_frees_nothing() {
    // Proves a player who missed the team's last 5 games frees no minutes.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let out = lg.player("Out", "PG", a);
    let other = lg.player("Other", "SG", a);
    let gs = games(&mut lg, a, b, 10);
    for (i, &gm) in gs.iter().enumerate() {
        if i < 5 {
            lg.line(gm, out, 30, 30);
        } else {
            lg.dnp(gm, out);
        }
        lg.line(gm, other, 20, 20);
    }
    let h = lg.build(&ScoringSettings::espn_standard());

    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &ModelParams::default());
    assert_eq!(plan.redistributed, 0.0);
    assert!(plan.sources.is_empty());
    let base = baseline(&h, other, as_of(), &ModelParams::default()).unwrap();
    assert_eq!(plan.expected[&other], base.minutes);
}

#[test]
fn cap_and_conserve() {
    // Proves water-filling caps at max_minutes, spreads the remainder, and conserves minutes.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let out = lg.player("Out", "PG", a);
    let big = lg.player("Big", "SG", a);
    let s1 = lg.player("S1", "SG", a);
    let s2 = lg.player("S2", "SG", a);
    for gm in games(&mut lg, a, b, 5) {
        lg.line(gm, out, 30, 30);
        lg.line(gm, big, 38, 38);
        lg.line(gm, s1, 10, 10);
        lg.line(gm, s2, 10, 10);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();

    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &params);
    assert_eq!(plan.expected[&big], 40.0);
    assert!(plan.expected.values().all(|&m| m <= 40.0));

    let total: f64 = [big, s1, s2]
        .iter()
        .map(|&p| plan.expected[&p] - baseline(&h, p, as_of(), &params).unwrap().minutes)
        .sum();
    assert!((total - 30.0).abs() < 1e-9, "total shares = {total}");
    assert!((plan.redistributed - 30.0).abs() < 1e-9);
    // The 28 minutes left after capping Big are split evenly between the two equal reserves.
    assert!((plan.expected[&s1] - 24.0).abs() < 1e-9);
    assert!((plan.expected[&s2] - 24.0).abs() < 1e-9);
}

#[test]
fn cap_never_reduces_and_leftover_not_handed_out() {
    // Proves two cap edge cases: (1) a player whose baseline is already above max_minutes keeps
    // exactly his baseline (never reduced, no share); (2) when every available player hits the
    // cap, the leftover is not handed out: `redistributed` is less than the freed minutes and
    // equals the room actually filled, while `sources` still lists the OUT player's full freed
    // minutes.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let out = lg.player("Out", "PG", a);
    let hi = lg.player("Hi", "SG", a);
    let s1 = lg.player("S1", "SF", a);
    for gm in games(&mut lg, a, b, 5) {
        lg.line(gm, out, 30, 30);
        lg.line(gm, hi, 42, 42);
        lg.line(gm, s1, 35, 35);
    }
    let h = lg.build(&ScoringSettings::espn_standard());
    let params = ModelParams::default();
    let hi_base = baseline(&h, hi, as_of(), &params).unwrap().minutes;
    let s1_base = baseline(&h, s1, as_of(), &params).unwrap().minutes;
    assert!(hi_base > params.max_minutes);

    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &params);
    // (1) Above the cap: exactly his baseline, not pulled down to max_minutes.
    assert_eq!(plan.expected[&hi], hi_base);
    // (2) S1 fills to the cap; nobody else has room, so the rest of the 30 freed is dropped.
    assert_eq!(plan.expected[&s1], params.max_minutes);
    let room = params.max_minutes - s1_base;
    assert!(plan.redistributed < 30.0);
    assert!(
        (plan.redistributed - room).abs() < 1e-9,
        "redistributed = {}, room = {room}",
        plan.redistributed
    );
    assert_eq!(plan.sources.len(), 1);
    assert_eq!(plan.sources[0].0, out);
    assert!((plan.sources[0].1 - 30.0).abs() < 1e-9);
}

#[test]
fn redistribution_stops_at_the_team_minute_budget() {
    // Proves the budget rule: OUT players free at most `team_minutes − Σ available baselines`.
    // Ten forwards average 23 minutes (230 between them) and a guard who averaged 30 is OUT:
    // only the 10 minutes missing from a 240-minute game are handed out (1 each), not his 30.
    // With an 11th forward the available players already fill 240+, so nothing is handed out:
    // that is a deep-bench absence, which the baselines already reflect.
    let build = |extra_forward: bool| {
        let mut lg = League::new();
        let a = lg.team("AAA");
        let b = lg.team("BBB");
        let out = lg.player("OutG", "PG", a);
        let n = if extra_forward { 11 } else { 10 };
        let fs: Vec<_> = (0..n)
            .map(|i| lg.player(&format!("F{i}"), "SF", a))
            .collect();
        for gm in games(&mut lg, a, b, 5) {
            lg.line(gm, out, 30, 30);
            for &f in &fs {
                lg.line(gm, f, 23, 23);
            }
        }
        (lg.build(&ScoringSettings::espn_standard()), a, out, fs)
    };
    let params = ModelParams::default();
    assert_eq!(params.team_minutes, 240.0);

    let (h, a, out, fs) = build(false);
    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &params);
    assert!((plan.redistributed - 10.0).abs() < 1e-9, "{plan:?}");
    for f in &fs {
        assert!((plan.expected[f] - 24.0).abs() < 1e-9, "{plan:?}");
    }
    // The reason still names the OUT player with his usual minutes.
    assert_eq!(plan.sources.len(), 1);
    assert!((plan.sources[0].1 - 30.0).abs() < 1e-9);

    let (h, a, out, fs) = build(true);
    let plan = expected_minutes(&h, a, as_of(), &outs(&[out]), &params);
    assert_eq!(plan.redistributed, 0.0, "{plan:?}");
    assert!(plan.sources.is_empty(), "{plan:?}");
    assert!(fs.iter().all(|f| (plan.expected[f] - 23.0).abs() < 1e-9));
}

#[test]
fn budget_scales_every_source_by_the_same_share() {
    // Proves the scale is shared: two OUT guards who averaged 30 and 10 minutes, eight
    // forwards at 25 (200 of 240). The gap is 40 of 40 freed, so all of it goes out; shrink the
    // gap to 20 (a ninth forward at 20) and each source frees half of his minutes (15 + 5).
    let build = |ninth: bool| {
        let mut lg = League::new();
        let a = lg.team("AAA");
        let b = lg.team("BBB");
        let g1 = lg.player("G1", "PG", a);
        let g2 = lg.player("G2", "SG", a);
        let fs: Vec<_> = (0..8)
            .map(|i| lg.player(&format!("F{i}"), "SF", a))
            .collect();
        let f9 = lg.player("F9", "PF", a);
        for gm in games(&mut lg, a, b, 5) {
            lg.line(gm, g1, 30, 30);
            lg.line(gm, g2, 10, 10);
            for &f in &fs {
                lg.line(gm, f, 25, 25);
            }
            if ninth {
                lg.line(gm, f9, 20, 20);
            }
        }
        (lg.build(&ScoringSettings::espn_standard()), a, g1, g2)
    };
    let params = ModelParams::default();

    let (h, a, g1, g2) = build(false);
    let plan = expected_minutes(&h, a, as_of(), &outs(&[g1, g2]), &params);
    assert!((plan.redistributed - 40.0).abs() < 1e-9, "{plan:?}");

    let (h, a, g1, g2) = build(true);
    let plan = expected_minutes(&h, a, as_of(), &outs(&[g1, g2]), &params);
    assert!((plan.redistributed - 20.0).abs() < 1e-9, "{plan:?}");
    // Sources keep the usual minutes (for the reason text), not the scaled share.
    assert_eq!(plan.sources, vec![(g1, 30.0), (g2, 10.0)]);
}
