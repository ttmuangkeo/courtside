//! Expected minutes with redistribution for absent players.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use courtside_domain::{GameId, PlayerId, TeamId};

use crate::baseline::{Baseline, baseline};
use crate::history::History;
use crate::params::ModelParams;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MinutesPlan {
    pub expected: HashMap<PlayerId, f64>,
    pub redistributed: f64,
    pub sources: Vec<(PlayerId, f64)>,
}

/// Expected minutes for every available rotation player of `team`, after handing the minutes of
/// absent (`outs`) rotation players to the others.
///
/// # Water-filling
/// Each OUT player with freed minutes `M > 0` is handled separately, in `PlayerId` order. The
/// available players get weights `w_i = baseline_minutes_i * affinity` (affinity is
/// `same_group_affinity` when `i` shares a position group with the OUT player, else 1). Each round
/// splits the remaining `M` proportionally to `w` among uncapped players. If nobody would exceed
/// `max_minutes`, all of `M` is handed out and the source is done. Otherwise every player who
/// would overshoot is filled exactly to the cap, `M` shrinks by what they took, they are marked
/// capped, and the next round redistributes the rest among the remaining players.
///
/// Termination: each round either exhausts `M` or caps at least one more player, so a source takes
/// at most `n` rounds (`O(n^2)` per source). Rounds also stop when no uncapped player remains or
/// the weights sum to zero; the leftover is then not handed out, so `redistributed` can be less
/// than the sum of freed minutes. Players already at or above `max_minutes` are capped from the
/// start and keep their baseline.
pub fn expected_minutes(
    h: &History,
    team: TeamId,
    as_of: DateTime<Utc>,
    outs: &HashSet<PlayerId>,
    params: &ModelParams,
) -> MinutesPlan {
    const EPS: f64 = 1e-12;

    let rotation = h.rotation(
        team,
        as_of,
        params.rotation_window,
        params.rotation_max_age_days,
    );
    // Both lists are in PlayerId order (rotation is sorted), so every sum below is deterministic.
    let avail: Vec<(PlayerId, Baseline)> = rotation
        .iter()
        .filter(|p| !outs.contains(p))
        .filter_map(|&p| baseline(h, p, as_of, params).map(|b| (p, b)))
        .collect();

    let recent = h.team_games(team, as_of);
    let recent = &recent[recent.len().saturating_sub(params.out_recent_window)..];

    let mut share = vec![0.0_f64; avail.len()];
    let mut capped: Vec<bool> = avail
        .iter()
        .map(|(_, b)| b.minutes >= params.max_minutes)
        .collect();
    let mut sources = Vec::new();
    let mut redistributed = 0.0;

    for &out in rotation.iter().filter(|p| outs.contains(p)) {
        let freed = recent_minutes(h, team, out, recent);
        if freed <= 0.0 {
            continue;
        }
        sources.push((out, freed));

        let out_group = h.group(out);
        let weight: Vec<f64> = avail
            .iter()
            .map(|&(p, b)| {
                let same = out_group.is_some() && h.group(p) == out_group;
                b.minutes
                    * if same {
                        params.same_group_affinity
                    } else {
                        1.0
                    }
            })
            .collect();

        let mut remaining = freed;
        while remaining > EPS {
            let total_w: f64 = (0..avail.len())
                .filter(|&i| !capped[i])
                .map(|i| weight[i])
                .sum();
            if total_w <= 0.0 {
                break;
            }
            let room: Vec<f64> = (0..avail.len())
                .map(|i| params.max_minutes - avail[i].1.minutes - share[i])
                .collect();
            let over: Vec<usize> = (0..avail.len())
                .filter(|&i| !capped[i] && remaining * weight[i] / total_w >= room[i])
                .collect();
            if over.is_empty() {
                for i in (0..avail.len()).filter(|&i| !capped[i]) {
                    let s = remaining * weight[i] / total_w;
                    share[i] += s;
                    redistributed += s;
                }
                break;
            }
            for i in over {
                let s = room[i].max(0.0);
                share[i] += s;
                redistributed += s;
                remaining -= s;
                capped[i] = true;
            }
        }
    }

    let expected = avail
        .iter()
        .enumerate()
        .map(|(i, &(p, b))| {
            let m = if capped[i] && b.minutes < params.max_minutes {
                params.max_minutes
            } else {
                b.minutes + share[i]
            };
            (p, m)
        })
        .collect();
    MinutesPlan {
        expected,
        redistributed,
        sources,
    }
}

/// Mean of `p`'s played minutes for `team` over the games in `recent` (a missing line, a DNP or a
/// line for another team counts as 0); `0.0` when `recent` is empty.
///
/// This is the one "recent minutes" rule: minutes redistribution uses it for the minutes an OUT
/// player frees, and the usage factor uses it to skip long-term absences, so both agree on who
/// is a long-term out.
pub(crate) fn recent_minutes(h: &History, team: TeamId, p: PlayerId, recent: &[GameId]) -> f64 {
    if recent.is_empty() {
        return 0.0;
    }
    let total: f64 = recent
        .iter()
        .map(|&g| {
            let lines = h.game_lines(g);
            lines
                .binary_search_by_key(&p, |pg| pg.player)
                .ok()
                .map(|i| &lines[i])
                .filter(|pg| pg.played && pg.team == team)
                .map_or(0.0, |pg| pg.minutes)
        })
        .sum();
    total / recent.len() as f64
}
