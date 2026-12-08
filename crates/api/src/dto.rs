//! JSON response shapes. The frontend's TypeScript types mirror these.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use courtside_domain::{
    Game, GameId, GameStatus, InjuryStatus, Player, Team, TeamId, Venue, VenueId, nba_game_date,
};
use courtside_store::InjuryRow;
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

impl From<&Player> for PlayerRef {
    fn from(p: &Player) -> Self {
        Self {
            id: p.id.0,
            name: p.name.clone(),
            position: p.position.map(|pos| pos.as_str().to_string()),
        }
    }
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

    /// `game` from `team`'s side; `None` when either score is unknown.
    pub fn team_game(&self, team: TeamId, game: &Game) -> Option<TeamGameDto> {
        let opp = if game.home == team {
            game.away
        } else {
            game.home
        };
        let team_score = *self.scores.get(&(game.id, team))?;
        let opp_score = *self.scores.get(&(game.id, opp))?;
        Some(TeamGameDto {
            game_id: game.id.0,
            date: nba_game_date(game.tip_at),
            opponent: self.team_ref(opp),
            home: game.home == team,
            team_score,
            opp_score,
            result: if team_score > opp_score { "W" } else { "L" },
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
    /// Position buckets with data, in `G, F, C` order.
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
    /// `G | F | C`: guards, forwards or centers (exact positions are grouped).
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
    pub verdict: VerdictDto,
    pub minutes: MinutesDto,
}

/// The start/sit call for one projection.
#[derive(Debug, Clone, Serialize)]
pub struct VerdictDto {
    /// `start | sit`.
    pub call: &'static str,
    /// `big_night | quieter_night`, or `null` when the swing is unremarkable.
    pub note: Option<&'static str>,
    /// The factor behind the biggest adjustment (same labels as `AdjustmentDto.factor`), or `null`.
    pub driver: Option<&'static str>,
}

/// Usual vs expected minutes, and the OUT teammates whose minutes were freed.
#[derive(Debug, Clone, Serialize)]
pub struct MinutesDto {
    pub usual: f64,
    pub expected: f64,
    /// Expected minutes are well above the usual.
    pub bump: bool,
    pub freed_by: Vec<FreedDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FreedDto {
    pub player: PlayerRef,
    pub minutes: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AdjustmentDto {
    /// `minutes | usage | dvp | opp_starter_out | pace | head_to_head | arena`.
    pub factor: &'static str,
    pub delta_fp: f64,
    pub n: u32,
    /// Share of the raw effect kept after sample-size shrinkage, `0..=1` (`1` = not shrunk).
    pub kept: f64,
    pub reason: String,
}

/// One injury snapshot.
#[derive(Debug, Clone, Serialize)]
pub struct InjuryDto {
    /// ESPN spelling, e.g. `Out`.
    pub status: String,
    pub comment: Option<String>,
    pub observed_at: DateTime<Utc>,
}

impl From<&InjuryRow> for InjuryDto {
    fn from(r: &InjuryRow) -> Self {
        Self {
            status: r.status.as_str(),
            comment: r.comment.clone(),
            observed_at: r.observed_at,
        }
    }
}

impl InjuryDto {
    /// The current injury to show: `None` when there is no snapshot or the
    /// player is listed as Active.
    pub fn current(row: Option<&InjuryRow>) -> Option<Self> {
        row.filter(|r| r.status != InjuryStatus::Active)
            .map(Self::from)
    }
}

/// `GET /api/teams/{id}`.
#[derive(Debug, Clone, Serialize)]
pub struct TeamPageDto {
    pub team: TeamRef,
    /// Ordered by player name.
    pub roster: Vec<RosterDto>,
    /// The last 10 finals, newest first.
    pub recent: Vec<TeamGameDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RosterDto {
    pub player: PlayerRef,
    /// `None` when there is no snapshot or the latest status is Active.
    pub injury: Option<InjuryDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TeamGameDto {
    pub game_id: i64,
    pub date: NaiveDate,
    pub opponent: TeamRef,
    pub home: bool,
    pub team_score: u32,
    pub opp_score: u32,
    /// `W | L`.
    pub result: &'static str,
}

/// `GET /api/players/{id}`.
#[derive(Debug, Clone, Serialize)]
pub struct PlayerPageDto {
    pub player: PlayerRef,
    /// Current team; `None` when the player is on no roster.
    pub team: Option<TeamRef>,
    pub injury: Option<InjuryDto>,
    /// Newest first.
    pub injury_history: Vec<InjuryDto>,
    /// This season's final games, newest first.
    pub log: Vec<LogLineDto>,
}

/// One game in a player's log. Stat fields are `None` on DNP lines.
#[derive(Debug, Clone, Serialize)]
pub struct LogLineDto {
    pub game_id: i64,
    pub date: NaiveDate,
    pub opponent: TeamRef,
    pub home: bool,
    pub started: bool,
    pub dnp: Option<String>,
    pub minutes: Option<u16>,
    pub pts: Option<u16>,
    pub reb: Option<u16>,
    pub ast: Option<u16>,
    pub stl: Option<u16>,
    pub blk: Option<u16>,
    pub tov: Option<u16>,
    pub fgm: Option<u16>,
    pub fga: Option<u16>,
    pub tpm: Option<u16>,
    pub tpa: Option<u16>,
    pub ftm: Option<u16>,
    pub fta: Option<u16>,
    /// ESPN standard fantasy points.
    pub fp: Option<f64>,
}
