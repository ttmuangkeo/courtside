use courtside_domain::{
    BoxScoreLine, GameId, GameStatus, InjuryReport, InjuryStatus, Player, PlayerId, Position,
    StatLine, Team, TeamId, Venue,
};
use serde_json::Value;

use super::{ParseError, id_of, push_unique, str_at, team_from, venue_from};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryData {
    pub game: GameId,
    pub status: GameStatus,
    pub venue: Option<Venue>,
    pub teams: Vec<Team>,
    pub players: Vec<Player>,
    /// Empty for games that have not started (no `boxscore.players`).
    pub lines: Vec<BoxScoreLine>,
    /// ESPN's summary has no `shortComment`, so `comment` is always `None` here;
    /// consumers must treat it as "unknown", not "cleared", and must not let it
    /// overwrite a comment from the league injuries feed.
    pub injuries: Vec<InjuryReport>,
    /// Every athlete with `starter == true`, regardless of whether stats parsed,
    /// because ESPN may publish starter flags before stats exist (pre-tip / early
    /// game), and confirmed starters are the time-critical signal.
    pub starters: Vec<(TeamId, PlayerId)>,
}

pub fn parse_summary(body: &[u8]) -> Result<SummaryData, ParseError> {
    let root: Value = serde_json::from_slice(body)?;
    let header = root
        .get("header")
        .ok_or(ParseError::MissingField("header"))?;
    let game = header
        .get("id")
        .and_then(id_of)
        .map(GameId)
        .ok_or(ParseError::MissingField("header.id"))?;
    let status = header
        .pointer("/competitions/0/status/type/name")
        .and_then(Value::as_str)
        .map(GameStatus::from_espn)
        .ok_or(ParseError::MissingField(
            "header.competitions[0].status.type.name",
        ))?;

    let mut data = SummaryData {
        game,
        status,
        venue: root.pointer("/gameInfo/venue").and_then(venue_from),
        teams: vec![],
        players: vec![],
        lines: vec![],
        injuries: vec![],
        starters: vec![],
    };

    for competitor in array_at(header, "/competitions/0/competitors") {
        match competitor.get("team").and_then(team_from) {
            Some(team) => push_unique(&mut data.teams, team, |t| t.id),
            None => tracing::warn!("skipping header competitor without a usable team"),
        }
    }

    for team_box in array_at(&root, "/boxscore/players") {
        let Some(team) = team_box.get("team").and_then(team_from) else {
            tracing::warn!("skipping box score block without a usable team");
            continue;
        };
        let team_id = team.id;
        push_unique(&mut data.teams, team, |t| t.id);
        let Some(group) = team_box.pointer("/statistics/0") else {
            continue;
        };
        let labels: Vec<&str> = group
            .get("labels")
            .or_else(|| group.get("names"))
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        for entry in array_at(group, "/athletes") {
            let is_starter = entry.get("starter").and_then(Value::as_bool) == Some(true);
            if let (true, Some(pid)) = (
                is_starter,
                entry.pointer("/athlete/id").and_then(id_of).map(PlayerId),
            ) {
                push_unique(&mut data.starters, (team_id, pid), |s| *s);
            }
            match parse_athlete(entry, game, team_id, &labels) {
                Ok(Some((line, player))) => {
                    data.lines.push(line);
                    push_unique(&mut data.players, player, |p| p.id);
                }
                Ok(None) => {}
                Err(()) => tracing::warn!(
                    athlete = ?entry.pointer("/athlete/displayName"),
                    "skipping malformed box score athlete"
                ),
            }
        }
    }

    for team_entry in array_at(&root, "/injuries") {
        let team = team_entry.pointer("/team/id").and_then(id_of).map(TeamId);
        for inj in array_at(team_entry, "/injuries") {
            let id = inj.pointer("/athlete/id").and_then(id_of);
            let status = str_at(inj, "status");
            match (id, status) {
                (Some(id), Some(status)) => data.injuries.push(InjuryReport {
                    player: PlayerId(id),
                    team,
                    status: InjuryStatus::from_espn(status),
                    comment: str_at(inj, "shortComment").map(str::to_string),
                }),
                _ => tracing::warn!("skipping malformed summary injury entry"),
            }
        }
    }
    Ok(data)
}

fn array_at<'a>(v: &'a Value, pointer: &str) -> impl Iterator<Item = &'a Value> {
    v.pointer(pointer)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// `Ok(None)`: a legitimate athlete with nothing to record (no stats); `Err`: malformed.
fn parse_athlete(
    entry: &Value,
    game: GameId,
    team: TeamId,
    labels: &[&str],
) -> Result<Option<(BoxScoreLine, Player)>, ()> {
    let athlete = entry.get("athlete").ok_or(())?;
    let id = PlayerId(athlete.get("id").and_then(id_of).ok_or(())?);
    let player = Player {
        id,
        name: str_at(athlete, "displayName").ok_or(())?.to_string(),
        position: athlete
            .pointer("/position/abbreviation")
            .and_then(Value::as_str)
            .and_then(Position::from_espn),
        team: Some(team),
    };
    let started = entry
        .get("starter")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // `reason` is present on every athlete (even those who played), so it is
    // only meaningful when `didNotPlay` is set.
    if entry.get("didNotPlay").and_then(Value::as_bool) == Some(true) {
        let reason = str_at(entry, "reason").unwrap_or("DNP").to_string();
        let line = BoxScoreLine {
            game,
            player: id,
            team,
            started,
            dnp: Some(reason),
            stats: None,
        };
        return Ok(Some((line, player)));
    }

    let cells = entry.get("stats").and_then(Value::as_array);
    let Some(cells) = cells.filter(|c| !c.is_empty()) else {
        tracing::warn!(player = id.0, "box score athlete has no stats; skipping");
        return Ok(None);
    };
    let stats = parse_stats(labels, cells).ok_or(())?;
    let line = BoxScoreLine {
        game,
        player: id,
        team,
        started,
        dnp: None,
        stats: Some(stats),
    };
    Ok(Some((line, player)))
}

/// Map stat cells to a [`StatLine`] by column label, never by position, so a
/// reordered or extended column set still parses correctly.
fn parse_stats(labels: &[&str], cells: &[Value]) -> Option<StatLine> {
    let cell = |label: &str| -> Option<&str> {
        let i = labels.iter().position(|l| *l == label)?;
        cells.get(i)?.as_str()
    };
    let num = |label: &str| -> Option<u16> { cell(label)?.parse().ok() };
    let made_att = |label: &str| -> Option<(u16, u16)> {
        let (m, a) = cell(label)?.split_once('-')?;
        Some((m.parse().ok()?, a.parse().ok()?))
    };
    let (fgm, fga) = made_att("FG")?;
    let (tpm, tpa) = made_att("3PT")?;
    let (ftm, fta) = made_att("FT")?;
    Some(StatLine {
        minutes: num("MIN")?,
        pts: num("PTS")?,
        fgm,
        fga,
        tpm,
        tpa,
        ftm,
        fta,
        oreb: num("OREB")?,
        dreb: num("DREB")?,
        reb: num("REB")?,
        ast: num("AST")?,
        stl: num("STL")?,
        blk: num("BLK")?,
        tov: num("TO")?,
        pf: num("PF")?,
        plus_minus: cell("+/-")?.parse().ok()?,
    })
}
