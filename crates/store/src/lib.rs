//! Postgres persistence for Courtside: schema, idempotent upserts and queries.
//!
//! All queries use compile-time checked `sqlx::query!` macros; the checked
//! metadata is committed under `.sqlx/` so CI builds offline.

mod boxscore;
mod catalog;
mod history;
mod injury;
mod lineup;
mod players;
mod raw;
mod read;
mod rows;

pub use history::HistoryRows;
pub use players::InjuryRow;
pub use raw::RawRow;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A database/driver error.
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
    /// A migration failed to apply.
    #[error("migration error: {0}")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    /// A value does not fit its column type (stats are stored as `smallint`).
    #[error("{field} value {value} is out of range for its column")]
    OutOfRange { field: &'static str, value: i64 },
    /// A stat column is NULL on a line that has other stats (corrupt row).
    #[error("{field} is NULL on a line with stats")]
    NullStat { field: &'static str },
}

/// Convenience alias used across the store.
pub type Result<T> = std::result::Result<T, StoreError>;

/// Handle to the database. Cheap to clone (wraps a connection pool).
#[derive(Clone)]
pub struct Store {
    pub(crate) pool: PgPool,
}

impl Store {
    /// Connect with a small pool (the workload is a few pollers plus a web app).
    pub async fn connect(url: &str) -> Result<Store> {
        let pool = PgPoolOptions::new().max_connections(5).connect(url).await?;
        Ok(Store { pool })
    }

    /// Connect read-only: every session starts with
    /// `default_transaction_read_only = on`, so any write (INSERT, UPDATE,
    /// DDL, migrations) fails with a database error. For reporting tools that
    /// run against the live database and must never change it.
    pub async fn connect_read_only(url: &str) -> Result<Store> {
        Store::connect_read_only_with(url.parse()?).await
    }

    /// [`Store::connect_read_only`] from parsed options (tests use this).
    pub async fn connect_read_only_with(options: PgConnectOptions) -> Result<Store> {
        let options = options.options([("default_transaction_read_only", "on")]);
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await?;
        Ok(Store { pool })
    }

    /// Wrap an existing pool (used by tests and by callers that own the pool).
    pub fn from_pool(pool: PgPool) -> Store {
        Store { pool }
    }

    /// Apply embedded migrations from `migrations/`.
    pub async fn migrate(&self) -> Result<()> {
        sqlx::migrate!("./migrations").run(&self.pool).await?;
        Ok(())
    }
}

/// Checked `u16` -> `i16` conversion for `smallint` stat columns.
pub(crate) fn small(field: &'static str, v: u16) -> Result<i16> {
    i16::try_from(v).map_err(|_| StoreError::OutOfRange {
        field,
        value: i64::from(v),
    })
}
