//! `GET /api/schedule?date=YYYY-MM-DD`: one day's games with final scores.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::NaiveDate;
use courtside_domain::{GameId, nba_game_date};
use serde::Deserialize;

use crate::dto::{GameLookups, ScheduleDto};
use crate::error::ApiError;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/schedule", get(schedule))
}

#[derive(Deserialize)]
struct Params {
    /// Parsed by hand so a bad value yields a JSON 400, not axum's text rejection.
    date: Option<String>,
}

async fn schedule(
    State(state): State<AppState>,
    Query(params): Query<Params>,
) -> Result<Json<ScheduleDto>, ApiError> {
    let date = match params.date {
        Some(raw) => raw.parse::<NaiveDate>().map_err(|_| {
            ApiError::BadRequest(format!("invalid date {raw:?}, expected YYYY-MM-DD"))
        })?,
        None => nba_game_date((state.clock)()),
    };
    let out_of_range = || ApiError::BadRequest("date out of range".into());
    let prev_date = date.pred_opt().ok_or_else(out_of_range)?;
    let next_date = date.succ_opt().ok_or_else(out_of_range)?;

    let games = state.store.games_on(date).await?;
    let ids: Vec<GameId> = games.iter().map(|g| g.id).collect();
    let lookups = GameLookups::new(
        state.store.teams().await?,
        state.store.venues().await?,
        state.store.team_scores(&ids).await?,
    );
    Ok(Json(ScheduleDto {
        date,
        prev_date,
        next_date,
        games: games.iter().map(|g| lookups.game_dto(g)).collect(),
    }))
}
