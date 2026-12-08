//! `GET /api/teams`: teams with enough games in the past year to be real NBA
//! teams; `GET /api/teams/{id}`: roster and recent results.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::Days;
use courtside_domain::{GameId, TeamId, nba_game_date, season_start};

use crate::dto::{GameLookups, InjuryDto, RosterDto, TeamPageDto, TeamRef};
use crate::error::ApiError;
use crate::routes::parse_id;
use crate::state::AppState;

/// How many recent finals the team page lists.
const RECENT: i64 = 10;

/// Minimum games in the 365 days before today; hides one-off exhibition
/// opponents. A rolling window (not "this season") so the list is not empty
/// for the first weeks of every season.
const MIN_GAMES: i64 = 10;

/// Length of the `/api/teams` window, in days.
const WINDOW_DAYS: u64 = 365;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/teams", get(teams))
        .route("/teams/{id}", get(team_page))
}

async fn teams(State(state): State<AppState>) -> Result<Json<Vec<TeamRef>>, ApiError> {
    let today = nba_game_date((state.clock)());
    let since = today - Days::new(WINDOW_DAYS);
    let teams = state
        .store
        .teams_with_games_since(since, today, MIN_GAMES)
        .await?;
    Ok(Json(teams.iter().map(TeamRef::from).collect()))
}

async fn team_page(
    State(state): State<AppState>,
    Path(raw): Path<String>,
) -> Result<Json<TeamPageDto>, ApiError> {
    let id = parse_id(&raw, "team")?;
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
        .filter_map(|g| {
            let row = lookups.team_game(team.id, g);
            if row.is_none() {
                // `team_finals` only returns games with a final box, so both
                // scores should exist; a missing one means a corrupt box.
                tracing::warn!(game = g.id.0, team = team.id.0, "final without both scores");
            }
            row
        })
        .collect();

    Ok(Json(TeamPageDto {
        team: team.into(),
        roster,
        recent,
    }))
}
