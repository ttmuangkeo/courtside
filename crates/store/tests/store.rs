//! Integration tests for the Postgres store. `#[sqlx::test]` creates a fresh
//! database per test and applies `migrations/`, so tests are fully isolated.

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId, Venue, VenueId,
};
use courtside_store::Store;
use sqlx::PgPool;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn report(player: i64, status: InjuryStatus, comment: Option<&str>) -> InjuryReport {
    InjuryReport {
        player: PlayerId(player),
        team: Some(TeamId(1)),
        status,
        comment: comment.map(str::to_string),
    }
}

async fn latest_status(pool: &PgPool, player: i64) -> String {
    sqlx::query_scalar("SELECT status FROM injury_snapshots WHERE player_id = $1 ORDER BY observed_at DESC, id DESC LIMIT 1")
        .bind(player)
        .fetch_one(pool)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "./migrations")]
async fn injury_snapshot_only_on_change(pool: PgPool) {
    let store = Store::from_pool(pool);
    let out = report(10, InjuryStatus::Out, Some("ankle"));
    assert_eq!(
        store
            .apply_injuries(std::slice::from_ref(&out), t("2026-12-06T10:00:00Z"), true)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .apply_injuries(&[out], t("2026-12-06T11:00:00Z"), true)
            .await
            .unwrap(),
        0
    );
    let q = report(10, InjuryStatus::Questionable, Some("ankle"));
    assert_eq!(
        store
            .apply_injuries(&[q], t("2026-12-06T12:00:00Z"), true)
            .await
            .unwrap(),
        1
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn dropped_from_league_list_becomes_active(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, Some("ankle"))],
            t("2026-12-06T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .apply_injuries(&[], t("2026-12-06T11:00:00Z"), true)
            .await
            .unwrap(),
        1
    );
    assert_eq!(latest_status(&pool, 10).await, "Active");
    // Already Active: nothing more to clear.
    assert_eq!(
        store
            .apply_injuries(&[], t("2026-12-06T12:00:00Z"), true)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn per_game_list_does_not_clear(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .apply_injuries(
            &[report(10, InjuryStatus::Out, Some("ankle"))],
            t("2026-12-06T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        store
            .apply_injuries(&[], t("2026-12-06T11:00:00Z"), false)
            .await
            .unwrap(),
        0
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn injury_duplicates_and_team_change(pool: PgPool) {
    let store = Store::from_pool(pool);
    // Same player twice in one slice: first wins, one snapshot.
    let a = report(10, InjuryStatus::Out, None);
    let b = report(10, InjuryStatus::Probable, None);
    assert_eq!(
        store
            .apply_injuries(&[a, b], t("2026-12-06T10:00:00Z"), false)
            .await
            .unwrap(),
        1
    );
    // Team change alone does not append.
    let mut moved = report(10, InjuryStatus::Out, None);
    moved.team = Some(TeamId(2));
    assert_eq!(
        store
            .apply_injuries(&[moved], t("2026-12-06T11:00:00Z"), false)
            .await
            .unwrap(),
        0
    );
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

#[sqlx::test(migrations = "./migrations")]
async fn box_lines_upsert_idempotent(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let lines = vec![
        BoxScoreLine {
            game: GameId(1),
            player: PlayerId(10),
            team: TeamId(1),
            started: true,
            dnp: None,
            stats: Some(stat(20)),
        },
        BoxScoreLine {
            game: GameId(1),
            player: PlayerId(11),
            team: TeamId(1),
            started: false,
            dnp: Some("COACH'S DECISION".to_string()),
            stats: None,
        },
    ];
    store.upsert_box_lines(&lines).await.unwrap();
    store.upsert_box_lines(&lines).await.unwrap();
    let n: i64 = sqlx::query_scalar("SELECT count(*) FROM box_score_lines")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(n, 2);
    let (dnp, pts): (Option<String>, Option<i16>) =
        sqlx::query_as("SELECT dnp, pts FROM box_score_lines WHERE player_id = 11")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(dnp.as_deref(), Some("COACH'S DECISION"));
    assert_eq!(pts, None);
    assert!(store.has_box_lines(GameId(1)).await.unwrap());
    assert!(!store.has_box_lines(GameId(2)).await.unwrap());
}

#[sqlx::test(migrations = "./migrations")]
async fn starters_keep_earliest_time(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let starters = [(TeamId(1), PlayerId(10))];
    store
        .upsert_starters(GameId(1), &starters, t("2026-12-06T22:00:00Z"), "late")
        .await
        .unwrap();
    store
        .upsert_starters(GameId(1), &starters, t("2026-12-06T21:00:00Z"), "early")
        .await
        .unwrap();
    // A later observation afterwards must not move it back.
    store
        .upsert_starters(GameId(1), &starters, t("2026-12-06T23:00:00Z"), "later")
        .await
        .unwrap();
    let (at, src): (DateTime<Utc>, String) =
        sqlx::query_as("SELECT confirmed_at, source FROM lineups WHERE player_id = 10")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(at, t("2026-12-06T21:00:00Z"));
    assert_eq!(src, "early");
}

#[sqlx::test(migrations = "./migrations")]
async fn games_on_uses_et_date(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[
            Team {
                id: TeamId(1),
                abbreviation: "AAA".into(),
                name: "A".into(),
            },
            Team {
                id: TeamId(2),
                abbreviation: "BBB".into(),
                name: "B".into(),
            },
        ])
        .await
        .unwrap();
    store
        .upsert_venues(&[Venue {
            id: VenueId(5),
            name: "Arena".into(),
            city: None,
        }])
        .await
        .unwrap();
    let game = Game {
        id: GameId(100),
        tip_at: t("2026-12-07T02:00:00Z"),
        home: TeamId(1),
        away: TeamId(2),
        venue: Some(VenueId(5)),
        status: GameStatus::Scheduled,
    };
    store
        .upsert_games(std::slice::from_ref(&game))
        .await
        .unwrap();
    let d6 = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
    let d7 = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
    assert_eq!(store.games_on(d6).await.unwrap(), vec![game.clone()]);
    assert!(store.games_on(d7).await.unwrap().is_empty());

    store
        .set_game_status(GameId(100), &GameStatus::Final)
        .await
        .unwrap();
    assert_eq!(
        store.games_on(d6).await.unwrap()[0].status,
        GameStatus::Final
    );
}

#[sqlx::test(migrations = "./migrations")]
async fn player_upsert_keeps_known_position(pool: PgPool) {
    let store = Store::from_pool(pool.clone());
    let mut p = Player {
        id: PlayerId(10),
        name: "A".into(),
        position: Some(Position::PG),
        team: Some(TeamId(1)),
    };
    store
        .upsert_players(std::slice::from_ref(&p))
        .await
        .unwrap();
    p.position = None;
    p.team = None;
    store.upsert_players(&[p]).await.unwrap();
    let (pos, team): (Option<String>, Option<i64>) =
        sqlx::query_as("SELECT position, team_id FROM players WHERE id = 10")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(pos.as_deref(), Some("PG"));
    assert_eq!(team, Some(1));
}

#[sqlx::test(migrations = "./migrations")]
async fn raw_page_keyset_follows_fetched_at(pool: PgPool) {
    let store = Store::from_pool(pool);
    // Insert in an order where id order differs from fetched_at order, with a tie.
    let times = [
        "2026-12-06T12:00:00Z",
        "2026-12-06T10:00:00Z",
        "2026-12-06T11:00:00Z",
        "2026-12-06T10:00:00Z",
        "2026-12-06T09:00:00Z",
    ];
    let mut ids = Vec::new();
    for (i, ts) in times.iter().enumerate() {
        let id = store
            .record_raw(
                "scoreboard",
                &serde_json::json!({ "i": i }),
                t(ts),
                "abc",
                "p",
                1,
            )
            .await
            .unwrap();
        ids.push((t(ts), id));
    }
    ids.sort();
    let expected: Vec<i64> = ids.iter().map(|(_, id)| *id).collect();

    let mut got = Vec::new();
    let mut after = 0;
    loop {
        let page = store.raw_page(after, 2).await.unwrap();
        if page.is_empty() {
            break;
        }
        after = page.last().unwrap().id;
        got.extend(page.into_iter().map(|r| r.id));
    }
    assert_eq!(got, expected);

    let last = store.last_fetch_by_endpoint().await.unwrap();
    assert_eq!(
        last,
        vec![("scoreboard".to_string(), t("2026-12-06T12:00:00Z"))]
    );
}
