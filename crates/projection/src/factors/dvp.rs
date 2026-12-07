//! Defense vs. position (DvP): does this opponent give up more or fewer fantasy points per
//! minute than the league to players of the same kind as ours?
//!
//! # Formula
//! The bucket is the player's exact `Position` when it is PG/SG/SF/PF/C. A hybrid `G` or `F`
//! has no precise bucket, so he is matched by `PosGroup` (all guards / all forwards). A player
//! with no known position gets no factor.
//!
//! - `Allowed` = over the opponent's last `dvp_window` games before `as_of`, the recency-weighted
//!   ratio `Σ w·FP / Σ w·min` of *opposing* played lines in the bucket (lines whose team is not
//!   the opponent). Weights are `ewma_weights(·, dvp_half_life)`, index 0 = the opponent's most
//!   recent game, applied per game.
//! - `League` = the unweighted `Σ FP / Σ min` of every played line in the bucket across all
//!   final games in `[as_of - league_window_days, as_of)`.
//! - `e = shrink(Allowed / League - 1, n_opp_games, k_dvp)` where `n_opp_games` is the number of
//!   window games that contained at least one matching line.
//! - `delta_fp = e × base.rate × expected_minutes`.
//!
//! Returns `None` when the position is unknown, `base.rate <= 0`, when no matching line exists
//! for the opponent or the league, or when `League <= 0`. The reason text quotes the raw
//! (unshrunk) `Allowed / League - 1`, while `delta_fp` uses the shrunk effect.
//!
//! # Complexity
//! O(W·R + G·R) where W = `dvp_window`, G = games in the league window and R = lines per game
//! (about 20): one pass over the opponent's recent games plus one over the league window, each
//! line costing a hash lookup for the line player's position.

use chrono::Duration;
use courtside_domain::Position;

use super::{Adjustment, Ctx};
use crate::history::PlayerGame;
use crate::params::Factor;
use crate::stats::{ewma_weights, ratio, shrink};

/// Does a line player at `line` belong to the bucket of a player at `pos`?
fn same_bucket(pos: Position, line: Position) -> bool {
    match pos {
        Position::G | Position::F => line.group() == pos.group(),
        _ => line == pos,
    }
}

fn bucket_label(pos: Position) -> &'static str {
    match pos {
        Position::PG => "point guards",
        Position::SG => "shooting guards",
        Position::SF => "small forwards",
        Position::PF => "power forwards",
        Position::C => "centers",
        Position::G => "guards",
        Position::F => "forwards",
    }
}

pub fn dvp(c: &Ctx) -> Option<Adjustment> {
    if c.base.rate <= 0.0 {
        return None;
    }
    let pos = c.h.player(c.player)?.position?;
    let in_bucket = |pg: &PlayerGame| {
        pg.played
            && c.h
                .player(pg.player)
                .and_then(|p| p.position)
                .is_some_and(|lp| same_bucket(pos, lp))
    };

    // Allowed: recency-weighted over the opponent's recent games.
    let games = c.h.team_games(c.opponent, c.as_of);
    let recent = &games[games.len().saturating_sub(c.params.dvp_window)..];
    let weights = ewma_weights(recent.len(), c.params.dvp_half_life);
    let (mut w_fp, mut w_min, mut n_opp_games) = (0.0, 0.0, 0u32);
    for (i, &g) in recent.iter().rev().enumerate() {
        let (mut fp, mut min, mut any) = (0.0, 0.0, false);
        for pg in c.h.game_lines(g) {
            if pg.team != c.opponent && in_bucket(pg) {
                fp += pg.fp;
                min += pg.minutes;
                any = true;
            }
        }
        if any {
            w_fp += weights[i] * fp;
            w_min += weights[i] * min;
            n_opp_games += 1;
        }
    }
    let allowed = ratio(w_fp, w_min)?;

    // League: unweighted over every final game in the league window.
    let from = c.as_of - Duration::days(c.params.league_window_days);
    let (mut l_fp, mut l_min) = (0.0, 0.0);
    for &g in c.h.games_in(from, c.as_of) {
        for pg in c.h.game_lines(g) {
            if in_bucket(pg) {
                l_fp += pg.fp;
                l_min += pg.minutes;
            }
        }
    }
    let league = ratio(l_fp, l_min).filter(|&l| l > 0.0)?;

    let raw = allowed / league - 1.0;
    let e = shrink(raw, n_opp_games, c.params.k_dvp);
    let delta_fp = e * c.base.rate * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    let more_less = if raw >= 0.0 { "more" } else { "less" };
    Some(Adjustment {
        factor: Factor::Dvp,
        delta_fp,
        n: n_opp_games,
        reason: format!(
            "{:+.1}: team {} allows {:.0}% {} FP/min to {} (last {} games)",
            delta_fp,
            c.opponent.0,
            (raw * 100.0).abs(),
            more_less,
            bucket_label(pos),
            n_opp_games
        ),
    })
}
