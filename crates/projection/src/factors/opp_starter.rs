//! Opponent-starter-out effect, learned from history: how much better players of a position group
//! score when the opposing team's regular starter at that group is missing.

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use courtside_domain::{PlayerId, PosGroup, TeamId};

use super::usage::{line, name};
use super::{Adjustment, Ctx, pct};
use crate::baseline::baseline;
use crate::history::History;
use crate::params::{Factor, ModelParams};
use crate::stats::{ratio, shrink};

/// Player-games whose as-of baseline is under this many minutes are left out of the fit
/// (fringe players' per-minute rates are too noisy).
const MIN_BASELINE_MINUTES: f64 = 15.0;

/// A team's regular starter at a group is chosen from its previous this-many games.
const STARTER_LOOKBACK_GAMES: usize = 10;

/// Learned relative effect per position group.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OppStarterModel {
    /// `(mean ratio when the opposing regular starter is out − mean ratio when present,
    /// number of "out" samples)`.
    pub beta: HashMap<PosGroup, (f64, u32)>,
}

#[derive(Default)]
struct Acc {
    out_sum: f64,
    out_n: u32,
    present_sum: f64,
    present_n: u32,
}

/// Fit the opponent-starter-out effect from every final game before `as_of`.
///
/// For each played player-game whose player has a known position group and a baseline (as of that
/// game's tip) of ≥ `MIN_BASELINE_MINUTES`, take `ratio = (fp/min) / baseline.rate − 1`. The
/// opponent's regular starter at the player's group is the player, still on the opponent as of
/// the tip, with the most starts for the opponent in its previous `STARTER_LOOKBACK_GAMES` games
/// (ties → lowest id); player-games with no such starter are skipped. He is "out" when he has no
/// played line for the opponent in the game.
/// `beta[g] = mean(ratio | out) − mean(ratio | present)` with `n = count(out)`, only for groups
/// with samples on both sides.
///
/// # No leakage
/// Each player-game uses a baseline and regular starters computed only from games strictly
/// before that game's tip, and the whole fit uses only games strictly before `as_of`, so a
/// backtest of game G (fit as of G's tip) never sees G or anything later.
///
/// # Cost
/// O(player-games × lookback): each player-game computes one baseline (O(`lookback_games`)).
/// Regular starters are computed once per (team, game) and reused for every player-game on the
/// other side (O(`STARTER_LOOKBACK_GAMES` × roster)). Each baseline is needed by exactly one
/// player-game, so there is nothing further to cache.
pub fn fit_opp_starter(h: &History, as_of: DateTime<Utc>, params: &ModelParams) -> OppStarterModel {
    let mut acc: HashMap<PosGroup, Acc> = HashMap::new();
    for &g in h.games_in(DateTime::<Utc>::MIN_UTC, as_of) {
        let lines = h.game_lines(g);
        // Regular starters per team as of this game's tip (both teams share the tip).
        let mut starters: HashMap<TeamId, HashMap<PosGroup, PlayerId>> = HashMap::new();
        for pg in lines.iter().filter(|pg| pg.played) {
            let Some(group) = h.group(pg.player) else {
                continue;
            };
            let Some(base) = baseline(h, pg.player, pg.tip_at, params)
                .filter(|b| b.minutes >= MIN_BASELINE_MINUTES)
            else {
                continue;
            };
            let Some(&starter) = starters
                .entry(pg.opponent)
                .or_insert_with(|| regular_starters(h, pg.opponent, pg.tip_at))
                .get(&group)
            else {
                continue;
            };
            let Some(r) = ratio(pg.fp, pg.minutes).and_then(|rate| ratio(rate, base.rate)) else {
                continue;
            };
            let r = r - 1.0;
            let a = acc.entry(group).or_default();
            // Present only if he played *for the opponent* in this game.
            if line(h, g, starter).is_some_and(|s| s.played && s.team == pg.opponent) {
                a.present_sum += r;
                a.present_n += 1;
            } else {
                a.out_sum += r;
                a.out_n += 1;
            }
        }
    }

    let beta = acc
        .into_iter()
        .filter_map(|(group, a)| {
            let out = ratio(a.out_sum, f64::from(a.out_n))?;
            let present = ratio(a.present_sum, f64::from(a.present_n))?;
            let b = out - present;
            b.is_finite().then_some((group, (b, a.out_n)))
        })
        .collect();
    OppStarterModel { beta }
}

/// Adjustment when the opponent's regular starter at the player's group (as of `c.as_of`) is in
/// `c.outs` and the model has an effect for the group: `e = shrink(beta, n, k_opp_starter)`,
/// `delta_fp = e × rate × expected_minutes`.
pub fn opp_starter_out(c: &Ctx, m: &OppStarterModel) -> Option<Adjustment> {
    let group = c.h.group(c.player)?;
    let starter = *regular_starters(c.h, c.opponent, c.as_of).get(&group)?;
    if !c.outs.contains(&starter) {
        return None;
    }
    let &(beta, n) = m.beta.get(&group)?;
    let e = shrink(beta, n, c.params.k_opp_starter);
    let delta_fp = e * c.base.rate * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    let (one, many) = match group {
        PosGroup::G => ("guard", "guards"),
        PosGroup::F => ("forward", "forwards"),
        PosGroup::C => ("center", "centers"),
    };
    Some(Adjustment {
        factor: Factor::OppStarterOut,
        delta_fp,
        n,
        kept: shrink(1.0, n, c.params.k_opp_starter),
        reason: format!(
            "{delta_fp:+.1}: the opponent's usual starting {one}, {}, is OUT; across the \
             league, {many} score {} per minute when the {one} they face is missing ({n} games)",
            name(c.h, starter),
            pct(beta, "more", "less"),
        ),
    })
}

/// `team`'s regular starter per position group as of `before`: among players still on `team` as
/// of `before` (`current_team`), the one with the most starts for `team` in its previous
/// `STARTER_LOOKBACK_GAMES` games, ties broken by lowest id. Groups with no such start (or
/// players with unknown position) are absent.
fn regular_starters(
    h: &History,
    team: TeamId,
    before: DateTime<Utc>,
) -> HashMap<PosGroup, PlayerId> {
    let games = h.team_games(team, before);
    let recent = &games[games.len().saturating_sub(STARTER_LOOKBACK_GAMES)..];
    let mut starts: BTreeMap<PlayerId, u32> = BTreeMap::new();
    for &g in recent {
        for pg in h.game_lines(g) {
            if pg.started && pg.team == team {
                *starts.entry(pg.player).or_default() += 1;
            }
        }
    }
    let mut best: HashMap<PosGroup, (PlayerId, u32)> = HashMap::new();
    // Ascending ids + strict `>` keep the lowest id on ties.
    for (p, n) in starts {
        // A starter traded away since is not the team's starter any more.
        if h.current_team(p, before) != Some(team) {
            continue;
        }
        let Some(group) = h.group(p) else {
            continue;
        };
        if best.get(&group).is_none_or(|&(_, m)| n > m) {
            best.insert(group, (p, n));
        }
    }
    best.into_iter().map(|(g, (p, _))| (g, p)).collect()
}
