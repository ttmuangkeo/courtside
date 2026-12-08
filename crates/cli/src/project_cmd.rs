//! `courtside-cli project --date <YYYY-MM-DD> [--json]`: tonight's scorecard.
//!
//! Data flow ([`scorecard`]): `Store::games_on` + `Store::history_rows` ->
//! [`History::build`] -> one opponent-starter fit as of the date's first tip ->
//! per game, the OUT set from the injury report ([`outs_from_statuses`]) ->
//! [`project_game`]; then [`render_scorecard`] (or JSON). Read-only: no
//! migrations, no writes.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use comfy_table::{Table, presets};
use courtside_domain::{Game, GameStatus, InjuryStatus, PlayerId, ScoringSettings};
use courtside_projection::factors::fit_opp_starter;
use courtside_projection::{History, ModelParams, Projection, project_game};
use courtside_store::Store;

use crate::{HISTORY_SINCE, signed};

/// Run the command against `store` and print to stdout.
pub async fn run(store: &Store, date: NaiveDate, json: bool) -> Result<()> {
    let Some(card) = scorecard(store, date, Utc::now()).await? else {
        // Keep `--json` output parseable: an empty list, not prose.
        if json {
            println!("[]");
        } else {
            println!("no games on {date}");
        }
        return Ok(());
    };
    // Notes go to stderr so `--json` stays parseable.
    for note in &card.notes {
        eprintln!("{note}");
    }
    if json {
        // Postponed/canceled games carry no projections, so they drop out here.
        let all: Vec<&Projection> = card.games.iter().flat_map(|(_, ps)| ps).collect();
        println!("{}", serde_json::to_string_pretty(&all)?);
    } else {
        print!("{}", render_scorecard(&card.games, &card.history));
    }
    Ok(())
}

/// The projected slate for one date, with the history it was projected from
/// (needed to render player names).
#[derive(Debug)]
pub struct Scorecard {
    pub history: History,
    /// Games in tip order, each with its projections (sorted by delta desc).
    /// Postponed/canceled games are listed with no projections.
    pub games: Vec<(Game, Vec<Projection>)>,
    /// One [`missing_report_note`] per projected game whose injury report was
    /// empty (so nobody could be treated as OUT).
    pub notes: Vec<String>,
}

/// Project every game on `date` (ET). Each game's OUT set comes from the
/// injury report as of `min(now, tip)`: the report at tip for games already
/// played, the latest one for games still to come. Postponed/canceled games
/// are not projected. `None` when the date has no games.
pub async fn scorecard(
    store: &Store,
    date: NaiveDate,
    now: DateTime<Utc>,
) -> Result<Option<Scorecard>> {
    let games = store.games_on(date).await.context("load games")?;
    let Some(first_tip) = games.iter().map(|g| g.tip_at).min() else {
        return Ok(None);
    };

    let history = load_history(store).await?;
    let params = ModelParams::default();
    let opp = fit_opp_starter(&history, first_tip, &params);

    let mut reports = InjuryReports::default();
    let mut projected = Vec::with_capacity(games.len());
    let mut notes = Vec::new();
    for game in games {
        if game.status.is_dead() {
            projected.push((game, Vec::new()));
            continue;
        }
        let at = now.min(game.tip_at);
        let statuses = reports.at(store, at).await?;
        notes.extend(missing_report_note(&game, at, statuses));
        let outs = outs_from_statuses(&history, &game, statuses, &params);
        let projections = project_game(&history, &game, &outs, &opp, &params);
        projected.push((game, projections));
    }
    Ok(Some(Scorecard {
        history,
        games: projected,
        notes,
    }))
}

/// Every final game since [`HISTORY_SINCE`], indexed under ESPN standard scoring.
pub(crate) async fn load_history(store: &Store) -> Result<History> {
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
pub(crate) struct InjuryReports(HashMap<DateTime<Utc>, HashMap<PlayerId, InjuryStatus>>);

impl InjuryReports {
    /// Every player's status as of `at` (see `Store::injury_statuses_as_of`).
    pub(crate) async fn at(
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

/// One table per game, under a header naming the matchup and the ET tip.
/// Columns: Player, Team, Base, Proj, Δ, Conf and the top two reasons, which
/// are the two adjustments with the largest |delta_fp| (ties keep the engine's
/// order; ones that would print as ±0.0 are skipped), one per line in the last
/// cell. A postponed/canceled game gets a one-line notice instead of a table.
/// Teams are shown by id (`team 13`): the history index carries no
/// abbreviations.
pub fn render_scorecard(games: &[(Game, Vec<Projection>)], h: &History) -> String {
    let mut out = String::new();
    for (i, (game, projections)) in games.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if game.status.is_dead() {
            let what = match game.status {
                GameStatus::Postponed => "postponed",
                _ => "canceled",
            };
            let _ = writeln!(out, "{}: {what} - not projected", matchup(game));
            continue;
        }
        let _ = writeln!(out, "{}", game_header(game));
        if projections.is_empty() {
            out.push_str("  no projections (no rotation history for either team)\n");
            continue;
        }
        let mut table = Table::new();
        table.load_preset(presets::UTF8_FULL_CONDENSED).set_header([
            "Player",
            "Team",
            "Base",
            "Proj",
            "Δ",
            "Conf",
            "Top reasons",
        ]);
        for p in projections {
            let name = h
                .player(p.player)
                .map_or_else(|| format!("player {}", p.player.0), |pl| pl.name.clone());
            table.add_row([
                name,
                format!("team {}", p.team.0),
                format!("{:.1}", p.baseline_fp),
                format!("{:.1}", p.projected_fp),
                signed(p.delta, 1),
                format!("{:?}", p.confidence),
                top_reasons(p, 2).join("\n"),
            ]);
        }
        let _ = writeln!(out, "{table}");
    }
    out
}

/// `away @ home - 7:30 PM ET (2026-12-07)`, plus the status unless scheduled.
fn game_header(game: &Game) -> String {
    let et = game.tip_at.with_timezone(&chrono_tz::America::New_York);
    let mut s = format!(
        "{} - {} ET ({})",
        matchup(game),
        et.format("%-I:%M %p"),
        et.format("%Y-%m-%d"),
    );
    if game.status != GameStatus::Scheduled {
        let _ = write!(s, " [{:?}]", game.status);
    }
    s
}

/// `team <away> @ team <home>`.
fn matchup(game: &Game) -> String {
    format!("team {} @ team {}", game.away.0, game.home.0)
}

/// An adjustment smaller than this (in FP) would print as `±0.0`; it is not
/// worth a reason slot. Same threshold the engine uses for Minutes.
const MIN_REASON_DELTA_FP: f64 = 0.05;

/// The `n` reasons with the largest |delta_fp|, ignoring ones below
/// [`MIN_REASON_DELTA_FP`]; a stable sort keeps the engine's (factor) order
/// among ties.
fn top_reasons(p: &Projection, n: usize) -> Vec<&str> {
    let mut adj: Vec<_> = p
        .adjustments
        .iter()
        .filter(|a| a.delta_fp.abs() >= MIN_REASON_DELTA_FP)
        .collect();
    adj.sort_by(|a, b| b.delta_fp.abs().total_cmp(&a.delta_fp.abs()));
    adj.into_iter().take(n).map(|a| a.reason.as_str()).collect()
}
