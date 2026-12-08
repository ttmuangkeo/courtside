//! `GET /api/players/{id}`: current team and injury, injury history and this
//! season's game log with ESPN standard fantasy points.

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use courtside_domain::{
    BoxScoreLine, Game, PlayerId, ScoringSettings, nba_game_date, season_start,
};

use crate::dto::{GameLookups, InjuryDto, LogLineDto, PlayerPageDto};
use crate::error::ApiError;
use crate::state::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/players/{id}", get(player_page))
}

async fn player_page(
    State(state): State<AppState>,
    // Parsed by hand so a bad id yields a JSON 400, not axum's text rejection.
    Path(raw): Path<String>,
) -> Result<Json<PlayerPageDto>, ApiError> {
    let id = PlayerId(
        raw.parse::<i64>()
            .map_err(|_| ApiError::BadRequest(format!("invalid player id {raw:?}")))?,
    );
    let store = &state.store;
    let now = (state.clock)();
    let since = season_start(nba_game_date(now));

    let player = store.player(id).await?.ok_or(ApiError::NotFound)?;
    let lookups = GameLookups::new(store.teams().await?, Vec::new(), Default::default());
    let team = store
        .current_team(id, since)
        .await?
        .map(|t| lookups.team_ref(t));
    let current = store.injury_rows_as_of(now).await?;
    let history = store.injury_history(id).await?;
    let log = store
        .player_lines(id, since)
        .await?
        .iter()
        .map(|(game, line)| log_line(&lookups, game, line))
        .collect();

    Ok(Json(PlayerPageDto {
        player: (&player).into(),
        team,
        injury: InjuryDto::current(current.get(&id)),
        injury_history: history.iter().map(InjuryDto::from).collect(),
        log,
    }))
}

fn log_line(lookups: &GameLookups, game: &Game, line: &BoxScoreLine) -> LogLineDto {
    let home = game.home == line.team;
    let s = line.stats.as_ref();
    LogLineDto {
        game_id: game.id.0,
        date: nba_game_date(game.tip_at),
        opponent: lookups.team_ref(if home { game.away } else { game.home }),
        home,
        started: line.started,
        dnp: line.dnp.clone(),
        minutes: s.map(|s| s.minutes),
        pts: s.map(|s| s.pts),
        reb: s.map(|s| s.reb),
        ast: s.map(|s| s.ast),
        stl: s.map(|s| s.stl),
        blk: s.map(|s| s.blk),
        tov: s.map(|s| s.tov),
        fgm: s.map(|s| s.fgm),
        fga: s.map(|s| s.fga),
        tpm: s.map(|s| s.tpm),
        tpa: s.map(|s| s.tpa),
        ftm: s.map(|s| s.ftm),
        fta: s.map(|s| s.fta),
        fp: s.map(|s| ScoringSettings::espn_standard().fantasy_points(s)),
    }
}
