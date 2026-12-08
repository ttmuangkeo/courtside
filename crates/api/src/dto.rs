//! JSON response shapes. The frontend's TypeScript types mirror these.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{Game, GameId, GameStatus, Team, TeamId, Venue, VenueId, nba_game_date};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct TeamRef {
    pub id: i64,
    pub abbreviation: String,
    pub name: String,
}

impl From<&Team> for TeamRef {
    fn from(t: &Team) -> Self {
        Self {
            id: t.id.0,
            abbreviation: t.abbreviation.clone(),
            name: t.name.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct PlayerRef {
    pub id: i64,
    pub name: String,
    pub position: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VenueDto {
    pub name: String,
    pub city: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GameDto {
    pub id: i64,
    pub date: NaiveDate,
    pub tip_at: DateTime<Utc>,
    /// `scheduled | live | final | postponed | canceled | delayed | other`.
    pub status: &'static str,
    pub venue: Option<VenueDto>,
    pub home: TeamRef,
    pub away: TeamRef,
    /// Present only for games with a final box score.
    pub home_score: Option<u32>,
    pub away_score: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScheduleDto {
    pub date: NaiveDate,
    pub prev_date: NaiveDate,
    pub next_date: NaiveDate,
    pub games: Vec<GameDto>,
}

/// Coarse status label for the UI.
pub fn status_label(status: &GameStatus) -> &'static str {
    match status {
        GameStatus::Scheduled => "scheduled",
        GameStatus::InProgress | GameStatus::Halftime | GameStatus::EndOfPeriod => "live",
        GameStatus::Final => "final",
        GameStatus::Postponed => "postponed",
        GameStatus::Canceled => "canceled",
        GameStatus::Delayed => "delayed",
        GameStatus::Other(_) => "other",
    }
}

/// Team, venue and score lookups used to turn a [`Game`] into a [`GameDto`].
pub struct GameLookups {
    teams: HashMap<TeamId, Team>,
    venues: HashMap<VenueId, Venue>,
    scores: HashMap<(GameId, TeamId), u32>,
}

impl GameLookups {
    pub fn new(
        teams: Vec<Team>,
        venues: Vec<Venue>,
        scores: HashMap<(GameId, TeamId), u32>,
    ) -> Self {
        Self {
            teams: teams.into_iter().map(|t| (t.id, t)).collect(),
            venues: venues.into_iter().map(|v| (v.id, v)).collect(),
            scores,
        }
    }

    /// A team reference; a team missing from the catalog (should not happen,
    /// games reference teams by foreign key) falls back to its id.
    pub fn team_ref(&self, id: TeamId) -> TeamRef {
        self.teams
            .get(&id)
            .map(TeamRef::from)
            .unwrap_or_else(|| TeamRef {
                id: id.0,
                abbreviation: id.0.to_string(),
                name: id.0.to_string(),
            })
    }

    pub fn game_dto(&self, game: &Game) -> GameDto {
        GameDto {
            id: game.id.0,
            date: nba_game_date(game.tip_at),
            tip_at: game.tip_at,
            status: status_label(&game.status),
            venue: game
                .venue
                .and_then(|v| self.venues.get(&v))
                .map(|v| VenueDto {
                    name: v.name.clone(),
                    city: v.city.clone(),
                }),
            home: self.team_ref(game.home),
            away: self.team_ref(game.away),
            home_score: self.scores.get(&(game.id, game.home)).copied(),
            away_score: self.scores.get(&(game.id, game.away)).copied(),
        }
    }
}

/// Everything the matchup screen shows for one game.
#[derive(Debug, Clone, Serialize)]
pub struct MatchupDto {
    pub game: GameDto,
    pub strip: StripDto,
    /// Players treated as OUT for this game, ascending by id.
    pub outs: Vec<OutDto>,
    /// In engine order (delta descending); empty for postponed/canceled games.
    pub projections: Vec<ProjectionDto>,
    pub notes: Vec<String>,
}

/// Team comparison strip, everything as of the tip.
#[derive(Debug, Clone, Serialize)]
pub struct StripDto {
    pub home: SideDto,
    pub away: SideDto,
    pub league_pace: Option<f64>,
    /// This season's earlier meetings, oldest first.
    pub series: Vec<GameDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SideDto {
    pub team: TeamRef,
    pub last10: RecordDto,
    pub pace: Option<f64>,
    pub pace_games: u32,
    /// Positions with data, in `PG, SG, SF, PF, C` order.
    pub dvp: Vec<DvpDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecordDto {
    pub wins: u32,
    pub losses: u32,
}

/// Fantasy points this team's defense allows to a position, relative to the
/// league.
#[derive(Debug, Clone, Serialize)]
pub struct DvpDto {
    pub position: &'static str,
    /// Percent above (positive) or below the league average.
    pub pct: f64,
    pub games: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct OutDto {
    pub player: PlayerRef,
    pub team_id: i64,
    /// ESPN spelling, e.g. `Out`.
    pub status: String,
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectionDto {
    pub player: PlayerRef,
    pub team_id: i64,
    pub baseline_fp: f64,
    pub projected_fp: f64,
    pub delta: f64,
    /// `low | medium | high`.
    pub confidence: &'static str,
    pub adjustments: Vec<AdjustmentDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdjustmentDto {
    /// `minutes | usage | dvp | opp_starter_out | pace | head_to_head | arena`.
    pub factor: &'static str,
    pub delta_fp: f64,
    pub n: u32,
    pub reason: String,
}
