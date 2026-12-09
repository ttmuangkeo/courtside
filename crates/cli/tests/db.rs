//! End-to-end through Postgres: store -> HistoryRows -> History -> engine, for
//! `project` (as-of injury OUTs) and `backtest` (hindsight vs. as-of).

use chrono::{DateTime, Duration, NaiveDate, Utc};
use courtside_cli::backtest_cmd::{self, InjuryCoverage, Mode};
use courtside_cli::project_cmd::{render_scorecard, scorecard};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId,
};
use courtside_store::Store;
use sqlx::PgPool;

const HOME: TeamId = TeamId(1);
const AWAY: TeamId = TeamId(2);
/// Final games 1..=10 tip at 00:30Z on Nov 25..Dec 4 (ET dates Nov 24..Dec 3).
const FINALS: i64 = 10;
/// Tonight: 00:30Z Dec 8 = 7:30 PM ET Dec 7, not played yet.
const TONIGHT: GameId = GameId(11);

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn stat(pts: u16) -> StatLine {
    StatLine {
        minutes: 30,
        pts,
        fgm: 0,
        fga: 10,
        tpm: 0,
        tpa: 0,
        ftm: 0,
        fta: 2,
        oreb: 1,
        dreb: 4,
        reb: 5,
        ast: 3,
        stl: 1,
        blk: 0,
        tov: 2,
        pf: 2,
        plus_minus: 0,
    }
}

fn roster(team: TeamId) -> Vec<PlayerId> {
    (1..=5).map(|i| PlayerId(team.0 * 100 + i)).collect()
}

fn injury(player: PlayerId, team: TeamId, status: InjuryStatus) -> InjuryReport {
    InjuryReport {
        player,
        team: Some(team),
        status,
        comment: None,
    }
}

/// Two five-man teams, ten final games with every player playing, tonight's
/// unplayed game. Injury reports: player 102 Out from Nov 30 12:00Z on, player
/// 101 Out from Dec 6 12:00Z, player 201 Questionable from Dec 6 12:00Z.
async fn seed(store: &Store) {
    store
        .upsert_teams(&[
            Team {
                id: HOME,
                abbreviation: "HOM".into(),
                name: "Home".into(),
            },
            Team {
                id: AWAY,
                abbreviation: "AWY".into(),
                name: "Away".into(),
            },
        ])
        .await
        .unwrap();
    let positions = ["PG", "SG", "SF", "PF", "C"];
    let players: Vec<Player> = [HOME, AWAY]
        .into_iter()
        .flat_map(|team| {
            roster(team)
                .into_iter()
                .zip(positions)
                .map(move |(id, pos)| Player {
                    id,
                    name: format!("Player {}", id.0),
                    position: Position::from_espn(pos),
                    team: Some(team),
                })
        })
        .collect();
    store.upsert_players(&players).await.unwrap();

    let first = t("2026-11-25T00:30:00Z");
    let mut games: Vec<Game> = (0..FINALS)
        .map(|i| Game {
            id: GameId(i + 1),
            tip_at: first + Duration::days(i),
            home: HOME,
            away: AWAY,
            venue: None,
            status: GameStatus::Final,
        })
        .collect();
    games.push(Game {
        id: TONIGHT,
        tip_at: t("2026-12-08T00:30:00Z"),
        home: HOME,
        away: AWAY,
        venue: None,
        status: GameStatus::Scheduled,
    });
    store.upsert_games(&games).await.unwrap();

    let mut lines = Vec::new();
    for g in &games[..games.len() - 1] {
        for team in [HOME, AWAY] {
            for (k, p) in roster(team).into_iter().enumerate() {
                let pts = u16::try_from(10 + 3 * k as i64 + g.id.0 % 4).unwrap();
                lines.push(BoxScoreLine {
                    game: g.id,
                    player: p,
                    team,
                    started: true,
                    dnp: None,
                    stats: Some(stat(pts)),
                });
            }
        }
    }
    store.upsert_box_lines(&lines).await.unwrap();
    for g in &games[..games.len() - 1] {
        store
            .mark_final_box(g.id, g.tip_at + Duration::hours(3))
            .await
            .unwrap();
    }

    store
        .apply_injuries(
            &[injury(PlayerId(102), HOME, InjuryStatus::Out)],
            t("2026-11-30T12:00:00Z"),
            false,
        )
        .await
        .unwrap();
    store
        .apply_injuries(
            &[
                injury(PlayerId(101), HOME, InjuryStatus::Out),
                injury(PlayerId(201), AWAY, InjuryStatus::Questionable),
            ],
            t("2026-12-06T12:00:00Z"),
            false,
        )
        .await
        .unwrap();
}

fn projected(card: &courtside_cli::project_cmd::Scorecard) -> Vec<PlayerId> {
    let mut ps: Vec<PlayerId> = card.games[0].1.iter().map(|p| p.player).collect();
    ps.sort();
    ps
}

#[sqlx::test(migrations = "../store/migrations")]
async fn project_uses_injury_report_as_of_now(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;

    // Afternoon of game day: 101 and 102 are Out, 201 Questionable still plays.
    let card = scorecard(&store, d("2026-12-07"), t("2026-12-07T20:00:00Z"))
        .await
        .unwrap()
        .expect("one game");
    assert_eq!(card.games.len(), 1);
    assert_eq!(card.games[0].0.id, TONIGHT);
    assert!(card.notes.is_empty(), "{:?}", card.notes);
    let mut want: Vec<PlayerId> = roster(HOME).into_iter().chain(roster(AWAY)).collect();
    want.retain(|&p| p != PlayerId(101) && p != PlayerId(102));
    assert_eq!(projected(&card), want);

    let text = render_scorecard(&card.games, &card.history, &card.teams);
    assert!(text.contains("│ Player 201 "), "{text}");
    assert!(!text.contains("│ Player 101 "), "{text}");
    // His teammates' Minutes reason names him.
    assert!(text.contains("OUT: Player 101"), "{text}");

    // Before the Dec 6 report only 102 was Out.
    let card = scorecard(&store, d("2026-12-07"), t("2026-12-05T00:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert!(projected(&card).contains(&PlayerId(101)));
    assert!(!projected(&card).contains(&PlayerId(102)));
    assert!(card.notes.is_empty(), "{:?}", card.notes);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn project_notes_a_missing_injury_report(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    // Before the first snapshot (Nov 30 12:00Z) there is no report at all:
    // everyone is projected and the scorecard says why nobody is OUT.
    let card = scorecard(&store, d("2026-12-07"), t("2026-11-29T00:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(projected(&card).len(), 10);
    assert_eq!(card.notes.len(), 1, "{:?}", card.notes);
    assert!(
        card.notes[0].contains("no injury report") && card.notes[0].contains("AWY @ HOM"),
        "{}",
        card.notes[0]
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn project_skips_postponed_games(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    store
        .upsert_games(&[Game {
            id: GameId(12),
            tip_at: t("2026-12-08T03:00:00Z"),
            home: AWAY,
            away: HOME,
            venue: None,
            status: GameStatus::Postponed,
        }])
        .await
        .unwrap();

    let card = scorecard(&store, d("2026-12-07"), t("2026-12-07T20:00:00Z"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(card.games.len(), 2);
    assert_eq!(card.games[1].0.id, GameId(12));
    assert!(card.games[1].1.is_empty(), "postponed game was projected");
    assert!(!card.games[0].1.is_empty());

    let text = render_scorecard(&card.games, &card.history, &card.teams);
    assert!(
        text.contains("HOM @ AWY: postponed - not projected"),
        "{text}"
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn project_without_games_is_none(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    let card = scorecard(&store, d("2026-12-09"), t("2026-12-09T20:00:00Z"))
        .await
        .unwrap();
    assert!(card.is_none());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backtest_asof_drops_players_reported_out(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    // ET dates Nov 28..Dec 3: final games 5..=10. Everyone played, so
    // hindsight has no OUTs; as-of has 102 Out in the four games tipping after
    // Nov 30 12:00Z (games 7..=10), so his four player-games are not projected.
    let (from, to) = (d("2026-11-28"), d("2026-12-03"));
    let hindsight = backtest_cmd::report(&store, from, to, Mode::Hindsight)
        .await
        .unwrap();
    let asof = backtest_cmd::report(&store, from, to, Mode::Asof)
        .await
        .unwrap();
    // Games 5 and 6 tip before the first snapshot (Nov 30 12:00Z).
    assert_eq!(hindsight.coverage, None);
    assert_eq!(
        asof.coverage,
        Some(InjuryCoverage {
            games: 6,
            without_report: 2
        })
    );
    let warning = asof.coverage.unwrap().warning().expect("a warning");
    assert!(warning.contains("2 of 6 games"), "{warning}");
    let (hindsight, asof) = (hindsight.report, asof.report);

    assert_eq!(hindsight.mode, "hindsight");
    assert_eq!(asof.mode, "asof");
    assert_eq!(hindsight.games, 6);
    assert_eq!(asof.games, 6);
    assert!(hindsight.player_games > 0);
    assert_eq!(asof.player_games, hindsight.player_games - 4);
    assert_eq!(hindsight.ablation.len(), 7);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn backtest_rejects_reversed_range(pool: PgPool) {
    let store = Store::from_pool(pool);
    let err = backtest_cmd::report(&store, d("2026-12-03"), d("2026-12-01"), Mode::Asof)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("after"), "{err}");
}
