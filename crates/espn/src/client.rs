use crate::{Endpoint, RateLimiter};
use bytes::Bytes;
use chrono::{DateTime, Utc};
use rand::RngExt;
use reqwest::StatusCode;
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// Identifies us honestly without leaking personal contact details.
const USER_AGENT: &str = "courtside/0.1 (personal project)";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);
const DEFAULT_BASE_DELAY: Duration = Duration::from_secs(2);
/// Retries after the first attempt, so 5 attempts in total.
const MAX_RETRIES: u32 = 4;

/// One successful ESPN response, kept raw so it can be archived and re-parsed
/// later without hitting ESPN again.
#[derive(Debug, Clone)]
pub struct Fetched {
    pub endpoint: Endpoint,
    pub body: Bytes,
    /// Lowercase hex SHA-256 of `body`; content address for dedupe.
    pub sha256: String,
    /// When the successful response arrived (UTC).
    pub fetched_at: DateTime<Utc>,
    pub status: u16,
}

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    /// Transport failure that retrying is unlikely to fix (bad URL, TLS,
    /// decode, ...). Connect failures and timeouts are not reported here: they
    /// are retried and end as [`FetchError::RetriesExhausted`].
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    /// A non-retryable status, e.g. 404: the request itself is wrong.
    #[error("unexpected status {0}")]
    Status(u16),
    /// Kept getting 5xx, timeouts or refused connections. `last_status` is
    /// `None` if the last try got no HTTP response at all.
    #[error("gave up after retries (last status: {last_status:?})")]
    RetriesExhausted { last_status: Option<u16> },
    /// ESPN answered 429. Not retried here: the shared [`RateLimiter`] is now
    /// paused for `pause`, so every caller's next request waits it out.
    /// `retry_after` is what ESPN asked for, if it said.
    #[error("rate limited by ESPN; all requests paused for {}s", pause.as_secs())]
    RateLimited {
        retry_after: Option<Duration>,
        pause: Duration,
    },
}

impl FetchError {
    /// True when the failure says ESPN (or the network) is down right now,
    /// not that this request is wrong: the same request may succeed later.
    /// A 429 is excluded; it has its own pause-and-retry path.
    pub fn is_transient(&self) -> bool {
        matches!(self, FetchError::RetriesExhausted { .. })
    }
}

/// Polite ESPN HTTP client: every attempt, retries included, waits on the
/// shared [`RateLimiter`], and transient failures back off exponentially.
#[derive(Debug, Clone)]
pub struct EspnClient {
    http: reqwest::Client,
    site_base: Url,
    limiter: Arc<RateLimiter>,
    base_delay: Duration,
}

/// Result of a single attempt that did not end the fetch with an error.
enum Attempt {
    Success {
        status: u16,
        body: Bytes,
    },
    /// Worth retrying; carries the status, or `None` for a timeout.
    Transient(Option<u16>),
    /// HTTP 429, with the parsed `Retry-After` if ESPN sent one.
    RateLimited(Option<Duration>),
}

impl EspnClient {
    pub fn new(site_base: Url, limiter: Arc<RateLimiter>) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("static reqwest client config is valid");
        Self {
            http,
            site_base,
            limiter,
            base_delay: DEFAULT_BASE_DELAY,
        }
    }

    /// Override the first backoff delay (default 2 s); exists so tests don't
    /// sleep for real.
    pub fn with_base_delay(mut self, base: Duration) -> Self {
        self.base_delay = base;
        self
    }

    /// Fetch `ep`, retrying 5xx, timeouts and connect failures up to 4 times with backoff
    /// `base * 2^n` (±20 % jitter so restarts don't line up). Other 4xx fail fast.
    ///
    /// A 429 is different: it means "this client is too fast", not "this
    /// request failed". It pauses the shared [`RateLimiter`] (honouring
    /// `Retry-After`) and returns [`FetchError::RateLimited`] at once, so the
    /// caller decides whether to retry; its next request waits out the pause.
    pub async fn fetch(&self, ep: &Endpoint) -> Result<Fetched, FetchError> {
        let url = ep.url(&self.site_base);
        let mut retry = 0;
        loop {
            self.limiter.acquire().await;
            let last_status = match self.attempt(url.clone()).await? {
                Attempt::Success { status, body } => {
                    self.limiter.note_success();
                    return Ok(Fetched {
                        endpoint: ep.clone(),
                        sha256: hex::encode(Sha256::digest(&body)),
                        body,
                        fetched_at: Utc::now(),
                        status,
                    });
                }
                Attempt::Transient(status) => status,
                Attempt::RateLimited(retry_after) => {
                    let pause = self.limiter.note_rate_limited(retry_after);
                    return Err(FetchError::RateLimited { retry_after, pause });
                }
            };
            if retry == MAX_RETRIES {
                return Err(FetchError::RetriesExhausted { last_status });
            }
            let delay = backoff(self.base_delay, retry);
            tracing::warn!(
                endpoint = ep.name(),
                attempt = retry + 1,
                status = ?last_status,
                delay_ms = delay.as_millis() as u64,
                "transient ESPN failure, retrying"
            );
            tokio::time::sleep(delay).await;
            retry += 1;
        }
    }

    async fn attempt(&self, url: Url) -> Result<Attempt, FetchError> {
        let resp = match self.http.get(url).send().await {
            Ok(resp) => resp,
            // No network (laptop just woke, DNS down, proxy restarting) looks
            // like a connect error; it is as transient as a 503.
            Err(e) if e.is_timeout() || e.is_connect() => return Ok(Attempt::Transient(None)),
            Err(e) => return Err(FetchError::Http(e)),
        };
        let status = resp.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = resp
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| parse_retry_after(v, Utc::now()));
            return Ok(Attempt::RateLimited(retry_after));
        }
        if status.is_server_error() {
            return Ok(Attempt::Transient(Some(status.as_u16())));
        }
        if !status.is_success() {
            return Err(FetchError::Status(status.as_u16()));
        }
        // The 20 s timeout also covers reading the body; treat that like any timeout.
        match resp.bytes().await {
            Ok(body) => Ok(Attempt::Success {
                status: status.as_u16(),
                body,
            }),
            Err(e) if e.is_timeout() => Ok(Attempt::Transient(None)),
            Err(e) => Err(FetchError::Http(e)),
        }
    }
}

/// Parse an HTTP `Retry-After` value (RFC 9110 §10.2.3): either whole seconds
/// (`"120"`) or an HTTP-date (`"Wed, 21 Oct 2026 07:28:00 GMT"`), which is
/// turned into a delay from `now` (a past date means zero). `None` when it is
/// neither, and the caller falls back to its own cool-down.
pub fn parse_retry_after(value: &str, now: DateTime<Utc>) -> Option<Duration> {
    let value = value.trim();
    if let Ok(secs) = value.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    // IMF-fixdate, the form servers send today, is valid RFC 2822.
    let at = DateTime::parse_from_rfc2822(value).ok()?;
    Some((at.to_utc() - now).to_std().unwrap_or(Duration::ZERO))
}

/// `base * 2^retry`, scaled by a uniform factor in [0.8, 1.2].
fn backoff(base: Duration, retry: u32) -> Duration {
    let jitter = rand::rng().random_range(0.8..=1.2);
    (base * 2u32.pow(retry)).mul_f64(jitter)
}
