//! Integration tests for the player, injury and roster read queries.

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, StatLine,
    Team, TeamId,
};
use courtside_store::Store;
use sqlx::PgPool;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn team(id: i64) -> Team {
    Team {
        id: TeamId(id),
        abbreviation: format!("T{id}"),
        name: format!("Team {id}"),
    }
}

fn game(id: i64, tip: &str, home: i64, away: i64, status: &str) -> Game {
    Game {
        id: GameId(id),
        tip_at: t(tip),
        home: TeamId(home),
        away: TeamId(away),
        venue: None,
        status: GameStatus::from_espn(status),
    }
}

fn player(id: i64, name: &str, team: Option<i64>) -> Player {
    Player {
        id: PlayerId(id),
        name: name.into(),
        position: None,
        team: team.map(TeamId),
    }
}

fn line(game: i64, player: i64, team: i64, pts: Option<u16>) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team: TeamId(team),
        started: pts.is_some(),
        dnp: pts.is_none().then(|| "COACH'S DECISION".to_string()),
        stats: pts.map(|pts| StatLine {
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
            plus_minus: 0,
        }),
    }
}

fn report(player: i64, status: InjuryStatus, comment: Option<&str>) -> InjuryReport {
    InjuryReport {
        player: PlayerId(player),
        team: None,
        status,
        comment: comment.map(String::from),
    }
}

async fn finals(store: &Store, ids: &[i64]) {
    for id in ids {
        store
            .mark_final_box(GameId(*id), t("2026-12-30T00:00:00Z"))
            .await
            .unwrap();
    }
}

/// Teams 1..=3 plus games; every game is final unless stated otherwise.
async fn seed_teams(store: &Store) {
    store
        .upsert_teams(&[team(1), team(2), team(3)])
        .await
        .unwrap();
}

#[sqlx::test(migrations = "./migrations")]
async fn roster_uses_latest_line_this_season(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_teams(&store).await;
    store
        .upsert_games(&[
            game(1, "2026-11-01T00:00:00Z", 1, 3, "STATUS_FINAL"),
            game(2, "2026-11-20T00:00:00Z", 2, 3, "STATUS_FINAL"),
        ])
        .await
        .unwrap();
    // Traded 1 -> 2; `team_id` still says 1 because it was written last.
    store
        .upsert_players(&[player(10, "Traded", Some(2))])
        .await
        .unwrap();
    store
        .upsert_players(&[player(10, "Traded", Some(1))])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(1, 10, 1, Some(10)), line(2, 10, 2, Some(12))])
        .await
        .unwrap();
    finals(&store, &[1, 2]).await;

    let since = d("2026-10-01");
    let ids = |v: Vec<Player>| v.into_iter().map(|p| p.id.0).collect::<Vec<_>>();
    assert_eq!(ids(store.roster(TeamId(2), since).await.unwrap()), vec![10]);
    assert!(store.roster(TeamId(1), since).await.unwrap().is_empty());
    assert_eq!(
        store.current_team(PlayerId(10), since).await.unwrap(),
        Some(TeamId(2))
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn roster_drops_players_without_a_line_or_injury_this_season(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_teams(&store).await;
    store
        .upsert_games(&[game(1, "2025-04-01T00:00:00Z", 1, 2, "STATUS_FINAL")])
        .await
        .unwrap();
    store
        .upsert_players(&[player(10, "Stale", Some(1))])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(1, 10, 1, Some(10))])
        .await
        .unwrap();
    finals(&store, &[1]).await;
    // An injury snapshot from last season does not keep him either.
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, None)],
            t("2025-04-02T00:00:00Z"),
            true,
        )
        .await
        .unwrap();

    let since = d("2026-10-01");
    assert!(store.roster(TeamId(1), since).await.unwrap().is_empty());
    assert_eq!(store.current_team(PlayerId(10), since).await.unwrap(), None);
}

#[sqlx::test(migrations = "./migrations")]
async fn roster_keeps_injured_player_who_has_not_played(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_teams(&store).await;
    store
        .upsert_players(&[
            player(10, "Hurt", Some(1)),
            player(11, "Healthy Unseen", Some(1)),
            player(12, "Boundary Before", Some(1)),
            player(13, "Boundary On", Some(1)),
        ])
        .await
        .unwrap();
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, Some("knee"))],
            t("2026-11-15T12:00:00Z"),
            true,
        )
        .await
        .unwrap();
    // since = 2026-10-21; midnight ET is 04:00Z (EDT) that day.
    store
        .apply_injuries(
            &[report(12, InjuryStatus::Out, None)],
            t("2026-10-21T03:59:59Z"),
            false,
        )
        .await
        .unwrap();
    store
        .apply_injuries(
            &[report(13, InjuryStatus::Out, None)],
            t("2026-10-21T04:00:00Z"),
            false,
        )
        .await
        .unwrap();

    let since = d("2026-10-21");
    let ids: Vec<i64> = store
        .roster(TeamId(1), since)
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.id.0)
        .collect();
    assert_eq!(ids, vec![13, 10], "ordered by name: Boundary On, Hurt");
    assert_eq!(
        store.current_team(PlayerId(10), since).await.unwrap(),
        Some(TeamId(1))
    );
    assert_eq!(store.current_team(PlayerId(12), since).await.unwrap(), None);
    assert_eq!(store.current_team(PlayerId(11), since).await.unwrap(), None);
}

#[sqlx::test(migrations = "./migrations")]
async fn roster_line_exactly_on_since_counts_and_beats_injury_fallback(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_teams(&store).await;
    // 2026-10-22T02:00Z is 22:00 ET on 10-21, so game_date = 2026-10-21.
    store
        .upsert_games(&[game(1, "2026-10-22T02:00:00Z", 2, 3, "STATUS_FINAL")])
        .await
        .unwrap();
    // team_id says 1, but the only line (on `since`) is for 2.
    store
        .upsert_players(&[player(10, "Mover", Some(1))])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[line(1, 10, 2, Some(5))])
        .await
        .unwrap();
    finals(&store, &[1]).await;
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, None)],
            t("2026-11-01T00:00:00Z"),
            true,
        )
        .await
        .unwrap();

    assert_eq!(
        store
            .current_team(PlayerId(10), d("2026-10-21"))
            .await
            .unwrap(),
        Some(TeamId(2))
    );
    assert!(
        store
            .roster(TeamId(1), d("2026-10-21"))
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn player_lines_include_dnp_newest_first_finals_only(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed_teams(&store).await;
    store
        .upsert_games(&[
            game(1, "2026-11-01T00:00:00Z", 1, 2, "STATUS_FINAL"),
            game(2, "2026-11-05T00:00:00Z", 1, 3, "STATUS_FINAL"),
            game(3, "2026-11-09T00:00:00Z", 1, 2, "STATUS_IN_PROGRESS"),
            game(4, "2026-09-01T00:00:00Z", 1, 2, "STATUS_FINAL"),
        ])
        .await
        .unwrap();
    store
        .upsert_players(&[player(10, "P", Some(1))])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[
            line(1, 10, 1, Some(20)),
            line(2, 10, 1, None),
            line(3, 10, 1, Some(99)),
            line(4, 10, 1, Some(7)),
        ])
        .await
        .unwrap();
    finals(&store, &[1, 2, 4]).await;

    let rows = store
        .player_lines(PlayerId(10), d("2026-10-01"))
        .await
        .unwrap();
    let games: Vec<i64> = rows.iter().map(|(g, _)| g.id.0).collect();
    assert_eq!(games, vec![2, 1]);
    assert_eq!(rows[0].1.stats, None);
    assert_eq!(rows[0].1.dnp.as_deref(), Some("COACH'S DECISION"));
    assert_eq!(rows[1].1.stats.as_ref().unwrap().pts, 20);
    assert_eq!(rows[0].0.home, TeamId(1));
}

#[sqlx::test(migrations = "./migrations")]
async fn player_lookup(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_players(&[player(10, "Known", None)])
        .await
        .unwrap();
    assert_eq!(
        store.player(PlayerId(10)).await.unwrap().unwrap().name,
        "Known"
    );
    assert_eq!(store.player(PlayerId(99)).await.unwrap(), None);
}

#[sqlx::test(migrations = "./migrations")]
async fn injury_history_and_as_of(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Questionable, Some("ankle"))],
            t("2026-11-01T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, Some("ankle, out 2 wks"))],
            t("2026-11-05T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    // Full-league batch without him: recovered -> Active snapshot.
    store
        .apply_injuries(&[], t("2026-11-20T10:00:00Z"), true)
        .await
        .unwrap();

    let hist = store.injury_history(PlayerId(10)).await.unwrap();
    let statuses: Vec<_> = hist.iter().map(|r| r.status.clone()).collect();
    assert_eq!(
        statuses,
        vec![
            InjuryStatus::Active,
            InjuryStatus::Out,
            InjuryStatus::Questionable
        ]
    );
    assert_eq!(hist[2].observed_at, t("2026-11-01T10:00:00Z"));

    let at = store
        .injury_rows_as_of(t("2026-11-07T00:00:00Z"))
        .await
        .unwrap();
    let row = &at[&PlayerId(10)];
    assert_eq!(row.status, InjuryStatus::Out);
    assert_eq!(row.comment.as_deref(), Some("ankle, out 2 wks"));
    assert_eq!(row.observed_at, t("2026-11-05T10:00:00Z"));

    // Exactly on a snapshot instant is included; just before it is not.
    let on = store
        .injury_rows_as_of(t("2026-11-05T10:00:00Z"))
        .await
        .unwrap();
    assert_eq!(on[&PlayerId(10)].status, InjuryStatus::Out);
    let before = store
        .injury_rows_as_of(t("2026-11-05T09:59:59Z"))
        .await
        .unwrap();
    assert_eq!(before[&PlayerId(10)].status, InjuryStatus::Questionable);
    assert!(
        store
            .injury_rows_as_of(t("2026-10-01T00:00:00Z"))
            .await
            .unwrap()
            .is_empty()
    );
}
