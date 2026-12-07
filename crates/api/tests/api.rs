use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Utc};
use courtside_api::router;
use courtside_domain::{Game, GameId, GameStatus, Team, TeamId};
use courtside_store::Store;
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

async fn get(store: Store, path: &str) -> (StatusCode, Vec<u8>) {
    let res = router(store)
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, body)
}

#[sqlx::test(migrations = "../store/migrations")]
async fn healthz_ok(pool: PgPool) {
    let (status, body) = get(Store::from_pool(pool), "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"ok");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn status_reports_last_fetch(pool: PgPool) {
    let store = Store::from_pool(pool);
    let t: DateTime<Utc> = "2026-12-06T12:00:00Z".parse().unwrap();
    store
        .record_raw(
            "injuries",
            &serde_json::json!({}),
            t,
            "abc",
            "injuries/x.json.gz",
            1,
        )
        .await
        .unwrap();
    let (status, body) = get(store, "/status").await;
    assert_eq!(status, StatusCode::OK);
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let got: DateTime<Utc> = v["last_fetch"]["injuries"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(got, t);
    assert_eq!(v["games_today"], 0);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn status_counts_games_today(pool: PgPool) {
    let store = Store::from_pool(pool);
    let team = |id, abbr: &str| Team {
        id: TeamId(id),
        abbreviation: abbr.to_string(),
        name: abbr.to_string(),
    };
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    // tip_at = now, so its ET game date is today's by construction.
    store
        .upsert_games(&[Game {
            id: GameId(100),
            tip_at: Utc::now(),
            home: TeamId(1),
            away: TeamId(2),
            venue: None,
            status: GameStatus::Scheduled,
        }])
        .await
        .unwrap();
    let (status, body) = get(store, "/status").await;
    assert_eq!(status, StatusCode::OK);
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(v["games_today"], 1);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn status_500_on_store_error(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    pool.close().await;
    let (status, _) = get(store, "/status").await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}
