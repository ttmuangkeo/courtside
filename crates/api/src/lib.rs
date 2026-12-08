//! Read-only HTTP surface: liveness, an ingest-status summary and the `/api`
//! endpoints behind the matchup browser.

mod dto;
mod error;
mod routes;
mod state;

pub use dto::{
    AdjustmentDto, DvpDto, FreedDto, GameDto, InjuryDto, LogLineDto, MatchupDto, MinutesDto,
    OutDto, PlayerPageDto, PlayerRef, ProjectionDto, RecordDto, RosterDto, ScheduleDto, SideDto,
    StripDto, TeamGameDto, TeamPageDto, TeamRef, VenueDto, VerdictDto,
};
pub use error::ApiError;
pub use state::{AppState, Clock, DayCache, DayKey, HistoryCache};

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use chrono::Utc;
use courtside_domain::nba_game_date;
use courtside_store::Store;
use serde_json::{Value, json};

/// Build the router using the wall clock.
pub fn router(store: Store) -> Router {
    router_with_clock(store, Arc::new(Utc::now))
}

/// Build the router with an injected clock (tests pin "today").
pub fn router_with_clock(store: Store, clock: Clock) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/status", get(status))
        .nest("/api", routes::router())
        .with_state(AppState::new(store, clock))
}

/// Liveness only: does not touch the database, so a DB outage is visible in
/// `/status` rather than making the orchestrator restart a healthy process.
async fn healthz() -> &'static str {
    "ok"
}

/// Last successful fetch per endpoint plus today's game count. A stale
/// `last_fetch` is the signal that polling has stalled.
async fn status(State(store): State<Store>) -> Result<Json<Value>, StatusCode> {
    let build = async {
        let last = store.last_fetch_by_endpoint().await?;
        let games = store.games_on(nba_game_date(Utc::now())).await?;
        Ok::<_, courtside_store::StoreError>((last, games.len()))
    };
    match build.await {
        Ok((last, games_today)) => {
            // BTreeMap: stable key order in the JSON.
            let last_fetch: BTreeMap<_, _> = last
                .into_iter()
                .map(|(endpoint, at)| (endpoint, at.to_rfc3339()))
                .collect();
            Ok(Json(
                json!({ "last_fetch": last_fetch, "games_today": games_today }),
            ))
        }
        Err(e) => {
            tracing::error!(error = %e, "status query failed");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}
