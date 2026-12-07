use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{GameId, GameStatus, InjuryStatus, PlayerId, TeamId};
use courtside_espn::{
    DEFAULT_SITE_BASE, Endpoint, ParseError, parse_injuries, parse_scoreboard, parse_summary,
};
use serde_json::Value;
use std::collections::HashMap;
use url::Url;

const SCOREBOARD: &[u8] = include_bytes!("fixtures/scoreboard_20261206.json");
const INJURIES: &[u8] = include_bytes!("fixtures/injuries.json");
const SUMMARY_FINAL: &[u8] = include_bytes!("fixtures/summary_final.json");
const SUMMARY_SCHEDULED: &[u8] = include_bytes!("fixtures/summary_scheduled.json");

// Fixture hand-edit: in summary_final.json, SAC bench player Dylan Cardwell
// (id 4433174) had his `stats` key deleted to exercise the "no stats" path.
const CARDWELL: i64 = 4433174;

fn json(body: &[u8]) -> Value {
    serde_json::from_slice(body).unwrap()
}

#[test]
fn scoreboard_parses_all_events() {
    let data = parse_scoreboard(SCOREBOARD).unwrap();
    assert_eq!(data.games.len(), 7);
    let g = data
        .games
        .iter()
        .find(|g| g.id == GameId(401937102))
        .unwrap();
    assert_eq!(g.home, TeamId(7));
    assert_eq!(
        g.tip_at,
        "2026-12-07T02:00:00Z".parse::<DateTime<Utc>>().unwrap()
    );
    assert!(data.games.iter().all(|g| g.venue.is_some()));
    assert!(data.games.iter().all(|g| g.status == GameStatus::Final));
    // teams are de-duplicated by id
    let mut ids: Vec<_> = data.teams.iter().map(|t| t.id).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), data.teams.len());
    assert!(data.teams.iter().any(|t| t.abbreviation == "DEN"));
    assert!(data.venues.iter().any(|v| v.name == "Ball Arena"));
}

#[test]
fn injuries_parse() {
    let data = parse_injuries(INJURIES).unwrap();
    assert_eq!(data.reports.len(), 92);
    assert!(data.reports.iter().all(|r| r.player.0 > 0));
    assert!(data.reports.iter().any(|r| r.status == InjuryStatus::Out));
    assert!(data.reports.iter().all(|r| r.team.is_some()));
    assert!(!data.players.is_empty());
}

#[test]
fn injury_id_from_link_or_skipped() {
    let body = br#"{"injuries":[{"id":"1","displayName":"Atlanta Hawks","injuries":[
        {"status":"Out","shortComment":"sore","athlete":{"displayName":"Has Link",
         "links":[{"href":"https://www.espn.com/nba/player/_/id/4066261/has-link"}],
         "team":{"id":"1"},"position":{"abbreviation":"G"}}},
        {"status":"Out","athlete":{"displayName":"No Id","links":[]}}
    ]}]}"#;
    let data = parse_injuries(body).unwrap();
    assert_eq!(data.reports.len(), 1);
    assert_eq!(data.reports[0].player, PlayerId(4066261));
    assert_eq!(data.reports[0].team, Some(TeamId(1)));
    assert_eq!(data.reports[0].comment.as_deref(), Some("sore"));
}

fn score_by_team(raw: &Value) -> HashMap<i64, u32> {
    raw["header"]["competitions"][0]["competitors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["team"]["id"].as_str().unwrap().parse().unwrap(),
                c["score"].as_str().unwrap().parse().unwrap(),
            )
        })
        .collect()
}

#[test]
fn summary_final_has_box() {
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    assert_eq!(data.game, GameId(401937102));
    assert_eq!(data.status, GameStatus::Final);
    assert!(data.venue.is_some());
    let scores = score_by_team(&json(SUMMARY_FINAL));
    assert_eq!(scores.len(), 2);
    for (team, score) in scores {
        let lines: Vec<_> = data
            .lines
            .iter()
            .filter(|l| l.team == TeamId(team))
            .collect();
        let starters: Vec<_> = lines.iter().filter(|l| l.started).collect();
        assert_eq!(starters.len(), 5);
        assert!(starters.iter().all(|l| l.stats.is_some()));
        let pts: u32 = lines
            .iter()
            .filter_map(|l| l.stats.as_ref())
            .map(|s| u32::from(s.pts))
            .sum();
        assert_eq!(pts, score, "team {team} points");
    }
}

#[test]
fn summary_final_dnp() {
    let raw = json(SUMMARY_FINAL);
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    let mut dnp_count = 0;
    for team in raw["boxscore"]["players"].as_array().unwrap() {
        for a in team["statistics"][0]["athletes"].as_array().unwrap() {
            if a["didNotPlay"] == Value::Bool(true) {
                let id: i64 = a["athlete"]["id"].as_str().unwrap().parse().unwrap();
                let line = data
                    .lines
                    .iter()
                    .find(|l| l.player == PlayerId(id))
                    .unwrap();
                assert!(line.dnp.is_some() && line.stats.is_none());
                dnp_count += 1;
            }
        }
    }
    assert!(dnp_count > 0);
}

#[test]
fn summary_skips_athlete_without_stats() {
    let raw = json(SUMMARY_FINAL);
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    let mut total = 0;
    for team in raw["boxscore"]["players"].as_array().unwrap() {
        total += team["statistics"][0]["athletes"].as_array().unwrap().len();
    }
    assert!(data.lines.iter().all(|l| l.player != PlayerId(CARDWELL)));
    assert_eq!(data.lines.len(), total - 1);
}

#[test]
fn summary_stat_columns_map_by_label() {
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    let s = data
        .lines
        .iter()
        .filter_map(|l| l.stats.as_ref())
        .find(|s| s.fga > 0 && s.tpa > 0)
        .unwrap();
    assert!(s.fgm <= s.fga && s.tpm <= s.tpa && s.ftm <= s.fta);
    assert_eq!(s.reb, s.oreb + s.dreb);
}

#[test]
fn summary_scheduled_has_no_lines() {
    let data = parse_summary(SUMMARY_SCHEDULED).unwrap();
    assert_eq!(data.status, GameStatus::Scheduled);
    assert!(data.lines.is_empty());
    assert!(data.starters.is_empty());
    assert!(data.venue.is_some());
    let mut ids: Vec<_> = data.teams.iter().map(|t| t.id).collect();
    ids.sort();
    assert_eq!(ids, vec![TeamId(1), TeamId(2)]);
    assert!(data.teams.iter().any(|t| t.abbreviation == "BOS"));
}

#[test]
fn summary_final_injuries() {
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    assert_eq!(data.injuries.len(), 4);
    let teams: Vec<_> = data.injuries.iter().map(|r| r.team).collect();
    assert_eq!(
        teams,
        vec![
            Some(TeamId(7)),
            Some(TeamId(7)),
            Some(TeamId(23)),
            Some(TeamId(23))
        ]
    );
    let murray = data
        .injuries
        .iter()
        .find(|r| r.player == PlayerId(3936299))
        .unwrap();
    assert_eq!(murray.status, InjuryStatus::DayToDay);
    assert!(data.injuries.iter().all(|r| r.comment.is_none()));
}

#[test]
fn summary_final_starters() {
    let data = parse_summary(SUMMARY_FINAL).unwrap();
    assert_eq!(data.starters.len(), 10);
    for team in [7, 23] {
        assert_eq!(
            data.starters
                .iter()
                .filter(|(t, _)| *t == TeamId(team))
                .count(),
            5
        );
    }
    let mut from_starters = data.starters.clone();
    let mut from_lines: Vec<_> = data
        .lines
        .iter()
        .filter(|l| l.started)
        .map(|l| (l.team, l.player))
        .collect();
    from_starters.sort();
    from_lines.sort();
    assert_eq!(from_starters, from_lines);
}

#[test]
fn summary_starter_without_stats_still_listed() {
    let body =
        br#"{"header":{"id":"5","competitions":[{"status":{"type":{"name":"STATUS_IN_PROGRESS"}}}]},
      "boxscore":{"players":[{"team":{"id":"7","abbreviation":"DEN","displayName":"Denver Nuggets"},
       "statistics":[{"labels":["MIN","PTS","FG","3PT","FT","REB","AST","TO","STL","BLK","OREB","DREB","PF","+/-"],"athletes":[
        {"athlete":{"id":"1","displayName":"Early Starter"},"starter":true,"stats":[]},
        {"athlete":{"id":"2","displayName":"Bench"},"starter":false,"stats":[]}]}]}]}}"#;
    let data = parse_summary(body).unwrap();
    assert!(data.lines.is_empty());
    assert_eq!(data.starters, vec![(TeamId(7), PlayerId(1))]);
}

#[test]
fn summary_missing_header_errors() {
    assert!(matches!(
        parse_summary(b"{}"),
        Err(ParseError::MissingField(_))
    ));
    assert!(matches!(parse_summary(b"nope"), Err(ParseError::Json(_))));
}

#[test]
fn malformed_stat_cell_skips_only_that_athlete() {
    let body =
        br#"{"header":{"id":"5","competitions":[{"status":{"type":{"name":"STATUS_FINAL"}}}]},
      "boxscore":{"players":[{"team":{"id":"7","abbreviation":"DEN","displayName":"Denver Nuggets"},
       "statistics":[{"labels":["MIN","PTS","FG","3PT","FT","REB","AST","TO","STL","BLK","OREB","DREB","PF","+/-"],"athletes":[
        {"athlete":{"id":"1","displayName":"Bad"},"starter":true,"stats":["99999999","x","1-2","0-0","0-0","0","0","0","0","0","0","0","0","0"]},
        {"athlete":{"id":"2","displayName":"Good"},"starter":false,"stats":["10","4","2-3","0-0","0-0","1","0","0","0","0","0","1","0","+3"]}]}]}]}}"#;
    let data = parse_summary(body).unwrap();
    assert_eq!(data.lines.len(), 1);
    assert_eq!(data.lines[0].player, PlayerId(2));
    assert_eq!(data.lines[0].stats.as_ref().unwrap().pts, 4);
}

#[test]
fn endpoint_roundtrip() {
    let date = NaiveDate::from_ymd_opt(2026, 12, 6).unwrap();
    for e in [
        Endpoint::Scoreboard { date },
        Endpoint::Injuries,
        Endpoint::Summary {
            game: GameId(401937102),
        },
    ] {
        assert_eq!(Endpoint::from_parts(e.name(), &e.params()), Some(e));
    }
    let base = Url::parse(DEFAULT_SITE_BASE).unwrap();
    assert!(
        Endpoint::Summary {
            game: GameId(401937102)
        }
        .url(&base)
        .as_str()
        .ends_with("summary?event=401937102")
    );
    assert!(
        Endpoint::Scoreboard { date }
            .url(&base)
            .as_str()
            .ends_with("scoreboard?dates=20261206")
    );
    assert!(
        Endpoint::Injuries
            .url(&base)
            .as_str()
            .ends_with("/injuries")
    );
    assert_eq!(Endpoint::from_parts("bogus", &Value::Null), None);
}
