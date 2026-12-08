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
async fn teams_lists_only_teams_with_ten_games_this_season(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB"), team(3, "CCC")])
        .await
        .unwrap();
    // 10 games between 1 and 2 this season; 3 appears once; a pre-season game
    // (before Oct 1) does not count toward anyone.
    let mut games: Vec<Game> = (0..10)
        .map(|i| {
            game(
                300 + i,
                &format!("2026-11-{:02}T23:00:00Z", i + 1),
                1,
                2,
                "STATUS_FINAL",
            )
        })
        .collect();
    games.push(game(400, "2026-12-01T23:00:00Z", 1, 3, "STATUS_FINAL"));
    games.extend((0..10).map(|i| {
        game(
            500 + i,
            &format!("2026-09-{:02}T23:00:00Z", i + 1),
            3,
            1,
            "STATUS_FINAL",
        )
    }));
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
