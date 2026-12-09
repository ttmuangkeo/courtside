//! `courtside-cli project --date <YYYY-MM-DD> [--json]`: tonight's scorecard.
//!
//! Data flow: [`scorecard`] loads the date's games (`Store::games_on`) and the
//! history ([`load_history`]), then hands both to
//! [`courtside_scorecard::project_day`] (the same code the web API uses), which
//! projects every game against the injury report as of `min(now, tip)`; then
//! [`render_scorecard`] (or JSON). Read-only: no migrations, no writes.

use std::fmt::Write as _;

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, Utc};
use comfy_table::{Table, presets};
use courtside_domain::{Game, GameStatus};
use courtside_projection::{Call, History, Note, Projection};
use courtside_scorecard::project_day;
use courtside_store::Store;

pub use courtside_scorecard::{
    InjuryReports, TeamLabels, load_history, missing_report_note, outs_from_statuses,
};

use crate::signed;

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
        print!(
            "{}",
            render_scorecard(&card.games, &card.history, &card.teams)
        );
    }
    Ok(())
}

/// The projected slate for one date, with the history it was projected from
/// (needed to render player names).
#[derive(Debug)]
pub struct Scorecard {
    pub history: History,
    /// Team abbreviations for the headers and the Team column.
    pub teams: TeamLabels,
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
    if games.is_empty() {
        return Ok(None);
    }

    let history = load_history(store).await?;
    let teams = TeamLabels::load(store).await?;
    let cards = project_day(store, &history, games, now).await?;
    let notes = cards.iter().filter_map(|c| c.note.clone()).collect();
    let games = cards.into_iter().map(|c| (c.game, c.projections)).collect();
    Ok(Some(Scorecard {
        history,
        teams,
        games,
        notes,
    }))
}

/// One table per game, under a header naming the matchup and the ET tip.
/// Columns: Player, Team, Base, Proj, Δ, Conf, Call (START/SIT) and the top two reasons, which
/// are the two adjustments with the largest |delta_fp| (ties keep the engine's
/// order; ones that would print as ±0.0 are skipped), one per line in the last
/// cell. A postponed/canceled game gets a one-line notice instead of a table.
/// Teams are shown by abbreviation (`BOS @ ATL`), from `teams`.
pub fn render_scorecard(
    games: &[(Game, Vec<Projection>)],
    h: &History,
    teams: &TeamLabels,
) -> String {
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
            let _ = writeln!(out, "{}: {what} - not projected", teams.matchup(game));
            continue;
        }
        let _ = writeln!(out, "{}", game_header(game, teams));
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
            "Call",
            "Top reasons",
        ]);
        for p in projections {
            let name = h
                .player(p.player)
                .map_or_else(|| format!("player {}", p.player.0), |pl| pl.name.clone());
            table.add_row([
                name,
                teams.team(p.team),
                format!("{:.1}", p.baseline_fp),
                format!("{:.1}", p.projected_fp),
                signed(p.delta, 1),
                format!("{:?}", p.confidence),
                call_cell(p),
                top_reasons(p, 2).join("\n"),
            ]);
        }
        let _ = writeln!(out, "{table}");
    }
    out
}

/// `START` / `SIT`, then ` · big night` / ` · quieter night` when noted, then
/// `+N min` on its own line when the player's minutes are bumped.
fn call_cell(p: &Projection) -> String {
    let mut s = match p.verdict.call {
        Call::Start => "START".to_string(),
        Call::Sit => "SIT".to_string(),
    };
    match p.verdict.note {
        Some(Note::BigNight) => s.push_str(" · big night"),
        Some(Note::QuieterNight) => s.push_str(" · quieter night"),
        None => {}
    }
    if p.minutes.bump {
        let _ = write!(s, "\n+{:.0} min", p.minutes.expected - p.minutes.usual);
    }
    s
}

/// `away @ home - 7:30 PM ET (2026-12-07)`, plus the status unless scheduled.
fn game_header(game: &Game, teams: &TeamLabels) -> String {
    let et = game.tip_at.with_timezone(&chrono_tz::America::New_York);
    let mut s = format!(
        "{} - {} ET ({})",
        teams.matchup(game),
        et.format("%-I:%M %p"),
        et.format("%Y-%m-%d"),
    );
    if game.status != GameStatus::Scheduled {
        let _ = write!(s, " [{:?}]", game.status);
    }
    s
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
