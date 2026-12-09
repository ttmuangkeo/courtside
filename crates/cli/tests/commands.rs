//! Pure parts of the `project` and `backtest` commands: argument parsing, the
//! as-of OUT rule and the scorecard/report rendering. No database.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use clap::Parser;
use courtside_cli::backtest_cmd::{self, InjuryCoverage, Mode};
use courtside_cli::project_cmd::{
    TeamLabels, missing_report_note, outs_from_statuses, render_scorecard,
};
use courtside_cli::{Cli, Command};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryStatus, Player, PlayerId, Position,
    ScoringSettings, StatLine, Team, TeamId, VenueId,
};
use courtside_projection::{
    Adjustment, BacktestReport, Call, Confidence, Factor, FactorAblation, History, MinutesOutlook,
    ModelParams, Projection, verdict::verdict,
};

const HOME: TeamId = TeamId(13);
const AWAY: TeamId = TeamId(7);
const OTHER: TeamId = TeamId(99);

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn game(id: i64, tip: &str, status: GameStatus) -> Game {
    Game {
        id: GameId(id),
        tip_at: t(tip),
        home: HOME,
        away: AWAY,
        venue: Some(VenueId(1)),
        status,
    }
}

fn player(id: i64, name: &str, team: TeamId) -> Player {
    Player {
        id: PlayerId(id),
        name: name.to_string(),
        position: Position::from_espn("G"),
        team: Some(team),
    }
}

fn line(game: i64, player: i64, team: TeamId, pts: u16) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team,
        started: true,
        dnp: None,
        stats: Some(StatLine {
            minutes: 30,
            pts,
            fgm: 0,
            fga: 0,
            tpm: 0,
            tpa: 0,
            ftm: 0,
            fta: 0,
            oreb: 0,
            dreb: 0,
            reb: 0,
            ast: 0,
            stl: 0,
            blk: 0,
            tov: 0,
            pf: 0,
            plus_minus: 0,
        }),
    }
}

/// Two final games (Dec 1 and Dec 3, ET dates Nov 30 and Dec 2). Players: 1 Jalen Home (HOME),
/// 2 Avery Away (AWAY), 3 Traded Guy (`Player.team` is OTHER, but his only line is for HOME, so
/// as of any later tip he is on HOME), 4 Elsewhere (no lines at all).
/// Abbreviations for the home and away teams; `OTHER` is deliberately unknown.
fn labels() -> TeamLabels {
    TeamLabels::new([
        Team {
            id: HOME,
            abbreviation: "ATL".into(),
            name: "Atlanta".into(),
        },
        Team {
            id: AWAY,
            abbreviation: "BOS".into(),
            name: "Boston".into(),
        },
    ])
}

#[test]
fn team_labels_fall_back_to_id() {
    // Proves an unknown team still gets a readable label instead of a panic or blank.
    let l = labels();
    assert_eq!(l.team(HOME), "ATL");
    assert_eq!(l.team(OTHER), "team 99");
    let g = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    assert_eq!(l.matchup(&g), "BOS @ ATL");
}

fn history() -> History {
    let games = vec![
        game(1, "2026-12-01T00:30:00Z", GameStatus::Final),
        game(2, "2026-12-03T00:30:00Z", GameStatus::Final),
    ];
    let lines = vec![
        line(1, 1, HOME, 20),
        line(1, 2, AWAY, 18),
        line(1, 3, HOME, 10),
        line(2, 1, HOME, 22),
        line(2, 2, AWAY, 16),
    ];
    let players = vec![
        player(1, "Jalen Home", HOME),
        player(2, "Avery Away", AWAY),
        player(3, "Traded Guy", OTHER),
        player(4, "Elsewhere", OTHER),
    ];
    History::build(games, lines, players, &ScoringSettings::espn_standard())
}

#[test]
fn render_scorecard_shows_reasons() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let adjustments = vec![
        Adjustment {
            factor: Factor::Arena,
            delta_fp: 0.4,
            n: 5,
            kept: 0.2,
            reason: "+0.4: plays well in this arena".to_string(),
        },
        Adjustment {
            factor: Factor::Minutes,
            delta_fp: 2.7,
            n: 10,
            kept: 1.0,
            reason: "+2.7: more minutes with a teammate out".to_string(),
        },
    ];
    let proj = Projection {
        game: tonight.id,
        player: PlayerId(1),
        team: HOME,
        baseline_fp: 21.0,
        projected_fp: 24.1,
        delta: 3.1,
        confidence: Confidence::High,
        verdict: verdict(24.1, 3.1, &adjustments, &ModelParams::default().verdict),
        minutes: MinutesOutlook {
            usual: 20.0,
            expected: 29.0,
            bump: true,
            freed_by: vec![],
        },
        adjustments,
    };
    let out = render_scorecard(&[(tonight, vec![proj])], &h, &labels());

    assert!(out.contains("Jalen Home"), "{out}");
    assert!(out.contains("+3.1"), "{out}");
    assert!(
        out.contains("+2.7: more minutes with a teammate out"),
        "{out}"
    );
    assert!(out.contains("+0.4: plays well in this arena"), "{out}");
    assert!(out.contains("┆ ATL "), "{out}");
    assert!(out.contains("High"), "{out}");
    assert!(out.contains("Call"), "{out}");
    assert!(out.contains("START · big night"), "{out}");
    assert!(out.contains("+9 min"), "{out}");
    // Header: the matchup and the ET tip (00:30Z on Dec 8 is 7:30 PM EST on Dec 7).
    assert!(out.contains("BOS @ ATL"), "{out}");
    assert!(out.contains("7:30 PM ET"), "{out}");
    // Largest |delta_fp| first.
    let minutes = out.find("+2.7: more minutes").unwrap();
    let arena = out.find("+0.4: plays well").unwrap();
    assert!(minutes < arena, "{out}");
}

#[test]
fn render_scorecard_game_without_projections() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let out = render_scorecard(&[(tonight, vec![])], &h, &labels());
    assert!(out.contains("BOS @ ATL"), "{out}");
    assert!(out.contains("no projections"), "{out}");
}

#[test]
fn backtest_cmd_parses_args() {
    let missing = Cli::try_parse_from([
        "courtside-cli",
        "backtest",
        "--from",
        "2026-12-01",
        "--to",
        "2026-12-06",
    ]);
    assert!(missing.is_err(), "--mode must be required");

    let cli = Cli::try_parse_from([
        "courtside-cli",
        "backtest",
        "--from",
        "2026-12-01",
        "--to",
        "2026-12-06",
        "--mode",
        "asof",
    ])
    .expect("--mode asof parses");
    match cli.command {
        Command::Backtest {
            from,
            to,
            mode,
            json,
            set,
            no_ablation,
        } => {
            assert!(set.is_empty());
            assert!(!no_ablation);
            assert_eq!(from.to_string(), "2026-12-01");
            assert_eq!(to.to_string(), "2026-12-06");
            assert_eq!(mode, Mode::Asof);
            assert_eq!(json, None);
        }
        _ => panic!("expected backtest"),
    }

    let cli = Cli::try_parse_from([
        "courtside-cli",
        "backtest",
        "--from",
        "2026-12-01",
        "--to",
        "2026-12-06",
        "--mode",
        "hindsight",
        "--json",
        "out.json",
    ])
    .expect("--mode hindsight --json parses");
    assert!(matches!(
        cli.command,
        Command::Backtest { mode: Mode::Hindsight, json: Some(ref p), .. } if p.to_str() == Some("out.json")
    ));

    assert!(
        Cli::try_parse_from([
            "courtside-cli",
            "backtest",
            "--from",
            "2026-12-01",
            "--to",
            "2026-12-06",
            "--mode",
            "live"
        ])
        .is_err()
    );
}

#[test]
fn backtest_set_overrides_parse_and_apply() {
    // Proves `--set key=value` (repeatable) reaches ModelParams, and that unknown or
    // non-tunable keys and bad values are rejected at parse time.
    let args = |extra: &[&str]| {
        let mut v = vec![
            "courtside-cli",
            "backtest",
            "--from",
            "2024-10-22",
            "--to",
            "2025-04-13",
            "--mode",
            "hindsight",
        ];
        v.extend_from_slice(extra);
        Cli::try_parse_from(v)
    };
    let cli = args(&[
        "--set",
        "k_dvp=40",
        "--set",
        "half_life_games=8",
        "--no-ablation",
    ])
    .expect("parses");
    let Command::Backtest {
        set, no_ablation, ..
    } = cli.command
    else {
        panic!("expected backtest");
    };
    assert!(no_ablation);
    let params = backtest_cmd::params_with(&set);
    assert_eq!(params.k_dvp, 40.0);
    assert_eq!(params.half_life_games, 8.0);
    assert_eq!(params.k_usage, ModelParams::default().k_usage);

    for bad in ["k_dvp", "k_dvp=abc", "k_dvp=-1", "max_minutes=48", "=3"] {
        assert!(args(&["--set", bad]).is_err(), "{bad} should be rejected");
    }
}

#[test]
fn project_cmd_parses_args() {
    let cli = Cli::try_parse_from(["courtside-cli", "project", "--date", "2026-12-07", "--json"])
        .expect("project parses");
    assert!(matches!(cli.command, Command::Project { json: true, .. }));
    assert!(Cli::try_parse_from(["courtside-cli", "project"]).is_err());
}

#[test]
fn outs_filter_by_status_and_team_as_of_tip() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let statuses: HashMap<PlayerId, InjuryStatus> = [
        (PlayerId(1), InjuryStatus::Out),          // HOME, out -> OUT
        (PlayerId(2), InjuryStatus::Questionable), // AWAY, questionable -> plays
        (PlayerId(3), InjuryStatus::Doubtful), // last line for HOME (Player.team is OTHER) -> OUT
        (PlayerId(4), InjuryStatus::Out),      // no lines: not on either team as of tip
        (PlayerId(5), InjuryStatus::Out),      // unknown player
    ]
    .into_iter()
    .collect();

    let outs = outs_from_statuses(&h, &tonight, &statuses, &ModelParams::default());
    let want: HashSet<PlayerId> = [PlayerId(1), PlayerId(3)].into_iter().collect();
    assert_eq!(outs, want);
}

#[test]
fn outs_use_team_as_of_the_tip_not_later() {
    let h = history();
    // Before the first game nobody has a line, so nobody is on either team yet.
    let early = game(0, "2026-11-30T00:30:00Z", GameStatus::Scheduled);
    let statuses: HashMap<PlayerId, InjuryStatus> =
        [(PlayerId(1), InjuryStatus::Out)].into_iter().collect();
    assert!(outs_from_statuses(&h, &early, &statuses, &ModelParams::default()).is_empty());
}

#[test]
fn render_report_shows_ablation_delta() {
    let report = BacktestReport {
        mode: "asof".to_string(),
        games: 12,
        player_games: 240,
        mae_model: 7.5,
        mae_baseline: 7.9,
        rmse_model: 9.25,
        rmse_baseline: 9.75,
        bias_model: -0.25,
        bias_baseline: 0.5,
        ablation: vec![
            FactorAblation {
                factor: Factor::Minutes,
                mae_without: 7.8,
                bias_without: 0.125,
            },
            FactorAblation {
                factor: Factor::Arena,
                mae_without: 7.45,
                bias_without: 0.125,
            },
        ],
    };
    let out = backtest_cmd::render_report(&report, None);
    for want in [
        "asof", "12", "240", "7.500", "7.900", "9.250", "9.750", "-0.250", "+0.500", "+0.125",
        "Minutes", "7.800", "+0.300", "Arena", "7.450", "-0.050",
    ] {
        assert!(out.contains(want), "missing {want}: {out}");
    }
    assert!(!out.contains("No injury report"), "{out}");

    let coverage = InjuryCoverage {
        games: 12,
        without_report: 5,
    };
    let out = backtest_cmd::render_report(&report, Some(coverage));
    assert!(out.contains("No injury report"), "{out}");
    assert!(out.contains("5 of 12 games"), "{out}");
}

#[test]
fn injury_coverage_warns_only_when_reports_are_missing() {
    let full = InjuryCoverage {
        games: 1230,
        without_report: 0,
    };
    assert_eq!(full.warning(), None);
    let partial = InjuryCoverage {
        games: 1230,
        without_report: 812,
    };
    let w = partial.warning().expect("warning");
    assert!(w.starts_with("warning: 812 of 1230 games"), "{w}");
    assert!(w.contains("live polling"), "{w}");
}

#[test]
fn missing_report_note_only_for_an_empty_report() {
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let at = t("2026-12-07T20:00:00Z");
    let note = missing_report_note(&tonight, at, &HashMap::new(), &labels()).expect("note");
    assert!(note.contains("no injury report"), "{note}");
    assert!(note.contains("BOS @ ATL"), "{note}");
    assert!(note.contains("2026-12-07 20:00 UTC"), "{note}");

    let some: HashMap<PlayerId, InjuryStatus> = [(PlayerId(1), InjuryStatus::Questionable)]
        .into_iter()
        .collect();
    assert_eq!(missing_report_note(&tonight, at, &some, &labels()), None);
}

#[test]
fn render_scorecard_skips_dead_games() {
    let h = history();
    let postponed = game(4, "2026-12-08T00:30:00Z", GameStatus::Postponed);
    let canceled = game(5, "2026-12-08T03:00:00Z", GameStatus::Canceled);
    let out = render_scorecard(&[(postponed, vec![]), (canceled, vec![])], &h, &labels());
    assert!(
        out.contains("BOS @ ATL: postponed - not projected"),
        "{out}"
    );
    assert!(out.contains("BOS @ ATL: canceled - not projected"), "{out}");
    assert!(!out.contains("Player"), "no table for dead games: {out}");
}

#[test]
fn render_scorecard_ignores_negligible_reasons() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let adj = |factor, delta_fp: f64, reason: &str| Adjustment {
        factor,
        delta_fp,
        n: 5,
        kept: 1.0,
        reason: reason.to_string(),
    };
    // The tiny ones are larger in list order and would tie for slot two.
    let adjustments = vec![
        adj(Factor::Dvp, -0.04, "-0.0: tiny dvp"),
        adj(Factor::Pace, 0.049, "+0.0: tiny pace"),
        adj(Factor::Arena, 0.3, "+0.3: real arena"),
    ];
    let proj = Projection {
        game: tonight.id,
        player: PlayerId(1),
        team: HOME,
        baseline_fp: 21.0,
        projected_fp: 21.3,
        delta: 0.3,
        confidence: Confidence::Medium,
        verdict: verdict(21.3, 0.3, &adjustments, &ModelParams::default().verdict),
        minutes: MinutesOutlook {
            usual: 30.0,
            expected: 30.0,
            bump: false,
            freed_by: vec![],
        },
        adjustments,
    };
    let out = render_scorecard(&[(tonight, vec![proj])], &h, &labels());
    assert!(out.contains("+0.3: real arena"), "{out}");
    assert!(!out.contains("tiny dvp"), "{out}");
    assert!(!out.contains("tiny pace"), "{out}");
}

fn verdict_projection(projected: f64, delta: f64) -> Projection {
    let adjustments = vec![Adjustment {
        factor: Factor::Arena,
        delta_fp: delta,
        n: 5,
        kept: 0.5,
        reason: format!("{delta:+.1}: arena"),
    }];
    Projection {
        game: GameId(3),
        player: PlayerId(1),
        team: HOME,
        baseline_fp: projected - delta,
        projected_fp: projected,
        delta,
        confidence: Confidence::Medium,
        verdict: verdict(
            projected,
            delta,
            &adjustments,
            &ModelParams::default().verdict,
        ),
        minutes: MinutesOutlook {
            usual: 30.0,
            expected: 30.0,
            bump: false,
            freed_by: vec![],
        },
        adjustments,
    }
}

#[test]
fn render_scorecard_sit_without_bump() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let proj = verdict_projection(20.0, 1.0);
    assert_eq!(proj.verdict.call, Call::Sit);
    let out = render_scorecard(&[(tonight, vec![proj])], &h, &labels());
    assert!(out.contains("SIT"), "{out}");
    assert!(!out.contains(" min"), "{out}");
}

#[test]
fn render_scorecard_quieter_night_start() {
    let h = history();
    let tonight = game(3, "2026-12-08T00:30:00Z", GameStatus::Scheduled);
    let proj = verdict_projection(40.0, -3.5);
    assert_eq!(proj.verdict.call, Call::Start);
    let out = render_scorecard(&[(tonight, vec![proj])], &h, &labels());
    assert!(out.contains("START · quieter night"), "{out}");
}
