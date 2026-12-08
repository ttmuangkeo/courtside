use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Utc};
use courtside_api::router_with_clock;
use courtside_domain::{BoxScoreLine, Game, GameId, GameStatus, PlayerId, StatLine, Team, TeamId};
use courtside_store::Store;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

async fn get(store: Store, path: &str) -> (StatusCode, Value) {
    let now = t("2026-12-08T20:00:00Z");
    let res = router_with_clock(store, Arc::new(move || now))
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
}

fn team(id: i64, abbr: &str) -> Team {
    Team {
        id: TeamId(id),
        abbreviation: abbr.into(),
        name: format!("{abbr} Team"),
    }
}

fn game(id: i64, tip: &str, home: i64, away: i64, status: &str) -> Game {
    Game {
        id: GameId(id),
        tip_at: t(tip),
        home: TeamId(home),
        away: TeamId(away),
        venue: None,
        status: GameStatus::from_espn(status),
    }
}

fn line(game: i64, player: i64, team: i64, pts: u16) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team: TeamId(team),
        started: true,
        dnp: None,
        stats: Some(StatLine {
            minutes: 30,
            pts,
            fgm: 1,
            fga: 2,
            tpm: 0,
            tpa: 1,
            ftm: 0,
            fta: 0,
            oreb: 1,
            dreb: 2,
            reb: 3,
            ast: 4,
            stl: 1,
            blk: 0,
            tov: 2,
            pf: 3,
            plus_minus: 0,
        }),
    }
}

#[sqlx::test(migrations = "../store/migrations")]
async fn schedule_defaults_to_clock_date_and_links_days(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/schedule").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["date"], "2026-12-08");
    assert_eq!(v["prev_date"], "2026-12-07");
    assert_eq!(v["next_date"], "2026-12-09");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn schedule_lists_games_in_tip_order_with_final_scores(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB"), team(3, "CCC")])
        .await
        .unwrap();
    // Inserted out of tip order on purpose.
    store
        .upsert_games(&[
            game(200, "2026-12-09T01:00:00Z", 3, 1, "STATUS_SCHEDULED"),
            game(100, "2026-12-08T23:00:00Z", 1, 2, "STATUS_FINAL"),
        ])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[
            line(100, 10, 1, 60),
            line(100, 11, 1, 45),
            line(100, 20, 2, 70),
            line(100, 21, 2, 30),
        ])
        .await
        .unwrap();
    store
        .mark_final_box(GameId(100), t("2026-12-09T03:00:00Z"))
        .await
        .unwrap();

    let (status, v) = get(store, "/api/schedule?date=2026-12-08").await;
    assert_eq!(status, StatusCode::OK);
    let games = v["games"].as_array().unwrap();
    assert_eq!(games.len(), 2);
    assert_eq!(games[0]["id"], 100);
    assert_eq!(games[0]["status"], "final");
    assert_eq!(games[0]["home_score"], 105);
    assert_eq!(games[0]["away_score"], 100);
    assert_eq!(games[0]["home"]["abbreviation"], "AAA");
    assert_eq!(games[0]["away"]["abbreviation"], "BBB");
    assert_eq!(games[1]["id"], 200);
    assert_eq!(games[1]["status"], "scheduled");
    assert!(games[1]["home_score"].is_null());
    assert!(games[1]["away_score"].is_null());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn schedule_empty_day_returns_empty_list(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/schedule?date=2026-12-24").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["games"], serde_json::json!([]));
}

#[sqlx::test(migrations = "../store/migrations")]
async fn schedule_bad_date_is_400(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/schedule?date=12-08-2026").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("12-08-2026"));
}

#[sqlx::test(migrations = "../store/migrations")]
async fn schedule_live_game_with_partial_lines_has_no_score(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    store
        .upsert_games(&[game(
            100,
            "2026-12-08T19:00:00Z",
            1,
            2,
            "STATUS_IN_PROGRESS",
        )])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(100, 10, 1, 20), line(100, 20, 2, 18)])
        .await
        .unwrap();

    let (status, v) = get(store, "/api/schedule?date=2026-12-08").await;
    assert_eq!(status, StatusCode::OK);
    let g = &v["games"][0];
    assert_eq!(g["status"], "live");
    assert!(g["home_score"].is_null());
    assert!(g["away_score"].is_null());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn unknown_api_path_is_json_404(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());
}

/// Ten games for `home` vs `away`, ids from `first_id`: nine in November 2026
/// plus one at `extra_tip`.
fn ten_games(first_id: i64, home: i64, away: i64, extra_tip: &str) -> Vec<Game> {
    let mut games: Vec<Game> = (0..9)
        .map(|i| {
            game(
                first_id + i,
                &format!("2026-11-{:02}T23:00:00Z", i + 1),
                home,
                away,
                "STATUS_FINAL",
            )
        })
        .collect();
    games.push(game(first_id + 9, extra_tip, home, away, "STATUS_FINAL"));
    games
}

#[sqlx::test(migrations = "../store/migrations")]
async fn teams_lists_teams_with_ten_games_in_the_last_365_days(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[
            team(1, "AAA"),
            team(2, "BBB"),
            team(3, "CCC"),
            team(4, "DDD"),
            team(5, "EEE"),
            team(6, "FFF"),
            team(7, "GGG"),
        ])
        .await
        .unwrap();
    // Today is 2026-12-08 (ET); the window is [2025-12-08, 2026-12-08).
    let mut games = Vec::new();
    // AAA/BBB: the tenth game is exactly 365 days ago (ET date 2025-12-08): in.
    games.extend(ten_games(100, 1, 2, "2025-12-08T23:00:00Z"));
    // CCC/DDD: the tenth game is 366 days ago (ET date 2025-12-07): out.
    games.extend(ten_games(200, 3, 4, "2025-12-07T23:00:00Z"));
    // EEE/FFF: the tenth game is today (ET date 2026-12-08): out.
    games.extend(ten_games(300, 5, 6, "2026-12-08T23:00:00Z"));
    // GGG appears once.
    games.push(game(400, "2026-12-01T23:00:00Z", 1, 7, "STATUS_FINAL"));
    store.upsert_games(&games).await.unwrap();

    let (status, v) = get(store, "/api/teams").await;
    assert_eq!(status, StatusCode::OK);
    let abbrs: Vec<_> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["abbreviation"].as_str().unwrap())
        .collect();
    assert_eq!(abbrs, ["AAA", "BBB"]);
}
