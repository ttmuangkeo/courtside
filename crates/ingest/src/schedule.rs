//! Which ESPN endpoints are due right now.
//!
//! [`due_polls`] is a pure function of its inputs (clock, stored games, what
//! we have already polled), with no I/O. That keeps every polling rule
//! testable with fixed timestamps; the runner only has to feed it state.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use courtside_domain::{Game, GameId, nba_game_date};
use courtside_espn::Endpoint;

const SCOREBOARD_EVERY: Duration = Duration::minutes(15);
const INJURIES_LIVE_EVERY: Duration = Duration::minutes(5);
const INJURIES_IDLE_EVERY: Duration = Duration::minutes(60);
const SUMMARY_EVERY: Duration = Duration::seconds(60);
/// Start watching a game this long before tip (lineups appear around then).
const SUMMARY_LEAD: Duration = Duration::minutes(90);
/// Stop watching a game this long after tip; even long overtime games finish.
const SUMMARY_TAIL: Duration = Duration::hours(6);

/// Endpoints to poll at `now`.
///
/// * `games`: stored games for today and yesterday (ET).
/// * `needs_final_box`: final games whose final box score is not captured yet.
/// * `last`: when each endpoint was last attempted. A missing entry means it
///   was never polled, so it is due.
///
/// Output order is stable: scoreboards, injuries, then summaries in `games` order.
pub fn due_polls(
    now: DateTime<Utc>,
    games: &[Game],
    needs_final_box: &HashSet<GameId>,
    last: &HashMap<Endpoint, DateTime<Utc>>,
) -> Vec<Endpoint> {
    let is_due = |ep: &Endpoint, every: Duration| match last.get(ep) {
        Some(at) => now - *at >= every,
        None => true,
    };
    let today = nba_game_date(now);
    let yesterday = today - Duration::days(1);
    let unsettled = |g: &&Game| !g.status.is_final() && !g.status.is_dead();

    let mut polls = Vec::new();

    let today_sb = Endpoint::Scoreboard { date: today };
    if is_due(&today_sb, SCOREBOARD_EVERY) {
        polls.push(today_sb);
    }
    // A late game keeps going after midnight ET; keep refreshing its day's
    // scoreboard until every game from that day has settled. A never-polled
    // yesterday is also due: on a cold start just after midnight ET the DB
    // may not know yesterday's late games yet, so discover them once.
    let yesterday_open = games
        .iter()
        .filter(|g| nba_game_date(g.tip_at) == yesterday)
        .any(|g| unsettled(&g));
    let yesterday_sb = Endpoint::Scoreboard { date: yesterday };
    if (yesterday_open || !last.contains_key(&yesterday_sb))
        && is_due(&yesterday_sb, SCOREBOARD_EVERY)
    {
        polls.push(yesterday_sb);
    }

    let any_live = games.iter().any(|g| unsettled(&g));
    let injuries_every = if any_live {
        INJURIES_LIVE_EVERY
    } else {
        INJURIES_IDLE_EVERY
    };
    if is_due(&Endpoint::Injuries, injuries_every) {
        polls.push(Endpoint::Injuries);
    }

    for g in games {
        if g.status.is_dead() {
            continue;
        }
        let wanted = if g.status.is_final() {
            // Outside the window on purpose: the final box score is owed
            // however late we notice the game ended.
            needs_final_box.contains(&g.id)
        } else {
            now >= g.tip_at - SUMMARY_LEAD && now < g.tip_at + SUMMARY_TAIL
        };
        let ep = Endpoint::Summary { game: g.id };
        if wanted && is_due(&ep, SUMMARY_EVERY) {
            polls.push(ep);
        }
    }
    polls
}
