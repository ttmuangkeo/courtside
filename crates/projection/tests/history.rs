mod support;

use chrono::{DateTime, Utc};
use courtside_domain::{PlayerId, ScoringSettings, StatLine, TeamId};
use courtside_projection::stats::{ewma_weights, shrink};
use support::League;

fn t(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
}

fn scoring() -> ScoringSettings {
    ScoringSettings::espn_standard()
}

#[test]
fn player_log_is_as_of() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "PG", a);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    let g2 = lg.game(b, a, "2025-01-02T00:00:00Z");
    let g3 = lg.game(a, b, "2025-01-03T00:00:00Z");
    lg.line(g1, p, 30, 20);
    lg.line(g2, p, 30, 21);
    lg.line(g3, p, 30, 22);
    let h = lg.build(&scoring());

    let log = h.player_log(p, t("2025-01-02T00:00:00Z"));
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].game, g1);
    assert_eq!(h.player_log(p, t("2025-01-04T00:00:00Z")).len(), 3);
    assert!(h.player_log(p, t("2025-01-01T00:00:00Z")).is_empty());
    assert!(
        h.player_log(PlayerId(999), t("2025-02-01T00:00:00Z"))
            .is_empty()
    );
}

#[test]
fn dnp_kept_not_played() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "C", a);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.dnp(g1, p);
    let h = lg.build(&scoring());

    let log = h.player_log(p, t("2025-02-01T00:00:00Z"));
    assert_eq!(log.len(), 1);
    assert!(!log[0].played);
    assert_eq!(log[0].minutes, 0.0);
    assert_eq!(log[0].fp, 0.0);
}

#[test]
fn zero_minute_line_is_not_played() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "C", a);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.line_stats(
        g1,
        p,
        StatLine {
            fga: 2,
            ..support::stat(0, 3)
        },
    );
    let h = lg.build(&scoring());
    let pg = h.player_log(p, t("2025-02-01T00:00:00Z"))[0];
    assert!(!pg.played);
    assert_eq!(pg.minutes, 0.0);
    // Stats on a 0-minute line are kept: 3 pts - 2 fga = 1.
    assert_eq!(pg.fga, 2.0);
    assert_eq!(pg.fp, 1.0);
}

#[test]
fn fp_uses_scoring() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "SG", a);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.line_stats(
        g1,
        p,
        StatLine {
            minutes: 34,
            pts: 25,
            fgm: 9,
            fga: 18,
            tpm: 3,
            tpa: 7,
            ftm: 4,
            fta: 5,
            oreb: 1,
            dreb: 6,
            reb: 7,
            ast: 6,
            stl: 2,
            blk: 1,
            tov: 3,
            pf: 2,
            plus_minus: 5,
        },
    );
    let h = lg.build(&scoring());
    let pg = h.player_log(p, t("2025-02-01T00:00:00Z"))[0];
    assert_eq!(pg.fp, 52.0);
    assert_eq!(pg.minutes, 34.0);
    assert_eq!((pg.fga, pg.fta, pg.oreb, pg.tov), (18.0, 5.0, 1.0, 3.0));
    assert!(pg.played && pg.home && !pg.started);
    assert_eq!(pg.opponent, b);
    assert_eq!(pg.team, a);
}

#[test]
fn started_home_and_venue_flags() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "PF", b);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.line(g1, p, 30, 10);
    lg.start(g1, p);
    let h = lg.build(&scoring());
    let pg = h.player_log(p, t("2025-02-01T00:00:00Z"))[0];
    assert!(pg.started);
    assert!(!pg.home);
    assert_eq!(pg.opponent, a);
    assert_eq!(pg.venue, h.game(g1).unwrap().venue);
    assert_eq!(h.game_lines(g1).len(), 1);
}

#[test]
fn current_team_follows_trade() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let p = lg.player("P", "SF", a);
    let g1 = lg.game(a, c, "2025-01-01T00:00:00Z");
    lg.line(g1, p, 30, 10);
    lg.trade(p, b);
    let g2 = lg.game(b, c, "2025-01-02T00:00:00Z");
    lg.line(g2, p, 30, 10);
    let h = lg.build(&scoring());

    assert_eq!(h.current_team(p, t("2025-01-03T00:00:00Z")), Some(b));
    assert_eq!(h.current_team(p, t("2025-01-02T00:00:00Z")), Some(a));
    assert_eq!(h.current_team(p, t("2025-01-01T00:00:00Z")), None);
}

#[test]
fn team_games_and_games_in_are_sorted_and_half_open() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    // Created out of chronological order on purpose.
    let g_late = lg.game(a, b, "2025-01-03T00:00:00Z");
    let g_early = lg.game(a, c, "2025-01-01T00:00:00Z");
    let g_mid = lg.game(b, c, "2025-01-02T00:00:00Z");
    let h = lg.build(&scoring());

    let all = t("2025-02-01T00:00:00Z");
    assert_eq!(h.team_games(a, all), &[g_early, g_late]);
    assert_eq!(h.team_games(a, t("2025-01-03T00:00:00Z")), &[g_early]);
    assert_eq!(
        h.games_in(t("2025-01-01T00:00:00Z"), t("2025-01-03T00:00:00Z")),
        &[g_early, g_mid]
    );
    assert!(h.team_games(TeamId(99), all).is_empty());
}

#[test]
fn rotation_window() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let star = lg.player("Star", "PG", a);
    let ten_ago = lg.player("TenAgo", "SG", a);
    let eleven_ago = lg.player("ElevenAgo", "SF", a);
    let ghost = lg.player("DnpOnly", "C", a);
    let traded = lg.player("Traded", "PF", a);

    // 12 team games for A: g[0] oldest .. g[11] newest.
    let g: Vec<_> = (1..=12)
        .map(|d| lg.game(a, b, &format!("2025-01-{d:02}T00:00:00Z")))
        .collect();
    for &gid in &g {
        lg.line(gid, star, 30, 20);
    }
    lg.line(g[2], ten_ago, 20, 10); // 10th most recent game
    lg.line(g[1], eleven_ago, 20, 10); // 11th most recent game
    for &gid in &g {
        lg.dnp(gid, ghost);
    }
    lg.line(g[11], traded, 20, 10);
    lg.trade(traded, c);
    let g13 = lg.game(c, b, "2025-01-13T00:00:00Z");
    lg.line(g13, traded, 20, 10);

    let h = lg.build(&scoring());
    let before_trade = t("2025-01-13T00:00:00Z");
    let after_trade = t("2025-01-14T00:00:00Z");

    // Window of 10 reaches g[2] but not g[1]; the DNP-only player never qualifies.
    assert_eq!(
        h.rotation(a, before_trade, 10, 30),
        vec![star, ten_ago, traded]
    );
    assert_eq!(
        h.rotation(a, before_trade, 11, 30),
        vec![star, ten_ago, eleven_ago, traded]
    );
    // Once the trade is visible, the player leaves A's rotation and joins C's.
    assert_eq!(h.rotation(a, after_trade, 10, 30), vec![star, ten_ago]);
    assert_eq!(h.rotation(c, after_trade, 10, 30), vec![traded]);
    assert!(h.rotation(TeamId(99), after_trade, 10, 30).is_empty());
}

#[test]
fn future_game_invisible() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let c = lg.team("CCC");
    let p1 = lg.player("P1", "PG", a);
    let p2 = lg.player("P2", "C", a);
    let p3 = lg.player("P3", "SF", b);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    let g2 = lg.game(b, a, "2025-01-02T00:00:00Z");
    for gid in [g1, g2] {
        lg.line(gid, p1, 30, 20);
        lg.line(gid, p2, 20, 10);
        lg.line(gid, p3, 25, 15);
    }
    let without = lg.build(&scoring());

    // A game exactly at as_of: p3 appears on a third team (trade), p1 and p2 play.
    let as_of = t("2025-01-03T00:00:00Z");
    lg.trade(p3, c);
    let g3 = lg.game(a, c, "2025-01-03T00:00:00Z");
    lg.line(g3, p1, 40, 50);
    lg.line(g3, p2, 5, 5);
    lg.line(g3, p3, 30, 30);
    let with = lg.build(&scoring());

    for p in [p1, p2, p3] {
        assert_eq!(with.player_log(p, as_of), without.player_log(p, as_of));
        assert_eq!(with.current_team(p, as_of), without.current_team(p, as_of));
    }
    for tm in [a, b, c] {
        assert_eq!(with.team_games(tm, as_of), without.team_games(tm, as_of));
        assert_eq!(
            with.rotation(tm, as_of, 10, 30),
            without.rotation(tm, as_of, 10, 30)
        );
    }
    assert_eq!(with.current_team(p3, as_of), Some(b));
    // The extra game is visible the instant after as_of.
    assert_eq!(with.current_team(p3, t("2025-01-03T00:00:01Z")), Some(c));
    assert_eq!(with.player_log(p1, t("2025-01-03T00:00:01Z")).len(), 3);
}

#[test]
fn unknown_game_lines_and_non_final_games_are_dropped() {
    use courtside_domain::{BoxScoreLine, GameId, GameStatus};
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let p = lg.player("P", "G", a);
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.line(g1, p, 30, 10);
    let mut games = vec![];
    let mut lines = vec![];
    // Rebuild by hand to inject a scheduled game and an orphan line.
    let h0 = lg.build(&scoring());
    let mut sched = h0.game(g1).unwrap().clone();
    sched.id = GameId(77);
    sched.status = GameStatus::Scheduled;
    sched.tip_at = t("2025-01-05T00:00:00Z");
    games.push(h0.game(g1).unwrap().clone());
    games.push(sched);
    for id in [g1, GameId(77), GameId(404)] {
        lines.push(BoxScoreLine {
            game: id,
            player: p,
            team: a,
            started: false,
            dnp: None,
            stats: None,
        });
    }
    let h = courtside_projection::History::build(games, lines, vec![], &scoring());
    let far = t("2026-01-01T00:00:00Z");
    assert_eq!(h.player_log(p, far).len(), 1);
    assert_eq!(h.team_games(a, far), &[g1]);
    // A line whose team is neither home nor away in the game is dropped, not given an opponent.
    let off_game = BoxScoreLine {
        game: g1,
        player: p,
        team: TeamId(999),
        started: false,
        dnp: None,
        stats: None,
    };
    let h2 = courtside_projection::History::build(
        vec![h0.game(g1).unwrap().clone()],
        vec![off_game],
        vec![],
        &scoring(),
    );
    assert!(h2.player_log(p, far).is_empty());
    assert!(h2.game_lines(g1).is_empty());
    assert!(h.game(GameId(77)).is_some());
    assert!(h.game(GameId(404)).is_none());
}

#[test]
fn group_from_player_position() {
    use courtside_domain::PosGroup;
    let mut lg = League::new();
    let a = lg.team("AAA");
    let p = lg.player("P", "PF", a);
    let h = lg.build(&scoring());
    assert_eq!(h.group(p), Some(PosGroup::F));
    assert_eq!(h.group(PlayerId(999)), None);
    assert_eq!(h.player(p).unwrap().name, "P");
}

#[test]
fn shrink_values() {
    assert_eq!(shrink(1.0, 10, 10.0), 0.5);
    assert_eq!(shrink(1.0, 0, 20.0), 0.0);
    assert_eq!(ewma_weights(3, 1.0), vec![1.0, 0.5, 0.25]);
    assert!(ewma_weights(0, 1.0).is_empty());
    assert_eq!(shrink(1.0, 0, 0.0), 0.0);
}

#[test]
fn ratio_values() {
    use courtside_projection::stats::ratio;
    assert_eq!(ratio(1.0, 2.0), Some(0.5));
    assert_eq!(ratio(1.0, 0.0), None);
    assert_eq!(ratio(1.0, -1.0), None);
    assert_eq!(ratio(1.0, f64::NAN), None);
    assert_eq!(ratio(f64::NAN, 1.0), None);
}

#[test]
fn rotation_ignores_lines_played_for_the_other_team() {
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let regular = lg.player("Regular", "PG", a);
    let newcomer = lg.player("Newcomer", "SG", b);

    // Newcomer plays for B against A, is traded to A, then only DNPs for A.
    let g1 = lg.game(a, b, "2025-01-01T00:00:00Z");
    lg.line(g1, regular, 30, 20);
    lg.line(g1, newcomer, 30, 20);
    lg.trade(newcomer, a);
    let g2 = lg.game(a, b, "2025-01-02T00:00:00Z");
    lg.line(g2, regular, 30, 20);
    lg.dnp(g2, newcomer);
    let h = lg.build(&scoring());

    let as_of = t("2025-01-03T00:00:00Z");
    assert_eq!(h.current_team(newcomer, as_of), Some(a));
    assert_eq!(h.rotation(a, as_of, 10, 30), vec![regular]);
}

#[test]
fn rotation_ignores_stale_team_games() {
    // Proves the recency rule: a team game older than `max_age_days` before `as_of` doesn't put
    // anyone in the rotation, even inside the game-count window. So a season opener (after a
    // months-long offseason) has an empty rotation instead of last season's roster.
    let mut lg = League::new();
    let a = lg.team("AAA");
    let b = lg.team("BBB");
    let old = lg.player("LastSeason", "PG", a);
    let fresh = lg.player("ThisMonth", "SG", a);
    let g_old = lg.game(a, b, "2025-04-10T00:00:00Z");
    lg.line(g_old, old, 30, 20);
    let g_new = lg.game(a, b, "2025-10-22T00:00:00Z");
    lg.line(g_new, fresh, 30, 20);
    let h = lg.build(&scoring());

    // Opening night: April is ~195 days back, so nobody qualifies.
    assert!(h.rotation(a, t("2025-10-22T00:00:00Z"), 10, 30).is_empty());
    // Second game: only the opener's players.
    assert_eq!(
        h.rotation(a, t("2025-10-24T00:00:00Z"), 10, 30),
        vec![fresh]
    );
    // The cut is inclusive at exactly max_age_days.
    assert_eq!(h.rotation(a, t("2025-05-10T00:00:00Z"), 10, 30), vec![old]);
    assert!(h.rotation(a, t("2025-05-10T00:00:01Z"), 10, 30).is_empty());
}
