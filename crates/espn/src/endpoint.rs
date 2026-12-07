use chrono::NaiveDate;
use courtside_domain::GameId;
use serde_json::{Value, json};
use url::Url;

/// Base URL of ESPN's public site API for the NBA (trailing slash matters for `Url::join`).
pub const DEFAULT_SITE_BASE: &str = "https://site.api.espn.com/apis/site/v2/sports/basketball/nba/";

/// One fetchable ESPN resource. `name` + `params` form a stable, storable
/// identity (used to key raw responses and to replay them later).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Endpoint {
    Scoreboard { date: NaiveDate },
    Injuries,
    Summary { game: GameId },
}

impl Endpoint {
    pub fn name(&self) -> &'static str {
        match self {
            Endpoint::Scoreboard { .. } => "scoreboard",
            Endpoint::Injuries => "injuries",
            Endpoint::Summary { .. } => "summary",
        }
    }

    pub fn params(&self) -> Value {
        match self {
            Endpoint::Scoreboard { date } => json!({ "date": date.format("%Y-%m-%d").to_string() }),
            Endpoint::Injuries => json!({}),
            Endpoint::Summary { game } => json!({ "event": game.0 }),
        }
    }

    /// Inverse of [`Endpoint::name`] + [`Endpoint::params`]; `None` if either is unrecognised.
    pub fn from_parts(name: &str, params: &Value) -> Option<Endpoint> {
        match name {
            "scoreboard" => {
                let date = params.get("date")?.as_str()?;
                let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
                Some(Endpoint::Scoreboard { date })
            }
            "injuries" => Some(Endpoint::Injuries),
            "summary" => {
                let id = params.get("event")?.as_i64()?;
                Some(Endpoint::Summary { game: GameId(id) })
            }
            _ => None,
        }
    }

    /// Full request URL under `site_base` (which must end in `/`).
    pub fn url(&self, site_base: &Url) -> Url {
        let (path, query) = match self {
            Endpoint::Scoreboard { date } => (
                "scoreboard",
                Some(("dates", date.format("%Y%m%d").to_string())),
            ),
            Endpoint::Injuries => ("injuries", None),
            Endpoint::Summary { game } => ("summary", Some(("event", game.0.to_string()))),
        };
        let mut url = site_base
            .join(path)
            .expect("static endpoint path joins onto any base URL");
        if let Some((k, v)) = query {
            url.query_pairs_mut().append_pair(k, &v);
        }
        url
    }
}
