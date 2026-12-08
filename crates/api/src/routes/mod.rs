//! `/api/*` routes. Each submodule exposes `router()`; add new ones to
//! [`router`] with one `.merge(...)` line.

use axum::Router;

use crate::state::AppState;

mod games;
mod schedule;
mod teams;

/// All API routes (mounted under `/api` by the crate router).
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(games::router())
        .merge(schedule::router())
        .merge(teams::router())
}
