use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tokio::time::Instant;

/// Process-wide request spacer: grants at most one `acquire` per `min_interval`,
/// across every task sharing it through an `Arc`.
///
/// It is a "virtual clock" rather than a token bucket. The only state is the
/// next instant a request may start; each caller reserves `max(now, next)` and
/// pushes `next` forward by one interval, then sleeps until its slot. Why:
/// - no bursts: a token bucket lets saved-up tokens fire back-to-back, which is
///   exactly the pattern that gets a client banned from an unofficial API;
/// - FIFO-ish fairness: slots are handed out in the order callers take the lock;
/// - O(1) time and constant memory, no background refill task.
///
/// A caller that is cancelled while sleeping still burns its slot. That only
/// ever makes us slower, never faster, which is the safe direction.
#[derive(Debug)]
pub struct RateLimiter {
    min_interval: Duration,
    next: Mutex<Instant>,
}

impl RateLimiter {
    pub fn new(min_interval: Duration) -> Self {
        Self {
            min_interval,
            next: Mutex::new(Instant::now()),
        }
    }

    /// Wait until this caller may send a request.
    pub async fn acquire(&self) {
        // The std guard is dropped at the end of this block, before any `.await`.
        let slot = {
            // Nothing in the critical section can panic, but if a poisoned lock
            // ever shows up the stored instant is still valid, so keep going.
            let mut next = self.next.lock().unwrap_or_else(PoisonError::into_inner);
            let slot = (*next).max(Instant::now());
            *next = slot + self.min_interval;
            slot
        };
        tokio::time::sleep_until(slot).await;
    }
}
