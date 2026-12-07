use courtside_domain::{InjuryReport, InjuryStatus, Player, PlayerId, Position, TeamId};
use serde_json::Value;

use super::{ParseError, id_of, push_unique, str_at};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InjuriesData {
    pub reports: Vec<InjuryReport>,
    /// De-duplicated by id.
    pub players: Vec<Player>,
}

pub fn parse_injuries(body: &[u8]) -> Result<InjuriesData, ParseError> {
    let root: Value = serde_json::from_slice(body)?;
    let teams = root
        .get("injuries")
        .and_then(Value::as_array)
        .ok_or(ParseError::MissingField("injuries"))?;
    let mut data = InjuriesData {
        reports: vec![],
        players: vec![],
    };
    for team in teams {
        let team_id = team.get("id").and_then(id_of).map(TeamId);
        let Some(reports) = team.get("injuries").and_then(Value::as_array) else {
            tracing::warn!(team = ?team.get("id"), "injuries entry without report list");
            continue;
        };
        for report in reports {
            match parse_report(report, team_id) {
                Some((report, player)) => {
                    data.reports.push(report);
                    push_unique(&mut data.players, player, |p| p.id);
                }
                None => tracing::warn!(
                    athlete = ?report.pointer("/athlete/displayName"),
                    "skipping injury report without usable athlete id or status"
                ),
            }
        }
    }
    Ok(data)
}

fn parse_report(report: &Value, outer_team: Option<TeamId>) -> Option<(InjuryReport, Player)> {
    let athlete = report.get("athlete")?;
    // The report-level `id` is the injury's id, not the player's; the athlete
    // object in this feed has no `id`, so recover it from its profile links.
    let id = PlayerId(
        athlete
            .get("id")
            .and_then(id_of)
            .or_else(|| id_from_links(athlete))?,
    );
    let team = athlete
        .pointer("/team/id")
        .and_then(id_of)
        .map(TeamId)
        .or(outer_team);
    let status = InjuryStatus::from_espn(str_at(report, "status")?);
    let player = Player {
        id,
        name: str_at(athlete, "displayName")?.to_string(),
        position: athlete
            .pointer("/position/abbreviation")
            .and_then(Value::as_str)
            .and_then(Position::from_espn),
        team,
    };
    let report = InjuryReport {
        player: id,
        team,
        status,
        comment: str_at(report, "shortComment").map(str::to_string),
    };
    Some((report, player))
}

/// Extract `<n>` from a link like `https://www.espn.com/nba/player/_/id/<n>/slug`.
fn id_from_links(athlete: &Value) -> Option<i64> {
    athlete
        .get("links")?
        .as_array()?
        .iter()
        .filter_map(|l| l.get("href")?.as_str())
        .find_map(|href| {
            let rest = href.split("/id/").nth(1)?;
            rest.split('/').next()?.parse().ok()
        })
}
