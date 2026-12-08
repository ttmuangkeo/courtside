//! The scorecard pipeline shared by the CLI and the API: load history, read
//! injury reports as of an instant, apply the OUT rule and project each game.
//! Read-only.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{Game, InjuryStatus, PlayerId, ScoringSettings};
use courtside_projection::factors::fit_opp_starter;
use courtside_projection::{History, ModelParams, Projection, project_game};
use courtside_store::Store;

/// Earliest game date loaded into the projection engine's history (before the
/// start of the 2023-24 season). Shared by `project` and `backtest` so both see
/// the same history.
pub const HISTORY_SINCE: NaiveDate = NaiveDate::from_ymd_opt(2023, 10, 1).expect("valid date");

/// One game of a projected slate.
#[derive(Debug)]
pub struct GameCard {
    pub game: Game,
    /// Sorted by delta desc; empty for postponed/canceled games.
    pub projections: Vec<Projection>,
    /// Players treated as OUT for this game, ascending by id.
    pub outs: Vec<PlayerId>,
    /// A [`missing_report_note`] when the injury report was empty.
    pub note: Option<String>,
}

/// Project every game in `games`. Each game's OUT set comes from the injury
/// report as of `min(now, tip)`: the report at tip for games already played,
/// the latest one for games still to come. Postponed/canceled games get empty
/// projections, no outs and no note. One opponent-starter fit is shared, as of
/// the earliest tip.
pub async fn project_day(
    store: &Store,
    history: &History,
    games: Vec<Game>,
    now: DateTime<Utc>,
) -> Result<Vec<GameCard>> {
    let Some(first_tip) = games.iter().map(|g| g.tip_at).min() else {
        return Ok(Vec::new());
    };
    let params = ModelParams::default();
    let opp = fit_opp_starter(history, first_tip, &params);

    let mut reports = InjuryReports::default();
    let mut cards = Vec::with_capacity(games.len());
    for game in games {
        if game.status.is_dead() {
            cards.push(GameCard {
                game,
                projections: Vec::new(),
                outs: Vec::new(),
                note: None,
            });
            continue;
        }
        let at = now.min(game.tip_at);
        let statuses = reports.at(store, at).await?;
        let note = missing_report_note(&game, at, statuses);
        let outs = outs_from_statuses(history, &game, statuses, &params);
        let projections = project_game(history, &game, &outs, &opp, &params);
        let mut outs: Vec<PlayerId> = outs.into_iter().collect();
        outs.sort();
        cards.push(GameCard {
            game,
            projections,
            outs,
            note,
        });
    }
    Ok(cards)
}

/// Every final game since [`HISTORY_SINCE`], indexed under ESPN standard scoring.
pub async fn load_history(store: &Store) -> Result<History> {
    let rows = store
        .history_rows(HISTORY_SINCE)
        .await
        .context("load history")?;
    Ok(History::build(
        rows.games,
        rows.lines,
        rows.players,
        &ScoringSettings::espn_standard(),
    ))
}

/// Injury reports keyed by instant, each fetched from the store once.
#[derive(Default)]
pub struct InjuryReports(HashMap<DateTime<Utc>, HashMap<PlayerId, InjuryStatus>>);

impl InjuryReports {
    /// Every player's status as of `at` (see `Store::injury_statuses_as_of`).
    pub async fn at(
        &mut self,
        store: &Store,
        at: DateTime<Utc>,
    ) -> Result<&HashMap<PlayerId, InjuryStatus>> {
        Ok(match self.0.entry(at) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => e.insert(
                store
                    .injury_statuses_as_of(at)
                    .await
                    .context("load injury statuses")?,
            ),
        })
    }
}

/// A note when the injury report used for `game` (as of `at`) is empty: then
/// nobody can be OUT, which usually means `at` predates live injury polling
/// rather than a fully healthy league.
pub fn missing_report_note(
    game: &Game,
    at: DateTime<Utc>,
    statuses: &HashMap<PlayerId, InjuryStatus>,
) -> Option<String> {
    statuses.is_empty().then(|| {
        format!(
            "note: no injury report on file as of {} for {}; nobody is treated as OUT",
            at.format("%Y-%m-%d %H:%M UTC"),
            matchup(game),
        )
    })
}

/// The as-of OUT rule shared by `project` and `backtest --mode asof`: a player
/// is OUT for `game` when his status in `statuses` is one of
/// `params.absent_statuses` and his team as of the tip
/// ([`History::current_team`], i.e. his last line before it) is the home or
/// away team. `Player.team` is deliberately not used: it is today's team, so
/// it would be wrong for past games after a trade.
pub fn outs_from_statuses(
    h: &History,
    game: &Game,
    statuses: &HashMap<PlayerId, InjuryStatus>,
    params: &ModelParams,
) -> HashSet<PlayerId> {
    statuses
        .iter()
        .filter(|(_, s)| params.absent_statuses.contains(s))
        .map(|(&p, _)| p)
        .filter(|&p| {
            h.current_team(p, game.tip_at)
                .is_some_and(|t| t == game.home || t == game.away)
        })
        .collect()
}

/// `team <away> @ team <home>`.
pub fn matchup(game: &Game) -> String {
    format!("team {} @ team {}", game.away.0, game.home.0)
}
