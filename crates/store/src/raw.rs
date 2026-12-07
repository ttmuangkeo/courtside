//! Index of archived raw ESPN responses.

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::{Result, Store};

/// A row of `raw_responses` (without the integrity fields).
#[derive(Debug, Clone, PartialEq)]
pub struct RawRow {
    pub id: i64,
    pub endpoint: String,
    pub params: Value,
    pub fetched_at: DateTime<Utc>,
    pub path: String,
}

impl Store {
    /// Record an archived response; returns its row id.
    pub async fn record_raw(
        &self,
        endpoint: &str,
        params: &Value,
        fetched_at: DateTime<Utc>,
        sha256: &str,
        path: &str,
        bytes: i64,
    ) -> Result<i64> {
        let id = sqlx::query_scalar!(
            "INSERT INTO raw_responses (endpoint, params, fetched_at, sha256, path, bytes)
             VALUES ($1, $2, $3, $4, $5, $6) RETURNING id",
            endpoint,
            params,
            fetched_at,
            sha256,
            path,
            bytes
        )
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// Keyset page over `(fetched_at, id)`: up to `limit` rows strictly after the
    /// row whose id is `after_id`. `after_id = 0` (or an id with no row) starts
    /// from the beginning. Safe against ids that are not in fetched_at order.
    pub async fn raw_page(&self, after_id: i64, limit: i64) -> Result<Vec<RawRow>> {
        // The cursor is the (fetched_at, id) of the `after_id` row. Postgres
        // compares row values lexicographically, so `(a, b) > (x, y)` means
        // "a > x, or a = x and b > y". With no cursor row, fall back to a
        // tuple below every real row.
        let rows = sqlx::query_as!(
            RawRow,
            r#"SELECT id, endpoint, params, fetched_at, path
               FROM raw_responses
               WHERE (fetched_at, id) > COALESCE(
                   (SELECT (fetched_at, id) FROM raw_responses WHERE id = $1),
                   ROW('-infinity'::timestamptz, 0::bigint))
               ORDER BY fetched_at, id
               LIMIT $2"#,
            after_id,
            limit
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    /// Latest `fetched_at` per endpoint.
    pub async fn last_fetch_by_endpoint(&self) -> Result<Vec<(String, DateTime<Utc>)>> {
        let rows = sqlx::query!(
            r#"SELECT endpoint, max(fetched_at) AS "last!" FROM raw_responses GROUP BY endpoint ORDER BY endpoint"#
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.endpoint, r.last)).collect())
    }
}
