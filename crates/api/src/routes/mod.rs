//! `/api/*` routes. Each submodule exposes `router()`; add new ones to
//! [`router`] with one `.merge(...)` line.

use axum::Router;

use crate::error::ApiError;
use crate::state::AppState;

mod games;
mod players;
mod schedule;
mod teams;

/// All API routes (mounted under `/api` by the crate router).
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(games::router())
        .merge(players::router())
        .merge(schedule::router())
        .merge(teams::router())
        // Unknown `/api/*` paths get the same JSON error body as everything else.
        .fallback(|| async { ApiError::NotFound })
}

/// Parse a numeric path id. Path ids are taken as strings and parsed here so
/// a bad id yields a JSON 400, not axum's text rejection.
pub(crate) fn parse_id(raw: &str, what: &str) -> Result<i64, ApiError> {
    raw.parse()
        .map_err(|_| ApiError::BadRequest(format!("invalid {what} id {raw:?}")))
}
