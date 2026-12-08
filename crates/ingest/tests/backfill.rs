//! Backfill and replay tests: wiremock plays ESPN, `#[sqlx::test]` gives a
//! fresh database, the archive lives in a temp dir.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use chrono::NaiveDate;
use courtside_espn::{Archive, Endpoint, EspnClient, RateLimiter};
use courtside_ingest::{Ingestor, OutagePolicy, backfill, backfill_with, replay};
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
    Mock::given(method("GET"))
        .and(path("/injuries"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(fixture("injuries.json")))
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

/// Waits short enough for tests: the outage logic, not the clock, is under test.
fn quick_outages(give_up_after: Duration) -> OutagePolicy {
    OutagePolicy {
        first_wait: Duration::from_millis(1),
        max_wait: Duration::from_millis(5),
        give_up_after,
    }
}

/// The overnight failure: the laptop slept, woke without network for a few
/// seconds, and every scoreboard fetch failed. Each 500 here burns one client
/// attempt; five of them exhaust the client's own retries, so only the
/// backfill's outage wait can save the day. The day must be loaded, not skipped.
#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_waits_out_an_outage(pool: PgPool) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/scoreboard"))
        .respond_with(ResponseTemplate::new(500))
        .up_to_n_times(7)
        .mount(&server)
        .await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool);

    let r = backfill_with(
        &ing,
        &store,
        d6(),
        d6(),
        &quick_outages(Duration::from_secs(60)),
    )
    .await
    .unwrap();

    assert_eq!((r.days, r.failed_days, r.summaries_fetched), (1, 0, 1));
}

/// An outage that never ends stops the run with an error instead of marching
/// through the rest of the range skipping every day.
#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_stops_when_espn_stays_unreachable(pool: PgPool) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool);
    let tomorrow = d6().succ_opt().unwrap();

    let err = backfill_with(
        &ing,
        &store,
        d6(),
        tomorrow,
        &quick_outages(Duration::from_millis(50)),
    )
    .await
    .unwrap_err();

    assert!(err.to_string().contains("unreachable"), "got {err:#}");
    let scoreboard_dates: Vec<String> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter_map(|r| {
            r.url
                .query_pairs()
                .find(|(k, _)| k == "dates")
                .map(|(_, v)| v.into_owned())
        })
        .collect();
    assert!(
        scoreboard_dates.iter().all(|d| d == "20261206"),
        "must not move on to the next day during an outage: {scoreboard_dates:?}"
    );
}

/// Backfill one day plus an injuries poll, so every derived table (including
/// the order-sensitive `injury_snapshots`) is populated and archived.
async fn populate(ing: &Ingestor, store: &Store) {
    backfill(ing, store, d6(), d6()).await.unwrap();
    ing.run_job(&Endpoint::Injuries).await.unwrap();
}

#[sqlx::test(migrations = "../store/migrations")]
async fn replay_refuses_populated_db_without_rebuild(pool: PgPool) {
    let server = MockServer::start().await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());
    populate(&ing, &store).await;
    let before = (
        fact_counts(&pool).await,
        count(&pool, "injury_snapshots").await,
    );
    assert!(before.1 > 0);

    let err = replay(&ing, &store, &Archive::new(root.path()), false)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("--rebuild"), "{err}");
    assert_eq!(
        (
            fact_counts(&pool).await,
            count(&pool, "injury_snapshots").await
        ),
        before
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn replay_rebuild_matches_replay_into_empty_db(pool: PgPool) {
    let server = MockServer::start().await;
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());
    let archive = Archive::new(root.path());
    populate(&ing, &store).await;

    // Reference: replay into genuinely empty derived tables.
    store.truncate_derived().await.unwrap();
    let report = replay(&ing, &store, &archive, false).await.unwrap();
    assert_eq!((report.failed, report.rows), (0, 3));
    let reference = (
        fact_counts(&pool).await,
        count(&pool, "injury_snapshots").await,
    );
    assert!(reference.0.iter().all(|n| *n > 0));
    assert!(reference.1 > 0);

    // Rebuild on the now-populated database must land in the same place,
    // not append a second, back-dated layer of injury rows.
    let report = replay(&ing, &store, &archive, true).await.unwrap();
    assert_eq!((report.failed, report.rows), (0, 3));
    assert_eq!(
        (
            fact_counts(&pool).await,
            count(&pool, "injury_snapshots").await
        ),
        reference
    );
    assert_eq!(
        count(&pool, "raw_responses").await,
        3,
        "raw index untouched"
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_failed_summary_is_counted_and_run_continues(pool: PgPool) {
    let server = MockServer::start().await;
    // Scoreboard works; the summary route is unmounted, so it 404s.
    Mock::given(method("GET"))
        .and(path("/scoreboard"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(one_game_scoreboard()))
        .mount(&server)
        .await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool);

    let r = backfill(&ing, &store, d6(), d6()).await.unwrap();
    assert_eq!(
        (
            r.days,
            r.failed_days,
            r.failed_summaries,
            r.summaries_fetched
        ),
        (1, 0, 1, 0)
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

    store.truncate_derived().await.unwrap();
    assert_eq!(count(&pool, "games").await, 0);

    let report = replay(&ing, &store, &Archive::new(root.path()), false)
        .await
        .unwrap();
    assert_eq!(report.failed, 0);
    assert_eq!(report.rows, 2);
    assert_eq!(fact_counts(&pool).await, before);
}

/// A 429 pauses the run (here for the 1 s ESPN asks for) and then retries the
/// same request; the day is not marked failed.
#[sqlx::test(migrations = "../store/migrations")]
async fn backfill_waits_out_a_rate_limit_instead_of_failing(pool: PgPool) {
    let server = MockServer::start().await;
    for p in ["/scoreboard", "/summary"] {
        Mock::given(method("GET"))
            .and(path(p))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "1"))
            .up_to_n_times(1)
            .with_priority(1)
            .mount(&server)
            .await;
    }
    serve_espn(&server).await;
    let root = TempDir::new().unwrap();
    let ing = ingestor(&server, pool.clone(), root.path());
    let store = Store::from_pool(pool.clone());

    let start = std::time::Instant::now();
    let r = backfill(&ing, &store, d6(), d6()).await.unwrap();

    assert_eq!(
        (
            r.days,
            r.summaries_fetched,
            r.failed_days,
            r.failed_summaries
        ),
        (1, 1, 0, 0)
    );
    // Two 1 s pauses, each honoured before the retry.
    assert!(
        start.elapsed() >= Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    let reqs = server.received_requests().await.unwrap();
    let hits = |p: &str| reqs.iter().filter(|r| r.url.path() == p).count();
    assert_eq!((hits("/scoreboard"), hits("/summary")), (2, 2));
}
