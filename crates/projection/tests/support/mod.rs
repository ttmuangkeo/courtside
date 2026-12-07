#![allow(dead_code)]
//! Test-league builder: a tiny DSL for assembling teams, players, games and box-score lines.

use chrono::{DateTime, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, GameStatus, Player, PlayerId, Position, ScoringSettings, StatLine,
    TeamId, VenueId,
};
use courtside_projection::History;

#[derive(Default)]
pub struct League {
    teams: Vec<(TeamId, String)>,
    players: Vec<Player>,
    games: Vec<Game>,
    lines: Vec<BoxScoreLine>,
}

impl League {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a team; ids are sequential from 1.
    pub fn team(&mut self, abbr: &str) -> TeamId {
        let id = TeamId(self.teams.len() as i64 + 1);
        self.teams.push((id, abbr.to_string()));
        id
    }

    /// Register a player (ids sequential from 1) on `team`.
    pub fn player(&mut self, name: &str, pos: &str, team: TeamId) -> PlayerId {
        let id = PlayerId(self.players.len() as i64 + 1);
        self.players.push(Player {
            id,
            name: name.to_string(),
            position: Position::from_espn(pos),
            team: Some(team),
        });
        id
    }

    /// Move a player: later `.line`/`.dnp` calls and the built `Player.team` use `team`.
    pub fn trade(&mut self, player: PlayerId, team: TeamId) {
        self.player_mut(player).team = Some(team);
    }

    /// Add a final game; venue is the home team's id.
    pub fn game(&mut self, home: TeamId, away: TeamId, tip: &str) -> GameId {
        let id = GameId(self.games.len() as i64 + 1);
        let tip_at = DateTime::parse_from_rfc3339(tip)
            .expect("tip must be RFC 3339")
            .with_timezone(&Utc);
        self.games.push(Game {
            id,
            tip_at,
            home,
            away,
            venue: Some(VenueId(home.0)),
            status: GameStatus::Final,
        });
        id
    }

    /// A line where `pts == fp` and everything else is 0, so ESPN-standard FP equals `fp`.
    pub fn line(&mut self, game: GameId, player: PlayerId, minutes: u16, fp: u16) {
        self.line_stats(game, player, stat(minutes, fp));
    }

    pub fn line_stats(&mut self, game: GameId, player: PlayerId, stats: StatLine) {
        let team = self.line_team(game, player);
        self.lines.push(BoxScoreLine {
            game,
            player,
            team,
            started: false,
            dnp: None,
            stats: Some(stats),
        });
    }

    pub fn dnp(&mut self, game: GameId, player: PlayerId) {
        let team = self.line_team(game, player);
        self.lines.push(BoxScoreLine {
            game,
            player,
            team,
            started: false,
            dnp: Some("DNP-COACH'S DECISION".to_string()),
            stats: None,
        });
    }

    /// Mark an existing line as a start.
    pub fn start(&mut self, game: GameId, player: PlayerId) {
        let line = self
            .lines
            .iter_mut()
            .rev()
            .find(|l| l.game == game && l.player == player)
            .unwrap_or_else(|| panic!("no line for {player:?} in {game:?} to mark as started"));
        line.started = true;
    }

    pub fn build(&self, scoring: &ScoringSettings) -> History {
        History::build(
            self.games.clone(),
            self.lines.clone(),
            self.players.clone(),
            scoring,
        )
    }

    fn player_mut(&mut self, id: PlayerId) -> &mut Player {
        self.players
            .iter_mut()
            .find(|p| p.id == id)
            .unwrap_or_else(|| panic!("unknown player {id:?}"))
    }

    fn line_team(&self, game: GameId, player: PlayerId) -> TeamId {
        let team = self
            .players
            .iter()
            .find(|p| p.id == player)
            .unwrap_or_else(|| panic!("unknown player {player:?}"))
            .team
            .expect("player has a team");
        let g = self
            .games
            .iter()
            .find(|g| g.id == game)
            .unwrap_or_else(|| panic!("unknown game {game:?}"));
        assert!(
            team == g.home || team == g.away,
            "player {player:?} is on {team:?}, which is neither home nor away in {game:?}"
        );
        team
    }
}

/// A `StatLine` with `pts = fp` and everything else 0 (ESPN-standard FP == `fp`).
pub fn stat(minutes: u16, fp: u16) -> StatLine {
    StatLine {
        minutes,
        pts: fp,
        fgm: 0,
        fga: 0,
        tpm: 0,
        tpa: 0,
        ftm: 0,
        fta: 0,
        oreb: 0,
        dreb: 0,
        reb: 0,
        ast: 0,
        stl: 0,
        blk: 0,
        tov: 0,
        pf: 0,
        plus_minus: 0,
    }
}
