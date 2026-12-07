//! Lenient ESPN parsers: pure functions from response bytes to domain values.
//!
//! They walk `serde_json::Value` instead of deserialising into typed structs on
//! purpose: ESPN's payloads are large, undocumented and drift, and typed structs
//! would make one odd entry fail the whole response. Here a malformed entry is
//! skipped with a `tracing::warn!` and the rest still parses; only a missing
//! top-level structure is an error.

mod injuries;
mod scoreboard;
mod summary;

pub use injuries::{InjuriesData, parse_injuries};
pub use scoreboard::{ScoreboardData, parse_scoreboard};
pub use summary::{SummaryData, parse_summary};

use chrono::{DateTime, NaiveDateTime, Utc};
use courtside_domain::{Team, TeamId, Venue, VenueId};
use serde_json::Value;

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("missing field: {0}")]
    MissingField(&'static str),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// ESPN encodes ids as strings (`"401937102"`) but occasionally as numbers.
pub(crate) fn id_of(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.as_i64(),
        _ => None,
    }
}

pub(crate) fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

/// ESPN timestamps omit seconds (`2026-12-07T02:00Z`), which strict RFC 3339 rejects.
pub(crate) fn parse_espn_time(s: &str) -> Option<DateTime<Utc>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.with_timezone(&Utc));
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%MZ")
        .ok()
        .map(|n| n.and_utc())
}

pub(crate) fn team_from(v: &Value) -> Option<Team> {
    Some(Team {
        id: TeamId(id_of(v.get("id")?)?),
        abbreviation: str_at(v, "abbreviation")?.to_string(),
        name: str_at(v, "displayName")?.to_string(),
    })
}

pub(crate) fn venue_from(v: &Value) -> Option<Venue> {
    Some(Venue {
        id: VenueId(id_of(v.get("id")?)?),
        name: str_at(v, "fullName")?.to_string(),
        city: v
            .get("address")
            .and_then(|a| str_at(a, "city"))
            .map(str::to_string),
    })
}

/// Push `item` unless one with the same key is already present (keeps first).
pub(crate) fn push_unique<T, K: PartialEq>(items: &mut Vec<T>, item: T, key: impl Fn(&T) -> K) {
    let k = key(&item);
    if !items.iter().any(|i| key(i) == k) {
        items.push(item);
    }
}
