//! Shared by the service binary and `courtside-cli`: configuration and
//! logging setup live here (not in `main.rs`) so both read the same env vars.

use std::net::SocketAddr;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use courtside_espn::DEFAULT_SITE_BASE;
use tracing_subscriber::EnvFilter;
use url::Url;

/// Install the global tracing subscriber: `RUST_LOG` filter (default `info`),
/// JSON lines when `LOG_FORMAT=json`.
pub fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt().with_env_filter(filter);
    if std::env::var("LOG_FORMAT").as_deref() == Ok("json") {
        builder.json().init();
    } else {
        builder.init();
    }
}

#[derive(Clone)]
pub struct Config {
    pub database_url: String,
    pub archive_dir: PathBuf,
    pub bind_addr: SocketAddr,
    pub espn_site_base: Url,
}

/// Manual `Debug` so `{:?}` (or a `tracing` field) can never leak the
/// password embedded in `database_url`.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("archive_dir", &self.archive_dir)
            .field("bind_addr", &self.bind_addr)
            .field("espn_site_base", &self.espn_site_base)
            .finish()
    }
}

impl Config {
    pub fn from_env() -> Result<Config> {
        Config::from_lookup(|k| std::env::var(k).ok())
    }

    /// Pure core of [`Config::from_env`]: takes the lookup as a parameter so
    /// tests need no process-global env mutation.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config> {
        let database_url = get("DATABASE_URL").context("DATABASE_URL is required")?;
        let archive_dir = get("ARCHIVE_DIR")
            .unwrap_or_else(|| "./data/archive".to_string())
            .into();
        let bind_addr = get("BIND_ADDR")
            .unwrap_or_else(|| "127.0.0.1:8080".to_string())
            .parse()
            .context("BIND_ADDR must be host:port")?;
        let base = get("ESPN_SITE_BASE").unwrap_or_else(|| DEFAULT_SITE_BASE.to_string());
        Ok(Config {
            database_url,
            archive_dir,
            bind_addr,
            espn_site_base: normalise_base(&base)?,
        })
    }
}

/// Validate the ESPN base URL. `Endpoint::url` uses `Url::join`, which drops
/// the last path segment of a base lacking a trailing `/` (every job would
/// 404), and panics on cannot-be-a-base URLs (inside a spawned task). Reject
/// the latter and fix the former up front.
fn normalise_base(raw: &str) -> Result<Url> {
    let mut url = Url::parse(raw).with_context(|| format!("ESPN_SITE_BASE is not a URL: {raw}"))?;
    if url.cannot_be_a_base() || !matches!(url.scheme(), "http" | "https") {
        bail!("ESPN_SITE_BASE must be an http(s) URL: {raw}");
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}
