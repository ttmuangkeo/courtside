//! `GET /api/games/{id}`: the matchup screen's data. The whole day is
//! projected once (and cached) so the opponent-starter fit matches the CLI;
//! this handler picks the requested game's card and adds the team strip.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use chrono::{DateTime, Utc};
use courtside_domain::{
    Game, GameId, InjuryStatus, PlayerId, Position, TeamId, nba_game_date, season_start,
};
use courtside_projection::{
    Adjustment, Call, Confidence, Factor, History, ModelParams, Note, Projection, STRIP_POSITIONS,
    dvp_allowed, league_pace, team_pace,
};
use courtside_scorecard::{GameCard, project_day};
use courtside_store::{InjuryRow, Store};

use crate::dto::{
    AdjustmentDto, DvpDto, FreedDto, GameLookups, MatchupDto, MinutesDto, OutDto, PlayerRef,
    ProjectionDto, RecordDto, SideDto, StripDto, VerdictDto,
};
use crate::error::ApiError;
use crate::routes::parse_id;
use crate::state::{AppState, DayKey};

pub fn router() -> Router<AppState> {
    Router::new().route("/games/{id}", get(matchup))
}

/// How many recent finals the last-N record covers.
const LAST_N: i64 = 10;

async fn matchup(
    State(state): State<AppState>,
    Path(raw): Path<String>,
) -> Result<Json<MatchupDto>, ApiError> {
    let id = parse_id(&raw, "game")?;
    let store = &state.store;
    let game = store.game(GameId(id)).await?.ok_or(ApiError::NotFound)?;
    let now = (state.clock)();

    let (cards, history) = day_cards(&state, &game, now).await?;
    let card = cards
        .iter()
        .find(|c| c.game.id == game.id)
        .ok_or_else(|| anyhow::anyhow!("game {id} missing from its day's slate"))?;

    let finals_home = store.team_finals(game.home, game.tip_at, LAST_N).await?;
    let finals_away = store.team_finals(game.away, game.tip_at, LAST_N).await?;
    let series = store
        .series(
            game.home,
            game.away,
            season_start(nba_game_date(game.tip_at)),
            game.tip_at,
        )
        .await?;

    let mut score_ids: Vec<GameId> = [&finals_home, &finals_away, &series]
        .into_iter()
        .flatten()
        .map(|g| g.id)
        .collect();
    score_ids.push(game.id);
    let scores = store.team_scores(&score_ids).await?;
    let lookups = GameLookups::new(store.teams().await?, store.venues().await?, scores.clone());

    let params = ModelParams::default();
    let side = |team: TeamId, finals: &[Game]| SideDto {
        team: lookups.team_ref(team),
        last10: record(team, finals, &scores),
        pace: None,
        pace_games: 0,
        dvp: Vec::new(),
    };
    let mut home = side(game.home, &finals_home);
    let mut away = side(game.away, &finals_away);
    fill_pace_and_dvp(&mut home, &history, game.tip_at, &params);
    fill_pace_and_dvp(&mut away, &history, game.tip_at, &params);

    let as_of = now.min(game.tip_at);
    let report = store.injury_rows_as_of(as_of).await?;
    let names = PlayerNames::new(&history, store);
    Ok(Json(MatchupDto {
        game: lookups.game_dto(&game),
        strip: StripDto {
            home,
            away,
            league_pace: league_pace(&history, game.tip_at, &params),
            series: series.iter().map(|g| lookups.game_dto(g)).collect(),
        },
        outs: names.outs(card, &report).await?,
        projections: names.projections(&card.projections).await?,
        notes: card
            .note
            .as_ref()
            .map(|_| missing_report_display(as_of))
            .into_iter()
            .collect(),
    }))
}

/// The UI's wording of the engine's missing-report note. Built from this
/// request's as-of instant: the cached card's note carries the instant of the
/// request that first computed it, and the engine's text is meant for the CLI.
fn missing_report_display(as_of: DateTime<Utc>) -> String {
    format!(
        "No injury report on file as of {} \u{2014} nobody is treated as OUT.",
        as_of.format("%Y-%m-%d %H:%M UTC")
    )
}

/// The projected slate for `game`'s date, from the day cache, and the history
/// it was projected from.
async fn day_cards(
    state: &AppState,
    game: &Game,
    now: DateTime<Utc>,
) -> Result<(Arc<Vec<GameCard>>, Arc<History>), ApiError> {
    let store = &state.store;
    let date = nba_game_date(game.tip_at);
    let (history, version) = state.history.get(store).await?;
    let games = store.games_on(date).await?;
    // `now` is deliberately not in the key. It only selects the injury
    // report as of `min(now, tip)`; with a real clock every snapshot is
    // observed at or before `now`, so the report can only change when a new
    // snapshot lands (the latest `observed_at` below) or a game's status
    // changes (tip passes, game ends), and both of those are in the key.
    let key: DayKey = (
        date,
        version,
        store.latest_injury_observed_at().await?,
        games.iter().map(|g| (g.id, g.status.as_espn())).collect(),
    );
    let cards = state
        .days
        .get_or_compute(key, || project_day(store, &history, games, now))
        .await?;
    Ok((cards, history))
}

/// Wins and losses of `team` over `finals` (its recent finished games).
fn record(team: TeamId, finals: &[Game], scores: &HashMap<(GameId, TeamId), u32>) -> RecordDto {
    let mut rec = RecordDto { wins: 0, losses: 0 };
    for g in finals {
        let opp = if g.home == team { g.away } else { g.home };
        let (Some(mine), Some(theirs)) = (scores.get(&(g.id, team)), scores.get(&(g.id, opp)))
        else {
            continue;
        };
        match mine.cmp(theirs) {
            std::cmp::Ordering::Greater => rec.wins += 1,
            std::cmp::Ordering::Less => rec.losses += 1,
            std::cmp::Ordering::Equal => {}
        }
    }
    rec
}

/// Pace and defense-versus-position for one side, as of `tip`; positions
/// without data are left out.
fn fill_pace_and_dvp(side: &mut SideDto, h: &History, tip: DateTime<Utc>, params: &ModelParams) {
    let team = TeamId(side.team.id);
    if let Some((pace, games)) = team_pace(h, team, tip, params) {
        side.pace = Some(pace);
        side.pace_games = games;
    }
    side.dvp = STRIP_POSITIONS
        .iter()
        .filter_map(|&pos| {
            dvp_allowed(h, team, pos, tip, params).map(|(raw, games)| DvpDto {
                position: pos.as_str(),
                pct: raw * 100.0,
                games,
            })
        })
        .collect();
}

/// Resolves player names and positions: the history first, the store as a
/// fallback for players who have no games yet.
struct PlayerNames<'a> {
    history: &'a History,
    store: &'a Store,
}

impl<'a> PlayerNames<'a> {
    fn new(history: &'a History, store: &'a Store) -> Self {
        Self { history, store }
    }

    async fn player_ref(&self, id: PlayerId) -> Result<PlayerRef, ApiError> {
        let (name, position): (String, Option<Position>) = match self.history.player(id) {
            Some(p) => (p.name.clone(), p.position),
            None => match self.store.player(id).await? {
                Some(p) => (p.name, p.position),
                None => (id.0.to_string(), None),
            },
        };
        Ok(PlayerRef {
            id: id.0,
            name,
            position: position.map(|p| p.as_str().to_string()),
        })
    }

    async fn outs(
        &self,
        card: &GameCard,
        report: &HashMap<PlayerId, InjuryRow>,
    ) -> Result<Vec<OutDto>, ApiError> {
        let mut outs = Vec::with_capacity(card.outs.len());
        for &id in &card.outs {
            let row = report.get(&id);
            // `project_day` only lists players whose team at the tip is known.
            let team = self
                .history
                .current_team(id, card.game.tip_at)
                .ok_or_else(|| anyhow::anyhow!("OUT player {} has no team at tip", id.0))?;
            outs.push(OutDto {
                player: self.player_ref(id).await?,
                team_id: team.0,
                status: row.map_or_else(|| InjuryStatus::Out.as_str(), |r| r.status.as_str()),
                comment: row.and_then(|r| r.comment.clone()),
            });
        }
        Ok(outs)
    }

    async fn projections(&self, ps: &[Projection]) -> Result<Vec<ProjectionDto>, ApiError> {
        let mut out = Vec::with_capacity(ps.len());
        for p in ps {
            let mut freed_by = Vec::with_capacity(p.minutes.freed_by.len());
            for &(id, minutes) in &p.minutes.freed_by {
                freed_by.push(FreedDto {
                    player: self.player_ref(id).await?,
                    minutes,
                });
            }
            out.push(ProjectionDto {
                player: self.player_ref(p.player).await?,
                team_id: p.team.0,
                baseline_fp: p.baseline_fp,
                projected_fp: p.projected_fp,
                delta: p.delta,
                confidence: confidence_label(p.confidence),
                adjustments: p.adjustments.iter().map(adjustment_dto).collect(),
                verdict: VerdictDto {
                    call: match p.verdict.call {
                        Call::Start => "start",
                        Call::Sit => "sit",
                    },
                    note: p.verdict.note.map(|n| match n {
                        Note::BigNight => "big_night",
                        Note::QuieterNight => "quieter_night",
                    }),
                    driver: p.verdict.driver.map(factor_label),
                },
                minutes: MinutesDto {
                    usual: p.minutes.usual,
                    expected: p.minutes.expected,
                    bump: p.minutes.bump,
                    freed_by,
                },
            });
        }
        Ok(out)
    }
}

fn confidence_label(c: Confidence) -> &'static str {
    match c {
        Confidence::Low => "low",
        Confidence::Medium => "medium",
        Confidence::High => "high",
    }
}

fn factor_label(f: Factor) -> &'static str {
    match f {
        Factor::Minutes => "minutes",
        Factor::Usage => "usage",
        Factor::Dvp => "dvp",
        Factor::OppStarterOut => "opp_starter_out",
        Factor::Pace => "pace",
        Factor::HeadToHead => "head_to_head",
        Factor::Arena => "arena",
    }
}

fn adjustment_dto(a: &Adjustment) -> AdjustmentDto {
    AdjustmentDto {
        factor: factor_label(a.factor),
        delta_fp: a.delta_fp,
        n: a.n,
        kept: a.kept,
        reason: a.reason.clone(),
    }
}
