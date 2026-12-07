//! Integration tests for the history and as-of injury queries.

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId,
};
use courtside_store::Store;
use sqlx::PgPool;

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
        fgm: 1,
        fga: 2,
        tpm: 0,
        tpa: 1,
        ftm: 0,
        fta: 0,
        oreb: 1,
        dreb: 2,
        reb: 3,
        ast: 4,
        stl: 1,
        blk: 0,
        tov: 2,
        pf: 3,
        plus_minus: -5,
    }
}

fn game(id: i64, tip: &str) -> Game {
    Game {
        id: GameId(id),
        tip_at: t(tip),
        home: TeamId(1),
        away: TeamId(2),
        venue: None,
        status: GameStatus::from_espn("STATUS_FINAL"),
    }
}

fn line(game: i64, player: i64, dnp: Option<&str>) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team: TeamId(1),
        started: dnp.is_none(),
        dnp: dnp.map(str::to_string),
        stats: dnp.is_none().then(|| stat(20)),
    }
}

fn injury(player: i64, status: InjuryStatus) -> InjuryReport {
    InjuryReport {
        player: PlayerId(player),
        team: Some(TeamId(1)),
        status,
        comment: None,
    }
}

/// Teams 1 and 2, players 10 and 11.
async fn seed_catalog(store: &Store) {
    let team = |id, abbr: &str| Team {
        id: TeamId(id),
        abbreviation: abbr.into(),
        name: abbr.into(),
    };
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    let player = |id, name: &str| Player {
        id: PlayerId(id),
        name: name.into(),
        position: Some(Position::PG),
        team: Some(TeamId(1)),
    };
    store
        .upsert_players(&[player(10, "Ten"), player(11, "Eleven")])
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn history_excludes_unfinished(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_catalog(&store).await;
    store
        .upsert_games(&[
            game(100, "2026-12-01T00:00:00Z"),
            game(101, "2026-12-02T00:00:00Z"),
        ])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(100, 10, None), line(101, 10, None)])
        .await
        .unwrap();
    store
        .mark_final_box(GameId(100), t("2026-12-01T05:00:00Z"))
        .await
        .unwrap();

    let rows = store.history_rows(d("2026-11-01")).await.unwrap();
    assert_eq!(rows.games.len(), 1);
    assert_eq!(rows.games[0].id, GameId(100));
    assert_eq!(rows.lines.len(), 1);
    assert_eq!(rows.lines[0].game, GameId(100));
    assert_eq!(rows.players.len(), 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn history_since_filters_date(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_catalog(&store).await;
    // 2026-12-01 18:00 UTC is 13:00 ET (game day 12-01); 12-03 likewise.
    store
        .upsert_games(&[
            game(100, "2026-12-01T18:00:00Z"),
            game(101, "2026-12-03T18:00:00Z"),
        ])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(100, 10, None), line(101, 10, None)])
        .await
        .unwrap();
    for g in [100, 101] {
        store
            .mark_final_box(GameId(g), t("2026-12-04T00:00:00Z"))
            .await
            .unwrap();
    }

    let rows = store.history_rows(d("2026-12-02")).await.unwrap();
    assert_eq!(rows.games.len(), 1);
    assert_eq!(rows.games[0].id, GameId(101));
    assert_eq!(rows.lines.len(), 1);
    // The boundary date is inclusive.
    let rows = store.history_rows(d("2026-12-01")).await.unwrap();
    assert_eq!(rows.games.len(), 2);
}

#[sqlx::test(migrations = "./migrations")]
async fn history_roundtrips_dnp(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_catalog(&store).await;
    store
        .upsert_games(&[game(100, "2026-12-01T18:00:00Z")])
        .await
        .unwrap();
    let played = line(100, 10, None);
    let dnp = line(100, 11, Some("DNP - Coach's Decision"));
    store
        .upsert_box_lines(&[played.clone(), dnp.clone()])
        .await
        .unwrap();
    store
        .mark_final_box(GameId(100), t("2026-12-02T00:00:00Z"))
        .await
        .unwrap();

    let rows = store.history_rows(d("2026-12-01")).await.unwrap();
    let find = |p: i64| {
        rows.lines
            .iter()
            .find(|l| l.player == PlayerId(p))
            .unwrap()
            .clone()
    };
    let got_dnp = find(11);
    assert!(got_dnp.dnp.is_some());
    assert!(got_dnp.stats.is_none());
    assert_eq!(got_dnp, dnp);
    // A played line round-trips every stat column, including negative plus/minus.
    assert_eq!(find(10), played);
    assert_eq!(rows.games[0].status, GameStatus::from_espn("STATUS_FINAL"));
    let p10 = rows.players.iter().find(|p| p.id == PlayerId(10)).unwrap();
    assert_eq!(p10.position, Some(Position::PG));
    assert_eq!(p10.team, Some(TeamId(1)));
}

#[sqlx::test(migrations = "./migrations")]
async fn injury_as_of_picks_latest_before(pool: PgPool) {
    let store = Store::from_pool(pool);
    let (t0, t1, t2, t3) = (
        t("2026-12-06T09:00:00Z"),
        t("2026-12-06T10:00:00Z"),
        t("2026-12-06T11:00:00Z"),
        t("2026-12-06T12:00:00Z"),
    );
    store
        .apply_injuries(&[injury(10, InjuryStatus::Out)], t1, true)
        .await
        .unwrap();
    store
        .apply_injuries(&[injury(10, InjuryStatus::Active)], t3, true)
        .await
        .unwrap();
    // A second player only ever observed at t3.
    store
        .apply_injuries(&[injury(11, InjuryStatus::Doubtful)], t3, false)
        .await
        .unwrap();

    let at = |ts| store.injury_statuses_as_of(ts);
    assert!(at(t0).await.unwrap().is_empty());
    let m = at(t2).await.unwrap();
    assert_eq!(m.get(&PlayerId(10)), Some(&InjuryStatus::Out));
    assert!(!m.contains_key(&PlayerId(11)));
    // `observed_at <= at` is inclusive.
    let m = at(t3).await.unwrap();
    assert_eq!(m.get(&PlayerId(10)), Some(&InjuryStatus::Active));
    assert_eq!(m.get(&PlayerId(11)), Some(&InjuryStatus::Doubtful));
}
