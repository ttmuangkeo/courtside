//! `GET /api/teams`: teams with enough games this season to be real NBA teams.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use courtside_domain::{GameId, TeamId, nba_game_date, season_start};

use crate::dto::{GameLookups, InjuryDto, RosterDto, TeamPageDto, TeamRef};
use crate::error::ApiError;
use crate::state::AppState;

/// How many recent finals the team page lists.
const RECENT: i64 = 10;

/// Minimum games this season; hides one-off exhibition opponents.
const MIN_GAMES: i64 = 10;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/teams", get(teams))
        .route("/teams/{id}", get(team_page))
}

async fn teams(State(state): State<AppState>) -> Result<Json<Vec<TeamRef>>, ApiError> {
    let since = season_start(nba_game_date((state.clock)()));
    let teams = state.store.teams_with_games_since(since, MIN_GAMES).await?;
    Ok(Json(teams.iter().map(TeamRef::from).collect()))
}

async fn team_page(
    State(state): State<AppState>,
    // Parsed by hand so a bad id yields a JSON 400, not axum's text rejection.
    Path(raw): Path<String>,
) -> Result<Json<TeamPageDto>, ApiError> {
    let id = raw
        .parse::<i64>()
        .map_err(|_| ApiError::BadRequest(format!("invalid team id {raw:?}")))?;
    let store = &state.store;
    let now = (state.clock)();
    let since = season_start(nba_game_date(now));

    let teams = store.teams().await?;
    let team = teams
        .iter()
        .find(|t| t.id == TeamId(id))
        .ok_or(ApiError::NotFound)?;
    let injuries = store.injury_rows_as_of(now).await?;
    let roster = store
        .roster(team.id, since)
        .await?
        .iter()
        .map(|p| RosterDto {
            player: p.into(),
            injury: InjuryDto::current(injuries.get(&p.id)),
        })
        .collect();

    let finals = store.team_finals(team.id, now, RECENT).await?;
    let ids: Vec<GameId> = finals.iter().map(|g| g.id).collect();
    let scores = store.team_scores(&ids).await?;
    let lookups = GameLookups::new(teams.clone(), Vec::new(), scores);
    let recent = finals
        .iter()
        .filter_map(|g| lookups.team_game(team.id, g))
        .collect();

    Ok(Json(TeamPageDto {
        team: team.into(),
        roster,
        recent,
    }))
}
