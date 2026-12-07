//! Runner tests: wiremock plays ESPN with the recorded fixtures, `#[sqlx::test]`
//! gives a fresh database, and the archive lives in a temp dir.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{GameId, InjuryReport, InjuryStatus, PlayerId, TeamId};
use courtside_espn::{Archive, Endpoint, EspnClient, RateLimiter};
use courtside_ingest::Ingestor;
use courtside_store::Store;
use sqlx::PgPool;
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;
use url::Url;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const GAME: i64 = 401937102;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../espn/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

async fn serve(server: &MockServer, route: &str, body: Vec<u8>) {
    Mock::given(method("GET"))
        .and(path(route))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
        .mount(server)
        .await;
}

fn ingestor(server: &MockServer, pool: PgPool, root: &Path) -> Ingestor {
    let client = EspnClient::new(
        Url::parse(&format!("{}/", server.uri())).unwrap(),
        Arc::new(RateLimiter::new(Duration::from_millis(1))),
    )
    .with_base_delay(Duration::from_millis(1));
    Ingestor::new(client, Archive::new(root), Store::from_pool(pool))
}

fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

async fn raw_count(pool: &PgPool, endpoint: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM raw_responses WHERE endpoint = $1")
        .bind(endpoint)
        .fetch_one(pool)
        .await
        .unwrap()
}

fn d6() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 6).unwrap()
}

#[sqlx::test(migrations = "../store/migrations")]
async fn summary_job_ingests_box_and_starters(pool: PgPool) {
    let server = MockServer::start().await;
    serve(&server, "/scoreboard", fixture("scoreboard_20261206.json")).await;
    serve(&server, "/summary", fixture("summary_final.json")).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());

    // The summary carries no tip/home/away, so the games row must come from
    // the scoreboard first; otherwise set_game_status is a silent no-op.
    ing.run_job(&Endpoint::Scoreboard { date: d6() })
        .await
        .unwrap();
    ing.run_job(&Endpoint::Summary { game: GameId(GAME) })
        .await
        .unwrap();

    let starters: i64 = sqlx::query_scalar("SELECT count(*) FROM lineups WHERE game_id = $1")
        .bind(GAME)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(starters, 10);
    let lines: i64 = sqlx::query_scalar("SELECT count(*) FROM box_score_lines WHERE game_id = $1")
        .bind(GAME)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(lines > 0);
    let status: String = sqlx::query_scalar("SELECT status FROM games WHERE id = $1")
        .bind(GAME)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(status, "STATUS_FINAL");
    assert_eq!(raw_count(&pool, "summary").await, 1);
    assert_eq!(files_under(&root.path().join("summary")).len(), 1);
    // A final game's per-game injury list is history, not news: it must not
    // be stamped with the fetch time as a current status.
    let injuries: i64 = sqlx::query_scalar("SELECT count(*) FROM injury_snapshots")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(injuries, 0);
    assert!(
        Store::from_pool(pool)
            .has_final_box(GameId(GAME))
            .await
            .unwrap()
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn bad_payload_is_archived_then_errors(pool: PgPool) {
    let server = MockServer::start().await;
    serve(&server, "/summary", b"{}".to_vec()).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());

    let res = ing.run_job(&Endpoint::Summary { game: GameId(GAME) }).await;

    assert!(res.is_err());
    assert_eq!(raw_count(&pool, "summary").await, 1);
    assert_eq!(files_under(&root.path().join("summary")).len(), 1);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn empty_league_injury_list_does_not_clear_injuries(pool: PgPool) {
    let server = MockServer::start().await;
    serve(&server, "/injuries", br#"{"injuries": []}"#.to_vec()).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());
    let before: DateTime<Utc> = "2026-01-01T00:00:00Z".parse().unwrap();
    store
        .apply_injuries(
            &[InjuryReport {
                player: PlayerId(999),
                team: Some(TeamId(1)),
                status: InjuryStatus::Out,
                comment: None,
            }],
            before,
            true,
        )
        .await
        .unwrap();

    ing.run_job(&Endpoint::Injuries).await.unwrap();

    let latest: String = sqlx::query_scalar(
        "SELECT status FROM injury_snapshots WHERE player_id = 999 ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(latest, "Out");
    // The response was still archived.
    assert_eq!(raw_count(&pool, "injuries").await, 1);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn injuries_job_records_reports(pool: PgPool) {
    let server = MockServer::start().await;
    serve(&server, "/injuries", fixture("injuries.json")).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());

    ing.run_job(&Endpoint::Injuries).await.unwrap();

    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM injury_snapshots")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(n > 0);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn shutdown_stops_run_forever_promptly(pool: PgPool) {
    let server = MockServer::start().await;
    serve(&server, "/scoreboard", fixture("scoreboard_20261206.json")).await;
    serve(&server, "/injuries", fixture("injuries.json")).await;
    let root = TempDir::new().unwrap();
    let ing = Arc::new(ingestor(&server, pool, root.path()));
    let shutdown = CancellationToken::new();
    let task = tokio::spawn(ing.run_forever(shutdown.clone()));

    tokio::time::sleep(Duration::from_millis(300)).await;
    shutdown.cancel();

    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("run_forever exits promptly after shutdown")
        .unwrap();
}
