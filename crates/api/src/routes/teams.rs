//! `GET /api/teams`: teams with enough games this season to be real NBA teams.

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use courtside_domain::{nba_game_date, season_start};

use crate::dto::TeamRef;
use crate::error::ApiError;
use crate::state::AppState;

/// Minimum games this season; hides one-off exhibition opponents.
const MIN_GAMES: i64 = 10;

pub fn router() -> Router<AppState> {
    Router::new().route("/teams", get(teams))
}

async fn teams(State(state): State<AppState>) -> Result<Json<Vec<TeamRef>>, ApiError> {
    let since = season_start(nba_game_date((state.clock)()));
    let teams = state.store.teams_with_games_since(since, MIN_GAMES).await?;
    Ok(Json(teams.iter().map(TeamRef::from).collect()))
}
