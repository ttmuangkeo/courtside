//! Backfill and replay tests: wiremock plays ESPN, `#[sqlx::test]` gives a
//! fresh database, the archive lives in a temp dir.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use courtside_espn::{Archive, EspnClient, RateLimiter};
use courtside_ingest::{Ingestor, backfill, replay};
use courtside_store::Store;
use sqlx::PgPool;
use tempfile::TempDir;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const GAME: &str = "401937102";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../espn/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// The recorded scoreboard with `events` cut down to the single final game.
fn one_game_scoreboard() -> Vec<u8> {
    let mut v: serde_json::Value =
        serde_json::from_slice(&fixture("scoreboard_20261206.json")).unwrap();
    v["events"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["id"] == GAME);
    serde_json::to_vec(&v).unwrap()
}

async fn serve_espn(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/scoreboard"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(one_game_scoreboard()))
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path("/summary"))
        .and(query_param("event", GAME))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("summary_final.json")))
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

fn d6() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 6).unwrap()
}

async fn count(pool: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(pool)
        .await
        .unwrap()
}

/// Row counts of every table replay is responsible for rebuilding.
async fn fact_counts(pool: &PgPool) -> Vec<i64> {
    let mut out = vec![];
    for t in [
        "teams",
        "venues",
        "players",
        "games",
        "box_score_lines",
        "lineups",
    ] {
        out.push(count(pool, t).await);
    }
    out
}

fn files_under(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.map(|e| e.unwrap().path())
                .map(|p| if p.is_dir() { files_under(&p) } else { 1 })
                .sum()
        })
        .unwrap_or(0)
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_one_day(pool: PgPool) {
    let server = MockServer::start().await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());

    let r = backfill(&ing, &store, d6(), d6()).await.unwrap();
    assert_eq!(
        (
            r.days,
            r.summaries_fetched,
            r.summaries_skipped,
            r.failed_days
        ),
        (1, 1, 0, 0)
    );
    assert!(count(&pool, "box_score_lines").await > 0);
    assert!(
        store
            .has_final_box(courtside_domain::GameId(401937102))
            .await
            .unwrap()
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_rerun_skips(pool: PgPool) {
    let server = MockServer::start().await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());

    backfill(&ing, &store, d6(), d6()).await.unwrap();
    let before = fact_counts(&pool).await;
    let files = files_under(root.path());

    let r = backfill(&ing, &store, d6(), d6()).await.unwrap();
    assert_eq!((r.summaries_fetched, r.summaries_skipped), (0, 1));
    assert_eq!(fact_counts(&pool).await, before);
    assert_eq!(files_under(root.path()), files, "archive dedupes by sha");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_failed_day_is_counted_and_skipped(pool: PgPool) {
    let server = MockServer::start().await; // nothing mounted: every request 404s
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool);

    let r = backfill(&ing, &store, d6(), d6()).await.unwrap();
    assert_eq!((r.days, r.failed_days, r.summaries_fetched), (1, 1, 0));
    assert!(
        backfill(&ing, &store, d6(), d6().pred_opt().unwrap())
            .await
            .is_err()
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn replay_rebuilds(pool: PgPool) {
    let server = MockServer::start().await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());

    backfill(&ing, &store, d6(), d6()).await.unwrap();
    let before = fact_counts(&pool).await;
    assert!(before.iter().all(|n| *n > 0));

    sqlx::query("TRUNCATE teams, venues, players, games, box_score_lines, injury_snapshots, lineups CASCADE")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(count(&pool, "games").await, 0);

    let report = replay(&ing, &store, &Archive::new(root.path()))
        .await
        .unwrap();
    assert_eq!(report.failed, 0);
    assert_eq!(report.rows, 2);
    assert_eq!(fact_counts(&pool).await, before);
}
