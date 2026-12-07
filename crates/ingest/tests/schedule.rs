//! `due_polls` is pure, so every rule is checked with fixed times and no I/O.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, Utc};
use courtside_domain::{Game, GameId, GameStatus, TeamId};
use courtside_espn::Endpoint;
use courtside_ingest::due_polls;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

fn game(id: i64, tip: &str, status: GameStatus) -> Game {
    Game {
        id: GameId(id),
        tip_at: t(tip),
        home: TeamId(1),
        away: TeamId(2),
        venue: None,
        status,
    }
}

fn summary(id: i64) -> Endpoint {
    Endpoint::Summary { game: GameId(id) }
}

fn due(now: &str, games: &[Game], needs: &[i64], last: &[(Endpoint, &str)]) -> Vec<Endpoint> {
    let needs: HashSet<GameId> = needs.iter().copied().map(GameId).collect();
    let last: HashMap<Endpoint, DateTime<Utc>> =
        last.iter().map(|(e, s)| (e.clone(), t(s))).collect();
    due_polls(t(now), games, &needs, &last)
}

#[test]
fn fresh_start_polls_scoreboard_and_injuries() {
    let polls = due("2026-12-06T15:00:00Z", &[], &[], &[]);
    assert!(polls.contains(&Endpoint::Scoreboard {
        date: d(2026, 12, 6)
    }));
    assert!(polls.contains(&Endpoint::Injuries));
}

#[test]
fn scoreboard_every_15_minutes() {
    let sb = Endpoint::Scoreboard {
        date: d(2026, 12, 6),
    };
    let last = [(sb.clone(), "2026-12-06T15:00:00Z")];
    assert!(!due("2026-12-06T15:14:59Z", &[], &[], &last).contains(&sb));
    assert!(due("2026-12-06T15:15:00Z", &[], &[], &last).contains(&sb));
}

#[test]
fn summary_window() {
    let g = [game(1, "2026-12-07T02:00:00Z", GameStatus::Scheduled)];
    assert!(!due("2026-12-07T00:20:00Z", &g, &[], &[]).contains(&summary(1)));
    assert!(due("2026-12-07T00:31:00Z", &g, &[], &[]).contains(&summary(1)));
    assert!(!due("2026-12-07T08:01:00Z", &g, &[], &[]).contains(&summary(1)));
}

#[test]
fn summary_respects_60s() {
    let g = [game(1, "2026-12-07T02:00:00Z", GameStatus::InProgress)];
    let last = [(summary(1), "2026-12-07T01:00:00Z")];
    assert!(!due("2026-12-07T01:00:30Z", &g, &[], &last).contains(&summary(1)));
    assert!(due("2026-12-07T01:01:00Z", &g, &[], &last).contains(&summary(1)));
}

#[test]
fn postponed_game_not_polled() {
    let g = [game(1, "2026-12-07T02:00:00Z", GameStatus::Postponed)];
    let polls = due("2026-12-07T02:30:00Z", &g, &[], &[]);
    assert!(!polls.contains(&summary(1)));
}

#[test]
fn final_game_polled_once_for_box() {
    let g = [game(1, "2026-12-07T02:00:00Z", GameStatus::Final)];
    assert!(due("2026-12-07T05:00:00Z", &g, &[1], &[]).contains(&summary(1)));
    assert!(!due("2026-12-07T05:00:00Z", &g, &[], &[]).contains(&summary(1)));
    // Still subject to the 60 s spacing while waiting for the box.
    let last = [(summary(1), "2026-12-07T05:00:00Z")];
    assert!(!due("2026-12-07T05:00:30Z", &g, &[1], &last).contains(&summary(1)));
}

#[test]
fn final_game_needing_box_is_polled_outside_the_window() {
    // 12 h after tip: well past tip + 6 h, but the final box is still owed.
    let g = [game(1, "2026-12-06T20:00:00Z", GameStatus::Final)];
    assert!(due("2026-12-07T08:00:00Z", &g, &[1], &[]).contains(&summary(1)));
}

#[test]
fn late_game_keeps_yesterday_scoreboard() {
    // 00:30 ET on Dec 7; the Dec 6 game is still in progress.
    let g = [game(1, "2026-12-07T03:00:00Z", GameStatus::InProgress)];
    let polls = due("2026-12-07T05:30:00Z", &g, &[], &[]);
    assert!(polls.contains(&Endpoint::Scoreboard {
        date: d(2026, 12, 7)
    }));
    assert!(polls.contains(&Endpoint::Scoreboard {
        date: d(2026, 12, 6)
    }));
}

#[test]
fn yesterday_scoreboard_dropped_once_all_yesterday_games_settled() {
    let g = [
        game(1, "2026-12-07T03:00:00Z", GameStatus::Final),
        game(2, "2026-12-07T01:00:00Z", GameStatus::Postponed),
    ];
    // Already polled once (a never-polled yesterday is due on cold start).
    let last = [(
        Endpoint::Scoreboard {
            date: d(2026, 12, 6),
        },
        "2026-12-07T00:00:00Z",
    )];
    let polls = due("2026-12-07T05:30:00Z", &g, &[], &last);
    assert!(!polls.contains(&Endpoint::Scoreboard {
        date: d(2026, 12, 6)
    }));
    // With no yesterday games at all it is not polled either.
    let polls = due("2026-12-07T05:30:00Z", &[], &[], &last);
    assert!(!polls.contains(&Endpoint::Scoreboard {
        date: d(2026, 12, 6)
    }));
}

#[test]
fn injuries_slow_when_no_live_games() {
    let g = [game(1, "2026-12-06T20:00:00Z", GameStatus::Final)];
    let now = t("2026-12-07T05:00:00Z");
    let ago = |m: i64| (now - Duration::minutes(m)).to_rfc3339();
    let at = |m: i64| [(Endpoint::Injuries, ago(m))];
    let run = |m: i64| {
        let l = at(m);
        let l: Vec<(Endpoint, &str)> = l.iter().map(|(e, s)| (e.clone(), s.as_str())).collect();
        due("2026-12-07T05:00:00Z", &g, &[], &l)
    };
    assert!(!run(10).contains(&Endpoint::Injuries));
    assert!(run(61).contains(&Endpoint::Injuries));
}

#[test]
fn injuries_fast_when_a_game_is_pending() {
    let g = [game(1, "2026-12-07T02:00:00Z", GameStatus::Scheduled)];
    let last = [(Endpoint::Injuries, "2026-12-06T23:54:00Z")];
    assert!(due("2026-12-07T00:00:00Z", &g, &[], &last).contains(&Endpoint::Injuries));
    let last = [(Endpoint::Injuries, "2026-12-06T23:56:00Z")];
    assert!(!due("2026-12-07T00:00:00Z", &g, &[], &last).contains(&Endpoint::Injuries));
}

#[test]
fn cold_start_polls_yesterday_scoreboard_even_with_no_stored_games() {
    // 05:30 UTC Dec 7 = 00:30 ET Dec 7: yesterday is Dec 6, whose late games
    // an empty DB cannot know about yet.
    let now = "2026-12-07T05:30:00Z";
    let yesterday = Endpoint::Scoreboard {
        date: d(2026, 12, 6),
    };
    assert!(due(now, &[], &[], &[]).contains(&yesterday));
    // Once polled, an empty/settled yesterday is left alone.
    let last = [(yesterday.clone(), "2026-12-07T05:29:00Z")];
    assert!(!due(now, &[], &[], &last).contains(&yesterday));
}
