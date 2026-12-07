use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::time::Instant;

/// First global pause after a 429 that carries no `Retry-After`.
const COOL_DOWN_BASE: Duration = Duration::from_secs(60);
/// The escalating pause doubles per consecutive 429, up to this.
const COOL_DOWN_CAP: Duration = Duration::from_secs(15 * 60);
/// After this many successful responses in a row, the next 429 starts over at
/// [`COOL_DOWN_BASE`].
const RESET_AFTER_SUCCESSES: u32 = 10;
/// Upper bound on a server-supplied `Retry-After`, so one odd header (a date
/// next year) cannot silence the archiver for good.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);

/// Process-wide request spacer: grants at most one `acquire` per `min_interval`,
/// across every task sharing it through an `Arc`, and can pause every caller
/// at once when ESPN says "slow down" (HTTP 429).
///
/// It is a "virtual clock" rather than a token bucket. The core state is the
/// next instant a request may start; each caller reserves `max(now, next)` and
/// pushes `next` forward by one interval, then sleeps until its slot. Why:
/// - no bursts: a token bucket lets saved-up tokens fire back-to-back, which is
///   exactly the pattern that gets a client banned from an unofficial API;
/// - FIFO-ish fairness: slots are handed out in the order callers take the lock;
/// - O(1) time and constant memory, no background refill task.
///
/// **Global pause.** A 429 is about *us*, not about the one URL that got it:
/// ESPN is rate-limiting this IP. So the pause lives here, in the one object
/// every request already goes through, instead of in a per-request retry
/// loop. [`RateLimiter::note_rate_limited`] moves `paused_until` forward and
/// every `acquire` (current waiters included) holds until it has passed.
///
/// A caller that is cancelled while sleeping still burns its slot. That only
/// ever makes us slower, never faster, which is the safe direction.
#[derive(Debug)]
pub struct RateLimiter {
    min_interval: Duration,
    state: Mutex<State>,
}

#[derive(Debug)]
struct State {
    /// Earliest start for the next reserved slot (the spacing clock).
    next: Instant,
    /// No request may start before this (global 429 pause).
    paused_until: Instant,
    /// Consecutive 429s since the cool-down last reset; drives the doubling.
    strikes: u32,
    /// Successful responses since the last 429.
    successes: u32,
}

impl RateLimiter {
    pub fn new(min_interval: Duration) -> Self {
        let now = Instant::now();
        Self {
            min_interval,
            state: Mutex::new(State {
                next: now,
                paused_until: now,
                strikes: 0,
                successes: 0,
            }),
        }
    }

    /// Wait until this caller may send a request.
    pub async fn acquire(&self) {
        loop {
            // The std guard is dropped at the end of this block, before any `.await`.
            let slot = {
                let mut s = self.lock();
                let slot = s.next.max(s.paused_until).max(Instant::now());
                s.next = slot + self.min_interval;
                slot
            };
            tokio::time::sleep_until(slot).await;
            // A pause may have started while we slept; if so, queue again
            // behind it rather than firing into a 429 storm.
            if self.lock().paused_until <= Instant::now() {
                return;
            }
        }
    }

    /// Record an HTTP 429 and pause every caller. Returns the pause applied.
    ///
    /// The pause is `retry_after` when ESPN sent one (capped at 1 h), else an
    /// escalating cool-down: 60 s, 120 s, 240 s, ... capped at 15 min. It never
    /// shortens a pause that is already longer.
    pub fn note_rate_limited(&self, retry_after: Option<Duration>) -> Duration {
        let mut s = self.lock();
        let pause = match retry_after {
            Some(d) => d.min(MAX_RETRY_AFTER),
            None => escalating(s.strikes),
        };
        s.strikes = s.strikes.saturating_add(1);
        s.successes = 0;
        let until = Instant::now() + pause;
        s.paused_until = s.paused_until.max(until);
        tracing::warn!(
            pause_secs = pause.as_secs(),
            retry_after_secs = retry_after.map(|d| d.as_secs()),
            strikes = s.strikes,
            "ESPN returned 429; pausing all ESPN requests"
        );
        pause
    }

    /// Record a successful response. After a run of them the cool-down
    /// forgets earlier 429s, so one rate limit next week starts at 60 s again.
    pub fn note_success(&self) {
        let mut s = self.lock();
        s.successes = s.successes.saturating_add(1);
        if s.strikes > 0 && s.successes >= RESET_AFTER_SUCCESSES {
            s.strikes = 0;
            tracing::info!("ESPN responding normally again; 429 cool-down reset");
        }
    }

    /// How much longer the global pause lasts (zero when not paused).
    pub fn paused_for(&self) -> Duration {
        self.lock()
            .paused_until
            .saturating_duration_since(Instant::now())
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Nothing in the critical sections can panic, but if a poisoned lock
        // ever shows up the stored instants are still valid, so keep going.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `COOL_DOWN_BASE * 2^strikes`, capped at `COOL_DOWN_CAP`.
fn escalating(strikes: u32) -> Duration {
    2u32.checked_pow(strikes)
        .and_then(|factor| COOL_DOWN_BASE.checked_mul(factor))
        .map_or(COOL_DOWN_CAP, |d| d.min(COOL_DOWN_CAP))
}
