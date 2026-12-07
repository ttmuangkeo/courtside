//! `Store::connect_read_only`: reads work, writes are refused by Postgres.

use chrono::NaiveDate;
use courtside_domain::{Team, TeamId};
use courtside_store::Store;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

#[sqlx::test(migrations = "./migrations")]
async fn read_only_store_refuses_writes(_pool: PgPoolOptions, options: PgConnectOptions) {
    let store = Store::connect_read_only_with(options).await.unwrap();

    // Reads are fine.
    let d = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    assert!(store.games_on(d).await.unwrap().is_empty());
    assert!(store.history_rows(d).await.unwrap().games.is_empty());

    // Writes are not.
    let err = store
        .upsert_teams(&[Team {
            id: TeamId(1),
            abbreviation: "AAA".into(),
            name: "A".into(),
        }])
        .await
        .unwrap_err();
    assert!(err.to_string().contains("read-only"), "{err}");
}
