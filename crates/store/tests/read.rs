//! Integration tests for the read-only game/team/score queries.

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, PlayerId, StatLine, Team,
    TeamId,
};
use courtside_store::Store;
use sqlx::PgPool;

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn d(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

fn team(id: i64, abbr: &str) -> Team {
    Team {
        id: TeamId(id),
        abbreviation: abbr.into(),
        name: abbr.into(),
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

fn line(game: i64, player: i64, team: i64, pts: u16) -> BoxScoreLine {
    BoxScoreLine {
        game: GameId(game),
        player: PlayerId(player),
        team: TeamId(team),
        started: true,
        dnp: None,
        stats: Some(StatLine {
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

async fn finals(store: &Store, ids: &[i64]) {
    for id in ids {
        store
            .mark_final_box(GameId(*id), t("2026-12-30T00:00:00Z"))
            .await
            .unwrap();
    }
}

#[sqlx::test(migrations = "./migrations")]
async fn team_scores_sum_points_for_final_games_only(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    store
        .upsert_games(&[
            game(100, "2026-12-01T00:00:00Z", 1, 2, "STATUS_FINAL"),
            game(101, "2026-12-02T00:00:00Z", 1, 2, "STATUS_IN_PROGRESS"),
        ])
        .await
        .unwrap();
    store
        .upsert_box_lines(&[
            line(100, 10, 1, 30),
            line(100, 11, 1, 25),
            line(100, 20, 2, 40),
            line(100, 21, 2, 10),
            line(101, 10, 1, 8),
            line(101, 20, 2, 9),
        ])
        .await
        .unwrap();
    finals(&store, &[100]).await;

    let scores = store
        .team_scores(&[GameId(100), GameId(101)])
        .await
        .unwrap();
    assert_eq!(scores.len(), 2);
    assert_eq!(scores[&(GameId(100), TeamId(1))], 55);
    assert_eq!(scores[&(GameId(100), TeamId(2))], 50);
}

#[sqlx::test(migrations = "./migrations")]
async fn team_finals_excludes_unfinished_and_respects_before_and_limit(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    store
        .upsert_games(&[
            game(1, "2026-12-01T00:00:00Z", 1, 2, "STATUS_FINAL"),
            game(2, "2026-12-02T00:00:00Z", 2, 1, "STATUS_FINAL"),
            game(3, "2026-12-03T00:00:00Z", 1, 2, "STATUS_FINAL"),
            game(4, "2026-12-04T00:00:00Z", 1, 2, "STATUS_IN_PROGRESS"),
        ])
        .await
        .unwrap();
    finals(&store, &[1, 2, 3]).await;

    let got = store
        .team_finals(TeamId(1), t("2026-12-10T00:00:00Z"), 2)
        .await
        .unwrap();
    let ids: Vec<_> = got.iter().map(|g| g.id).collect();
    assert_eq!(ids, vec![GameId(3), GameId(2)]);

    let before = store
        .team_finals(TeamId(1), t("2026-12-03T00:00:00Z"), 10)
        .await
        .unwrap();
    let ids: Vec<_> = before.iter().map(|g| g.id).collect();
    assert_eq!(ids, vec![GameId(2), GameId(1)]);
}

#[sqlx::test(migrations = "./migrations")]
async fn series_is_both_directions_since_season_start(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB"), team(3, "CCC")])
        .await
        .unwrap();
    store
        .upsert_games(&[
            game(1, "2026-10-01T16:00:00Z", 1, 2, "STATUS_FINAL"), // before since
            game(2, "2026-11-20T00:00:00Z", 2, 1, "STATUS_FINAL"),
            game(3, "2026-11-10T00:00:00Z", 1, 2, "STATUS_FINAL"),
            game(4, "2026-11-15T00:00:00Z", 1, 3, "STATUS_FINAL"), // vs C
            game(5, "2026-12-20T00:00:00Z", 1, 2, "STATUS_FINAL"), // not before
            game(6, "2026-11-25T00:00:00Z", 1, 2, "STATUS_IN_PROGRESS"), // unfinished
        ])
        .await
        .unwrap();
    finals(&store, &[1, 2, 3, 4, 5]).await;

    let got = store
        .series(
            TeamId(1),
            TeamId(2),
            d("2026-10-22"),
            t("2026-12-10T00:00:00Z"),
        )
        .await
        .unwrap();
    let ids: Vec<_> = got.iter().map(|g| g.id).collect();
    assert_eq!(ids, vec![GameId(3), GameId(2)]);
}

#[sqlx::test(migrations = "./migrations")]
async fn teams_with_games_since_hides_low_count_teams(pool: PgPool) {
    let store = Store::from_pool(pool);
    store
        .upsert_teams(&[team(1, "BBB"), team(2, "AAA"), team(3, "CCC")])
        .await
        .unwrap();
    let mut games = Vec::new();
    for i in 0..10 {
        // Team 1 plays 10 games (alternating home/away) against team 2 or 3.
        let other = if i < 8 { 2 } else { 3 };
        let (h, a) = if i % 2 == 0 { (1, other) } else { (other, 1) };
        games.push(game(
            i + 1,
            &format!("2026-11-{:02}T00:00:00Z", i + 1),
            h,
            a,
            "STATUS_FINAL",
        ));
    }
    store.upsert_games(&games).await.unwrap();
    // Team 3 has only 2 games; team 2 has 8.
    let teams = store
        .teams_with_games_since(d("2026-10-22"), d("2026-12-08"), 5)
        .await
        .unwrap();
    let abbrs: Vec<_> = teams.iter().map(|t| t.abbreviation.as_str()).collect();
    assert_eq!(abbrs, vec!["AAA", "BBB"]);
    // `until` is exclusive: dated before Nov 4 (ET), team 1 has only 4 games.
    let early = store
        .teams_with_games_since(d("2026-10-22"), d("2026-11-04"), 5)
        .await
        .unwrap();
    assert!(early.is_empty());

    let all = store.teams().await.unwrap();
    let abbrs: Vec<_> = all.iter().map(|t| t.abbreviation.as_str()).collect();
    assert_eq!(abbrs, vec!["AAA", "BBB", "CCC"]);
    assert!(store.venues().await.unwrap().is_empty());
}

#[sqlx::test(migrations = "./migrations")]
async fn game_and_latest_versions(pool: PgPool) {
    let store = Store::from_pool(pool);
    assert!(store.latest_final_box_at().await.unwrap().is_none());
    assert!(store.latest_injury_observed_at().await.unwrap().is_none());
    assert!(store.game(GameId(999)).await.unwrap().is_none());

    store
        .upsert_teams(&[team(1, "AAA"), team(2, "BBB")])
        .await
        .unwrap();
    let g = game(1, "2026-12-01T00:00:00Z", 1, 2, "STATUS_FINAL");
    store
        .upsert_games(&[
            g.clone(),
            game(2, "2026-12-02T00:00:00Z", 1, 2, "STATUS_FINAL"),
        ])
        .await
        .unwrap();
    assert_eq!(store.game(GameId(1)).await.unwrap().unwrap().home, g.home);

    store
        .mark_final_box(GameId(1), t("2026-12-02T01:00:00Z"))
        .await
        .unwrap();
    store
        .mark_final_box(GameId(2), t("2026-12-03T01:00:00Z"))
        .await
        .unwrap();
    assert_eq!(
        store.latest_final_box_at().await.unwrap(),
        Some(t("2026-12-03T01:00:00Z"))
    );

    let rep = |p, s| InjuryReport {
        player: PlayerId(p),
        team: Some(TeamId(1)),
        status: s,
        comment: None,
    };
    store
        .apply_injuries(
            &[rep(1, InjuryStatus::Out)],
            t("2026-12-05T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    store
        .apply_injuries(
            &[rep(2, InjuryStatus::Out)],
            t("2026-12-06T10:00:00Z"),
            true,
        )
        .await
        .unwrap();
    assert_eq!(
        store.latest_injury_observed_at().await.unwrap(),
        Some(t("2026-12-06T10:00:00Z"))
    );
}
