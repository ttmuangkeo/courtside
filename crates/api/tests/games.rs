//! `GET /api/games/{id}` against Postgres: it must agree with `project_day`,
//! carry the team strip and OUT list, and degrade for dead or unreported games.

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use courtside_api::router_with_clock;
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId,
};
use courtside_scorecard::{load_history, project_day};
use courtside_store::Store;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

const HOME: TeamId = TeamId(1);
const AWAY: TeamId = TeamId(2);
/// Final games 1..=10 tip at 00:30Z on Nov 25..Dec 4.
const FINALS: i64 = 10;
/// Tonight: 00:30Z Dec 8 = 7:30 PM ET Dec 7, not played yet.
const TONIGHT: GameId = GameId(11);

fn t(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

fn now() -> DateTime<Utc> {
    t("2026-12-07T20:00:00Z")
}

async fn get(store: Store, path: &str) -> (StatusCode, Value) {
    let now = now();
    let res = router_with_clock(store, Arc::new(move || now))
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap())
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

fn injury(player: PlayerId, team: TeamId, status: InjuryStatus, comment: &str) -> InjuryReport {
    InjuryReport {
        player,
        team: Some(team),
        status,
        comment: Some(comment.into()),
    }
}

fn final_game(id: i64, tip: DateTime<Utc>) -> Game {
    Game {
        id: GameId(id),
        tip_at: tip,
        home: HOME,
        away: AWAY,
        venue: None,
        status: GameStatus::Final,
    }
}

/// Two five-man teams, ten final games this season (home always scores more),
/// one final from last season, tonight's unplayed game. With `injuries`:
/// player 102 Out ("Left knee") from Nov 30, player 101 Out from Dec 6.
async fn seed(store: &Store, injuries: bool) {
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
    let mut finals: Vec<Game> = (0..FINALS)
        .map(|i| final_game(i + 1, first + Duration::days(i)))
        .collect();
    finals.push(final_game(50, t("2025-12-01T00:30:00Z")));
    let tonight = Game {
        id: TONIGHT,
        tip_at: t("2026-12-08T00:30:00Z"),
        home: HOME,
        away: AWAY,
        venue: None,
        status: GameStatus::Scheduled,
    };
    let mut all = finals.clone();
    all.push(tonight);
    store.upsert_games(&all).await.unwrap();

    let mut lines = Vec::new();
    for g in &finals {
        for team in [HOME, AWAY] {
            for (k, p) in roster(team).into_iter().enumerate() {
                let bonus = if team == HOME { 2 } else { 0 };
                let pts = u16::try_from(10 + 3 * k as i64 + g.id.0 % 4 + bonus).unwrap();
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
    for g in &finals {
        store
            .mark_final_box(g.id, g.tip_at + Duration::hours(3))
            .await
            .unwrap();
    }

    if injuries {
        store
            .apply_injuries(
                &[injury(PlayerId(102), HOME, InjuryStatus::Out, "Left knee")],
                t("2026-11-30T12:00:00Z"),
                false,
            )
            .await
            .unwrap();
        store
            .apply_injuries(
                &[
                    injury(PlayerId(101), HOME, InjuryStatus::Out, "Ankle"),
                    injury(PlayerId(102), HOME, InjuryStatus::Out, "Left knee"),
                    injury(PlayerId(201), AWAY, InjuryStatus::Questionable, "Back"),
                ],
                t("2026-12-06T12:00:00Z"),
                false,
            )
            .await
            .unwrap();
    }
}

/// serde_json's default float parsing can be off by an ulp; compare loosely.
fn assert_close(got: &Value, want: f64) {
    let got = got.as_f64().unwrap();
    assert!((got - want).abs() < 1e-9, "{got} != {want}");
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_projections_equal_project_day(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store, true).await;
    let cards = project_day(
        &store,
        &load_history(&store).await.unwrap(),
        store
            .games_on("2026-12-07".parse::<NaiveDate>().unwrap())
            .await
            .unwrap(),
        now(),
    )
    .await
    .unwrap();
    let want = &cards[0].projections;
    assert!(!want.is_empty());

    let (status, v) = get(store, "/api/games/11").await;
    assert_eq!(status, StatusCode::OK);
    let got = v["projections"].as_array().unwrap();
    assert_eq!(got.len(), want.len());
    for (g, w) in got.iter().zip(want) {
        assert_eq!(g["player"]["id"], w.player.0);
        assert_eq!(g["team_id"], w.team.0);
        assert_close(&g["projected_fp"], w.projected_fp);
        assert_close(&g["baseline_fp"], w.baseline_fp);
        assert_close(&g["delta"], w.delta);
        assert_eq!(
            g["adjustments"].as_array().unwrap().len(),
            w.adjustments.len()
        );
        assert!(g["player"]["name"].as_str().unwrap().starts_with("Player "));
        assert!(g["player"]["position"].is_string());
    }
    let adj = &got
        .iter()
        .find(|p| !p["adjustments"].as_array().unwrap().is_empty())
        .expect("some projection has adjustments")["adjustments"][0];
    assert!(adj["factor"].is_string() && adj["reason"].is_string() && adj["n"].is_u64());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_has_strip_with_last10_series_and_dvp(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store, true).await;
    let (status, v) = get(store, "/api/games/11").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["game"]["id"], 11);
    assert_eq!(v["game"]["status"], "scheduled");

    let strip = &v["strip"];
    let (home, away) = (&strip["home"], &strip["away"]);
    assert_eq!(home["team"]["abbreviation"], "HOM");
    let wins = home["last10"]["wins"].as_u64().unwrap();
    let losses = home["last10"]["losses"].as_u64().unwrap();
    assert!(wins + losses <= 10);
    assert_eq!((wins, losses), (10, 0));
    assert_eq!(away["last10"]["wins"], 0);
    assert_eq!(away["last10"]["losses"], 10);

    // Only this season's meetings (the 2025 game 50 is excluded), oldest first.
    let series: Vec<i64> = strip["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["id"].as_i64().unwrap())
        .collect();
    assert_eq!(series, (1..=10).collect::<Vec<i64>>());
    assert_eq!(strip["series"][0]["home_score"], 95);

    assert!(strip["league_pace"].is_f64());
    assert!(home["pace"].is_f64() && home["pace_games"].as_u64().unwrap() > 0);
    let positions: Vec<&str> = home["dvp"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["position"].as_str().unwrap())
        .collect();
    assert_eq!(positions, ["PG", "SG", "SF", "PF", "C"]);
    assert!(home["dvp"][0]["pct"].is_f64() && home["dvp"][0]["games"].as_u64().unwrap() > 0);
    assert_eq!(away["dvp"].as_array().unwrap().len(), 5);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_lists_outs_with_status_and_comment(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store, true).await;
    let (_, v) = get(store, "/api/games/11").await;

    let outs = v["outs"].as_array().unwrap();
    let ids: Vec<i64> = outs
        .iter()
        .map(|o| o["player"]["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [101, 102]);
    let knee = &outs[1];
    assert_eq!(knee["status"], "Out");
    assert_eq!(knee["comment"], "Left knee");
    assert_eq!(knee["team_id"], 1);
    assert_eq!(knee["player"]["name"], "Player 102");
    assert_eq!(outs[0]["comment"], "Ankle");

    assert!(
        v["projections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| !ids.contains(&p["player"]["id"].as_i64().unwrap()))
    );
    assert_eq!(v["notes"].as_array().unwrap().len(), 0);
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_without_injury_report_has_note(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store, false).await;
    let (status, v) = get(store, "/api/games/11").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["notes"].as_array().unwrap().len(), 1);
    assert!(v["outs"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_postponed_game_has_no_projections(pool: PgPool) {
    let store = Store::from_pool(pool);
    seed(&store, true).await;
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
    let (status, v) = get(store, "/api/games/12").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["game"]["status"], "postponed");
    assert_eq!(v["projections"], serde_json::json!([]));
    assert_eq!(v["outs"], serde_json::json!([]));
    assert_eq!(v["notes"], serde_json::json!([]));
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_unknown_game_404(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/games/999").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(v["error"].is_string());
}

#[sqlx::test(migrations = "../store/migrations")]
async fn matchup_non_numeric_id_400(pool: PgPool) {
    let (status, v) = get(Store::from_pool(pool), "/api/games/abc").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(v["error"].is_string());
}
