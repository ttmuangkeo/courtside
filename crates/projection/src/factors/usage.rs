//! With/without usage: how a player's fantasy rate moves when an OUT teammate sits.

use courtside_domain::{GameId, PlayerId};

use super::{Adjustment, Ctx};
use crate::history::{History, PlayerGame};
use crate::minutes::recent_minutes;
use crate::params::Factor;
use crate::stats::{ratio, shrink};

/// Usage bump from OUT teammates, priced from the player's own with/without history.
///
/// For each OUT teammate `o` (in `PlayerId` order) that qualifies:
/// - `o != c.player` and `o` is currently on `c.team`;
/// - `o` averaged ≥ `usage_min_teammate_minutes` over the team's last `out_recent_window` games
///   (missing / DNP lines count as 0), so long-term absences already priced into the baseline
///   are skipped.
///
/// The window is the team's last `usage_window` games before `as_of`, restricted to games where
/// the player has a played line *for `c.team`* (games for a previous team never count).
///
/// Per teammate the window is further cut to `o`'s current stint: games with `tip_at` at or after
/// the oldest line of the trailing run of `o`'s lines for `c.team` (DNP lines count as being on
/// the team). So games before `o` arrived (last season, before a trade or signing) are neither
/// "with" nor "without" him. An absence before his first box line for the team (no line at all)
/// is unobservable and is not counted.
///
/// Inside the stint a game is "with `o`" when `o` has a played line for `c.team`, otherwise
/// "without". Each side's rate is `Σfp / Σmin` (ratio of sums); `raw = rate_without − rate_with`,
/// and the per-minute effect is `shrink(raw, n_without, k_usage)`. A teammate needs ≥ 1 game on
/// each side. Effects are summed over qualifying teammates and
/// `delta_fp = Σ effect × expected_minutes`; `n` is the summed "without" game count.
///
/// `None` when no teammate qualifies.
pub fn usage(c: &Ctx) -> Option<Adjustment> {
    let h = c.h;
    let p = c.params;
    let team_games = h.team_games(c.team, c.as_of);
    let recent = &team_games[team_games.len().saturating_sub(p.out_recent_window)..];
    let window = &team_games[team_games.len().saturating_sub(p.usage_window)..];
    if recent.is_empty() {
        return None;
    }

    // The player's played lines for this team inside the window (Review Focus 2).
    let mine: Vec<&PlayerGame> = window
        .iter()
        .filter_map(|&g| line(h, g, c.player))
        .filter(|pg| pg.played && pg.team == c.team)
        .collect();

    let mut outs: Vec<PlayerId> = c.outs.iter().copied().collect();
    outs.sort_unstable();

    let me = name(h, c.player);
    let mut total_effect = 0.0;
    let (mut abs_effect, mut abs_raw) = (0.0, 0.0);
    let mut total_n = 0u32;
    let mut parts = Vec::new();
    for o in outs {
        if o == c.player || h.current_team(o, c.as_of) != Some(c.team) {
            continue;
        }
        if recent_minutes(h, c.team, o, recent) < p.usage_min_teammate_minutes {
            continue;
        }

        // `o`'s current stint on the team starts at the oldest line of the trailing run of his
        // lines for `c.team` (DNP lines count: he was on the roster). Earlier games say nothing
        // about playing without him.
        let Some(stint_start) = h
            .player_log(o, c.as_of)
            .iter()
            .rev()
            .take_while(|pg| pg.team == c.team)
            .last()
            .map(|pg| pg.tip_at)
        else {
            continue;
        };

        let (mut with_fp, mut with_min, mut with_n) = (0.0, 0.0, 0u32);
        let (mut wo_fp, mut wo_min, mut wo_n) = (0.0, 0.0, 0u32);
        for pg in mine.iter().filter(|pg| pg.tip_at >= stint_start) {
            if played_for(h, pg.game, o, c).is_some() {
                with_fp += pg.fp;
                with_min += pg.minutes;
                with_n += 1;
            } else {
                wo_fp += pg.fp;
                wo_min += pg.minutes;
                wo_n += 1;
            }
        }
        if with_n == 0 || wo_n == 0 {
            continue;
        }
        let (Some(rate_with), Some(rate_without)) =
            (ratio(with_fp, with_min), ratio(wo_fp, wo_min))
        else {
            continue;
        };
        let raw = rate_without - rate_with;
        let effect = shrink(raw, wo_n, p.k_usage);
        if !effect.is_finite() {
            continue;
        }
        total_effect += effect;
        abs_effect += effect.abs();
        abs_raw += raw.abs();
        total_n += wo_n;
        let o_name = name(h, o);
        parts.push(format!(
            "{o_name} is OUT; in {wo_n} game{} without {o_name}, {me} scored {:.2} {} FP per \
             minute ({rate_without:.2} vs {rate_with:.2})",
            super::plural(wo_n),
            raw.abs(),
            if raw >= 0.0 { "more" } else { "fewer" },
        ));
    }

    if parts.is_empty() {
        return None;
    }
    let delta_fp = total_effect * c.expected_minutes;
    if !delta_fp.is_finite() {
        return None;
    }
    Some(Adjustment {
        factor: Factor::Usage,
        delta_fp,
        n: total_n,
        // Each teammate is shrunk on its own sample, so report the overall share kept.
        kept: if abs_raw > 0.0 {
            abs_effect / abs_raw
        } else {
            0.0
        },
        reason: format!("{delta_fp:+.1}: {}", parts.join(". ")),
    })
}

/// `p`'s line in game `g` (lines are sorted by player id).
pub(super) fn line(h: &History, g: GameId, p: PlayerId) -> Option<&PlayerGame> {
    let lines = h.game_lines(g);
    lines
        .binary_search_by_key(&p, |pg| pg.player)
        .ok()
        .map(|i| &lines[i])
}

/// `o`'s line in `g` when he played for the context team.
fn played_for<'h>(h: &'h History, g: GameId, o: PlayerId, c: &Ctx) -> Option<&'h PlayerGame> {
    line(h, g, o).filter(|pg| pg.played && pg.team == c.team)
}

pub(super) fn name(h: &History, p: PlayerId) -> String {
    h.player(p)
        .map_or_else(|| format!("player {}", p.0), |pl| pl.name.clone())
}
