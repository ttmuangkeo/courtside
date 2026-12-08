//! `GET /api/teams/{id}` and `GET /api/players/{id}` against Postgres.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Duration, Utc};
use courtside_api::router_with_clock;
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    ScoringSettings, StatLine, Team, TeamId,
};
use courtside_store::Store;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

const T1: TeamId = TeamId(1);
const T2: TeamId = TeamId(2);
const T3: TeamId = TeamId(3);
/// Finals 1..=12: team 1 hosts team 2, one per day from Nov 20 (00:30Z).
const SERIES: i64 = 12;
/// Final 13 (Dec 3): team 3 hosts team 2; player 102, traded, plays for team 3.
const TRADE_GAME: i64 = 13;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn now() -> DateTime<Utc> {
    t("2026-12-07T20:00:00Z")
}

async fn get(store: Store, path: &str) -> (StatusCode, Value) {
    let now = now();
    let res = router_with_clock(store, Arc::new(move || now))
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

fn zero(pts: u16, reb: u16, ast: u16) -> StatLine {
    StatLine {
        minutes: 30,
        pts,
        fgm: 0,
        fga: 0,
        tpm: 0,
        tpa: 0,
        ftm: 0,
        fta: 0,
        oreb: 0,
        dreb: 0,
        reb,
        ast,
        stl: 0,
        blk: 0,
        tov: 0,
        pf: 0,
        plus_minus: 0,
    }
}

fn line(game: i64, player: i64, team: TeamId, stats: Option<StatLine>) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team,
        started: stats.is_some(),
        dnp: stats.is_none().then(|| "COACH'S DECISION".to_string()),
        stats,
    }
}

fn game(id: i64, home: TeamId, away: TeamId, tip: DateTime<Utc>, status: GameStatus) -> Game {
    Game {
        id: GameId(id),
        tip_at: tip,
        home,
        away,
        venue: None,
        status,
    }
}

fn report(player: i64, status: InjuryStatus, comment: &str) -> InjuryReport {
    InjuryReport {
        player: PlayerId(player),
        team: None,
        status,
        comment: Some(comment.into()),
    }
}

/// Players: 101 (team 1, plays every series game; game 12 is 20 pts / 10 reb /
/// 5 ast), 102 (team 1 early, then traded to team 3), 103 (team 1, no games,
/// Out), 104 (team 1, no games, Active), 201 (team 2), 301 (team 1, only DNP
/// lines, Out). Team 1 wins the even-numbered series games and loses the odd
/// ones; the trade game is the 13th final.
async fn seed(store: &Store) {
    let team = |id: TeamId, abbr: &str| Team {
        id,
        abbreviation: abbr.into(),
        name: format!("Team {abbr}"),
    };
    store
        .upsert_teams(&[team(T1, "ONE"), team(T2, "TWO"), team(T3, "THR")])
        .await
        .unwrap();
    let player = |id: i64, name: &str, team: TeamId| Player {
        id: PlayerId(id),
        name: name.into(),
        position: Position::from_espn("PG"),
        team: Some(team),
    };
    store
        .upsert_players(&[
            player(101, "Alpha", T1),
            player(102, "Bravo", T1),
            player(103, "Charlie", T1),
            player(104, "Delta", T1),
            player(201, "Echo", T2),
            player(301, "Fox", T1),
        ])
        .await
        .unwrap();

    let first = t("2026-11-20T00:30:00Z");
    let mut games: Vec<Game> = (1..=SERIES)
        .map(|i| game(i, T1, T2, first + Duration::days(i - 1), GameStatus::Final))
        .collect();
    games.push(game(
        TRADE_GAME,
        T3,
        T2,
        t("2026-12-03T00:30:00Z"),
        GameStatus::Final,
    ));
    store.upsert_games(&games).await.unwrap();

    let mut lines = Vec::new();
    for i in 1..=SERIES {
        let stats = match i {
            12 => zero(20, 10, 5),
            _ if i % 2 == 0 => zero(30, 3, 3),
            _ => zero(10, 3, 3),
        };
        lines.push(line(i, 101, T1, Some(stats)));
        lines.push(line(i, 201, T2, Some(zero(15, 3, 3))));
        if i <= 6 {
            lines.push(line(i, 102, T1, None));
        }
        if i <= 2 {
            lines.push(line(i, 301, T1, None));
        }
    }
    lines.push(line(TRADE_GAME, 102, T3, Some(zero(12, 4, 1))));
    lines.push(line(TRADE_GAME, 201, T2, Some(zero(9, 3, 3))));
    store.upsert_box_lines(&lines).await.unwrap();
    for g in &games {
        store
            .mark_final_box(g.id, g.tip_at + Duration::hours(3))
            .await
            .unwrap();
    }

    let apply = |reports: Vec<InjuryReport>, at: &str| {
        let at = t(at);
        async move { store.apply_injuries(&reports, at, false).await.unwrap() }
    };
    apply(
        vec![report(101, InjuryStatus::Questionable, "Wrist")],
        "2026-11-30T12:00:00Z",
    )
    .await;
    apply(
        vec![
            report(101, InjuryStatus::Out, "Wrist surgery"),
            report(103, InjuryStatus::Out, "Knee"),
            report(104, InjuryStatus::Active, "Cleared"),
            report(301, InjuryStatus::Out, "Illness"),
        ],
        "2026-12-06T12:00:00Z",
    )
    .await;
}

#[sqlx::test(migrations = "../store/migrations")]
async fn team_page_roster_and_recent(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;

    let (status, v) = get(store.clone(), "/api/teams/1").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["team"]["abbreviation"], "ONE");

    // 102 was traded to team 3; 103/104/301 are on team 1 via their injury row.
    let roster = v["roster"].as_array().unwrap();
    let names: Vec<&str> = roster
        .iter()
        .map(|r| r["player"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha", "Charlie", "Delta", "Fox"]);
    let injury_of =
        |name: &str| roster.iter().find(|r| r["player"]["name"] == name).unwrap()["injury"].clone();
    assert_eq!(injury_of("Alpha")["status"], "Out");
    assert_eq!(injury_of("Alpha")["comment"], "Wrist surgery");
    assert_eq!(injury_of("Charlie")["status"], "Out");
    assert_eq!(injury_of("Delta"), Value::Null);
    assert_eq!(roster[0]["player"]["position"], "PG");

    let (_, three) = get(store.clone(), "/api/teams/3").await;
    assert_eq!(three["roster"][0]["player"]["name"], "Bravo");

    // Last 10 finals, newest first: games 12 down to 3.
    let recent = v["recent"].as_array().unwrap();
    let ids: Vec<i64> = recent
        .iter()
        .map(|g| g["game_id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, (3..=12).rev().collect::<Vec<_>>());
    for g in recent {
        let (mine, theirs) = (
            g["team_score"].as_u64().unwrap(),
            g["opp_score"].as_u64().unwrap(),
        );
        assert_eq!(g["result"], if mine > theirs { "W" } else { "L" });
        assert_eq!(g["home"], true);
        assert_eq!(g["opponent"]["abbreviation"], "TWO");
    }
    // Game 12: 20 vs 15 is a win; game 11: 10 vs 15 a loss.
    assert_eq!(recent[0]["result"], "W");
    assert_eq!(recent[0]["team_score"], 20);
    assert_eq!(recent[0]["opp_score"], 15);
    assert_eq!(recent[0]["date"], "2026-11-30");
    assert_eq!(recent[1]["result"], "L");

    // Team 2 sees the same games from the away side.
    let (_, two) = get(store, "/api/teams/2").await;
    assert_eq!(two["recent"][0]["game_id"], 13);
    assert_eq!(two["recent"][0]["home"], false);
    assert_eq!(two["recent"][0]["opponent"]["abbreviation"], "THR");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn player_page_log_fp_and_injuries(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;

    let (status, v) = get(store, "/api/players/101").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["player"]["name"], "Alpha");
    assert_eq!(v["team"]["abbreviation"], "ONE");
    assert_eq!(v["injury"]["status"], "Out");

    let history = v["injury_history"].as_array().unwrap();
    let statuses: Vec<&str> = history
        .iter()
        .map(|h| h["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["Out", "Questionable"]);
    assert!(history[0]["observed_at"].is_string());

    let log = v["log"].as_array().unwrap();
    assert_eq!(log.len(), 12);
    let latest = &log[0];
    assert_eq!(latest["game_id"], 12);
    assert_eq!(latest["date"], "2026-11-30");
    assert_eq!(latest["home"], true);
    assert_eq!(latest["started"], true);
    assert_eq!(latest["opponent"]["abbreviation"], "TWO");
    assert_eq!(latest["dnp"], Value::Null);
    assert_eq!(
        (
            latest["pts"].as_u64(),
            latest["reb"].as_u64(),
            latest["ast"].as_u64()
        ),
        (Some(20), Some(10), Some(5))
    );
    let want = ScoringSettings::espn_standard().fantasy_points(&zero(20, 10, 5));
    assert_eq!(want, 40.0);
    assert!((latest["fp"].as_f64().unwrap() - want).abs() < 1e-9);
    assert_eq!(log[1]["game_id"], 11);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn player_page_all_dnp_season(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;

    let (status, v) = get(store, "/api/players/301").await;
    assert_eq!(status, StatusCode::OK);
    let log = v["log"].as_array().unwrap();
    assert_eq!(log.len(), 2);
    for l in log {
        assert_eq!(l["fp"], Value::Null);
        assert_eq!(l["pts"], Value::Null);
        assert_eq!(l["minutes"], Value::Null);
        assert_eq!(l["dnp"], "COACH'S DECISION");
        assert_eq!(l["started"], false);
    }
    assert_eq!(v["team"]["abbreviation"], "ONE");
    assert_eq!(v["injury"]["status"], "Out");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn player_page_traded_player_and_active_injury(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;

    let (_, v) = get(store.clone(), "/api/players/102").await;
    assert_eq!(v["team"]["abbreviation"], "THR");
    assert_eq!(v["log"][0]["game_id"], 13);
    assert_eq!(v["log"][0]["opponent"]["abbreviation"], "TWO");
    assert_eq!(v["injury"], Value::Null);

    let (_, d) = get(store, "/api/players/104").await;
    assert_eq!(d["injury"], Value::Null);
    assert_eq!(d["injury_history"][0]["status"], "Active");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn team_unknown_404(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    let (status, v) = get(store.clone(), "/api/teams/999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());
    let (status, _) = get(store, "/api/teams/abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn player_unknown_404(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    let (status, v) = get(store.clone(), "/api/players/999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());
    let (status, _) = get(store, "/api/players/abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
