use courtside_domain::{Game, GameId, GameStatus, Team, TeamId, Venue};
use serde_json::Value;

use super::{ParseError, id_of, parse_espn_time, push_unique, str_at, team_from, venue_from};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreboardData {
    pub games: Vec<Game>,
    /// De-duplicated by id.
    pub teams: Vec<Team>,
    /// De-duplicated by id.
    pub venues: Vec<Venue>,
}

pub fn parse_scoreboard(body: &[u8]) -> Result<ScoreboardData, ParseError> {
    let root: Value = serde_json::from_slice(body)?;
    let events = root
        .get("events")
        .and_then(Value::as_array)
        .ok_or(ParseError::MissingField("events"))?;
    let mut data = ScoreboardData {
        games: vec![],
        teams: vec![],
        venues: vec![],
    };
    for event in events {
        match parse_event(event) {
            Some((game, teams, venue)) => {
                data.games.push(game);
                for t in teams {
                    push_unique(&mut data.teams, t, |t| t.id);
                }
                if let Some(v) = venue {
                    push_unique(&mut data.venues, v, |v| v.id);
                }
            }
            None => tracing::warn!(
                event_id = ?event.get("id"),
                "skipping malformed scoreboard event"
            ),
        }
    }
    Ok(data)
}

fn parse_event(event: &Value) -> Option<(Game, Vec<Team>, Option<Venue>)> {
    let id = GameId(id_of(event.get("id")?)?);
    let tip_at = parse_espn_time(str_at(event, "date")?)?;
    let status = GameStatus::from_espn(event.pointer("/status/type/name")?.as_str()?);
    let comp = event.pointer("/competitions/0")?;
    let venue = comp.get("venue").and_then(venue_from);

    let mut home: Option<TeamId> = None;
    let mut away: Option<TeamId> = None;
    let mut teams = vec![];
    for c in comp.get("competitors")?.as_array()? {
        let team = team_from(c.get("team")?)?;
        match str_at(c, "homeAway")? {
            "home" => home = Some(team.id),
            "away" => away = Some(team.id),
            _ => return None,
        }
        teams.push(team);
    }
    let game = Game {
        id,
        tip_at,
        home: home?,
        away: away?,
        venue: venue.as_ref().map(|v| v.id),
        status,
    };
    Some((game, teams, venue))
}
