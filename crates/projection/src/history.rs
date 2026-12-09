//! As-of history index over final games and their box-score lines.
//!
//! # Why "as-of"
//! Every query takes an `as_of` instant and sees only games with `tip_at < as_of`, strictly.
//! A backtest projects game G using `as_of = G.tip_at`, so G itself (and anything later) is
//! invisible by construction. Using `<=` would leak the answer into the prediction; `<` makes
//! that impossible rather than merely avoided.
//!
//! # Layout
//! - Per-player log and per-game lines: both are `Vec<PlayerGame>`, so each line is stored
//!   twice. That duplication buys O(1) lookup in both directions without pointer chasing.
//! - Per-team and global game indexes are struct-of-arrays: a `Vec<DateTime<Utc>>` of tip times
//!   next to a parallel `Vec<GameId>`, both sorted by `(tip_at, GameId)`. The tip times are
//!   contiguous, so the as-of cut is one `partition_point` and the result is a sub-slice of the
//!   id vec (no allocation).
//! - Only `Final` games are indexed; lines for unknown or non-final games, or whose team
//!   didn't play in the game, are dropped.
//!
//! # Complexity
//! `build` is O(L log L) for L lines (sorting dominates). `player_log`, `team_games` and
//! `games_in` are O(log n) binary searches; `current_team` is O(log n); `rotation` is
//! O(window * roster * log n) on top of those (`current_team` per line).

use std::collections::{BTreeSet, HashMap};

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{
    BoxScoreLine, Game, GameId, Player, PlayerId, PosGroup, ScoringSettings, TeamId, VenueId,
};

/// One player's line in one game, flattened for fast scans.
///
/// DNP (or stats-less) lines are kept with `played == false` and zeroed numbers, so "was on the roster but sat"
/// is distinguishable from "no line at all".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerGame {
    pub player: PlayerId,
    pub game: GameId,
    pub tip_at: DateTime<Utc>,
    pub team: TeamId,
    pub opponent: TeamId,
    pub venue: Option<VenueId>,
    pub home: bool,
    pub started: bool,
    /// `dnp.is_none() && minutes > 0`. A 0-minute line with stats keeps its numbers.
    pub played: bool,
    pub minutes: f64,
    /// Fantasy points under the league's `ScoringSettings`.
    pub fp: f64,
    pub fga: f64,
    pub fta: f64,
    pub oreb: f64,
    pub tov: f64,
}

/// Game ids sorted by `(tip_at, GameId)`, with tip times in a parallel vec.
#[derive(Debug, Default)]
struct TimeIndex {
    tips: Vec<DateTime<Utc>>,
    ids: Vec<GameId>,
}

impl TimeIndex {
    /// Games with `tip_at < t`.
    fn before(&self, t: DateTime<Utc>) -> &[GameId] {
        &self.ids[..self.tips.partition_point(|&x| x < t)]
    }

    /// Games with `from <= tip_at < to`.
    fn between(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> &[GameId] {
        let lo = self.tips.partition_point(|&x| x < from);
        let hi = self.tips.partition_point(|&x| x < to).max(lo);
        &self.ids[lo..hi]
    }
}

/// Immutable, as-of-queryable view of the league's played games. See the module docs.
#[derive(Debug)]
pub struct History {
    games: HashMap<GameId, Game>,
    players: HashMap<PlayerId, Player>,
    /// Per player, ascending by `(tip_at, GameId)`.
    player_logs: HashMap<PlayerId, Vec<PlayerGame>>,
    /// Per game, ascending by player id.
    game_lines: HashMap<GameId, Vec<PlayerGame>>,
    team_games: HashMap<TeamId, TimeIndex>,
    all_games: TimeIndex,
}

impl History {
    /// Index `games` and `lines`. Every game is kept for [`History::game`], but only final games
    /// (and their lines) enter the time indexes; lines for unknown or non-final games, or whose
    /// team didn't play in the game, are dropped.
    ///
    /// Assumes at most one line per (game, player) — the store's primary key guarantees it.
    pub fn build(
        games: Vec<Game>,
        lines: Vec<BoxScoreLine>,
        players: Vec<Player>,
        scoring: &ScoringSettings,
    ) -> History {
        let games: HashMap<GameId, Game> = games.into_iter().map(|g| (g.id, g)).collect();
        let players: HashMap<PlayerId, Player> = players.into_iter().map(|p| (p.id, p)).collect();

        let mut finals: Vec<&Game> = games.values().filter(|g| g.status.is_final()).collect();
        finals.sort_by_key(|g| (g.tip_at, g.id));

        let mut all_games = TimeIndex::default();
        let mut team_games: HashMap<TeamId, TimeIndex> = HashMap::new();
        for g in &finals {
            all_games.tips.push(g.tip_at);
            all_games.ids.push(g.id);
            for t in [g.home, g.away] {
                let idx = team_games.entry(t).or_default();
                idx.tips.push(g.tip_at);
                idx.ids.push(g.id);
            }
        }

        let mut player_logs: HashMap<PlayerId, Vec<PlayerGame>> = HashMap::new();
        let mut game_lines: HashMap<GameId, Vec<PlayerGame>> = HashMap::new();
        for line in lines {
            let Some(game) = games
                .get(&line.game)
                .filter(|g| g.status.is_final() && (line.team == g.home || line.team == g.away))
            else {
                continue;
            };
            let pg = player_game(game, &line, scoring);
            player_logs.entry(pg.player).or_default().push(pg);
            game_lines.entry(pg.game).or_default().push(pg);
        }
        for log in player_logs.values_mut() {
            log.sort_by_key(|pg| (pg.tip_at, pg.game));
        }
        for ls in game_lines.values_mut() {
            ls.sort_by_key(|pg| pg.player);
        }

        History {
            games,
            players,
            player_logs,
            game_lines,
            team_games,
            all_games,
        }
    }

    /// Not as-of filtered; call with ids from `team_games` / `games_in`, or the target game itself.
    pub fn game(&self, id: GameId) -> Option<&Game> {
        self.games.get(&id)
    }

    /// `Player.team` is today's team, not the team as of a past date — use
    /// [`History::current_team`] for anything as-of.
    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        self.players.get(&id)
    }

    /// The player's lines (DNPs included) strictly before `as_of`, oldest first.
    pub fn player_log(&self, p: PlayerId, as_of: DateTime<Utc>) -> &[PlayerGame] {
        match self.player_logs.get(&p) {
            Some(log) => &log[..log.partition_point(|pg| pg.tip_at < as_of)],
            None => &[],
        }
    }

    /// Every line of one game, ascending by player id.
    ///
    /// Not as-of filtered; call with ids from `team_games` / `games_in`, or the target game itself.
    pub fn game_lines(&self, g: GameId) -> &[PlayerGame] {
        self.game_lines.get(&g).map_or(&[], Vec::as_slice)
    }

    /// The team's final games strictly before `as_of`, oldest first.
    pub fn team_games(&self, t: TeamId, as_of: DateTime<Utc>) -> &[GameId] {
        self.team_games.get(&t).map_or(&[], |idx| idx.before(as_of))
    }

    /// All final games with `from <= tip_at < to`, oldest first.
    pub fn games_in(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> &[GameId] {
        self.all_games.between(from, to)
    }

    /// The team on the player's most recent line before `as_of` (follows trades).
    pub fn current_team(&self, p: PlayerId, as_of: DateTime<Utc>) -> Option<TeamId> {
        self.player_log(p, as_of).last().map(|pg| pg.team)
    }

    /// Players who currently belong to `t` and played in any of its last `window` games
    /// before `as_of` that tipped no more than `max_age_days` before it, sorted by id.
    ///
    /// The age cut is what keeps last season's roster out of this season's opener: after an
    /// offseason every one of the team's last `window` games is months old, so without
    /// preseason games the rotation is empty until the team plays again (with them, as stored
    /// today, it is the preseason roster). Without it, a player who left in free agency would
    /// still be projected for his old team (his last line is theirs) and a newcomer would be
    /// missing. The team's game ids and tip times are parallel and sorted, so the cut is one
    /// more binary search.
    pub fn rotation(
        &self,
        t: TeamId,
        as_of: DateTime<Utc>,
        window: usize,
        max_age_days: i64,
    ) -> Vec<PlayerId> {
        let Some(idx) = self.team_games.get(&t) else {
            return Vec::new();
        };
        let since = Duration::try_days(max_age_days)
            .and_then(|age| as_of.checked_sub_signed(age))
            .unwrap_or(DateTime::<Utc>::MIN_UTC);
        let games = idx.between(since, as_of);
        let recent = &games[games.len().saturating_sub(window)..];
        let mut out = BTreeSet::new();
        for &g in recent {
            for pg in self.game_lines(g) {
                if pg.played && pg.team == t && self.current_team(pg.player, as_of) == Some(t) {
                    out.insert(pg.player);
                }
            }
        }
        out.into_iter().collect()
    }

    /// The player's position group, when his position is known.
    pub fn group(&self, p: PlayerId) -> Option<PosGroup> {
        self.players.get(&p)?.position.map(|pos| pos.group())
    }
}

fn player_game(game: &Game, line: &BoxScoreLine, scoring: &ScoringSettings) -> PlayerGame {
    let home = line.team == game.home;
    let opponent = if home { game.away } else { game.home };
    let (played, minutes, fp, fga, fta, oreb, tov) = match (&line.dnp, &line.stats) {
        (None, Some(s)) => (
            s.minutes > 0,
            f64::from(s.minutes),
            scoring.fantasy_points(s),
            f64::from(s.fga),
            f64::from(s.fta),
            f64::from(s.oreb),
            f64::from(s.tov),
        ),
        _ => (false, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
    };
    PlayerGame {
        player: line.player,
        game: line.game,
        tip_at: game.tip_at,
        team: line.team,
        opponent,
        venue: game.venue,
        home,
        started: line.started,
        played,
        minutes,
        fp,
        fga,
        fta,
        oreb,
        tov,
    }
}
