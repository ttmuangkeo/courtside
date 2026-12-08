//! `project_day` against Postgres: it must agree with the CLI scorecard, list
//! OUT players and leave dead games unprojected.

use chrono::{DateTime, Duration, NaiveDate, Utc};
use courtside_cli::project_cmd::scorecard;
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId,
};
use courtside_scorecard::{load_history, project_day};
use courtside_store::Store;
use sqlx::PgPool;

const HOME: TeamId = TeamId(1);
const AWAY: TeamId = TeamId(2);
/// Final games 1..=10 tip at 00:30Z on Nov 25..Dec 4.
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

#[sqlx::test(migrations = "../store/migrations")]
async fn project_day_matches_cli_scorecard(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store).await;
    let date = d("2026-12-07");
    let now = t("2026-12-07T20:00:00Z");

    let cards = project_day(
        &store,
        &load_history(&store).await.unwrap(),
        store.games_on(date).await.unwrap(),
        now,
    )
    .await
    .unwrap();
    let want = scorecard(&store, date, now).await.unwrap().unwrap();

    assert_eq!(cards.len(), want.games.len());
    assert!(!cards[0].projections.is_empty());
    for (card, (game, projections)) in cards.iter().zip(&want.games) {
        assert_eq!(card.game.id, game.id);
        assert_eq!(&card.projections, projections);
    }
    assert_eq!(
        cards
            .iter()
            .filter_map(|c| c.note.clone())
            .collect::<Vec<_>>(),
        want.notes
    );
}

#[sqlx::test(migrations = "../store/migrations")]
async fn project_day_lists_outs_and_postponed(pool: PgPool) {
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

    let cards = project_day(
        &store,
        &load_history(&store).await.unwrap(),
        store.games_on(d("2026-12-07")).await.unwrap(),
        t("2026-12-07T20:00:00Z"),
    )
    .await
    .unwrap();
    assert_eq!(cards.len(), 2);

    let live = &cards[0];
    assert_eq!(live.game.id, TONIGHT);
    assert_eq!(live.outs, vec![PlayerId(101), PlayerId(102)]);
    assert!(
        live.projections
            .iter()
            .all(|p| !live.outs.contains(&p.player))
    );
    assert!(live.note.is_none());

    let dead = &cards[1];
    assert_eq!(dead.game.id, GameId(12));
    assert!(dead.projections.is_empty() && dead.outs.is_empty() && dead.note.is_none());

    let none = project_day(
        &store,
        &load_history(&store).await.unwrap(),
        vec![],
        t("2026-12-07T20:00:00Z"),
    )
    .await
    .unwrap();
    assert!(none.is_empty());
}
