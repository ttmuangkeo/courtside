//! Global pause / cool-down behaviour of the shared `RateLimiter`.
//! All tests run on tokio's paused clock: no network, no real waiting.

use courtside_espn::RateLimiter;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const SECOND: Duration = Duration::from_secs(1);

#[tokio::test(start_paused = true)]
async fn retry_after_pause_holds_every_caller() {
    let limiter = Arc::new(RateLimiter::new(SECOND));
    let start = Instant::now();
    let pause = limiter.note_rate_limited(Some(Duration::from_secs(120)));
    assert_eq!(pause, Duration::from_secs(120));

    let waiters: Vec<_> = (0..3)
        .map(|_| {
            let limiter = Arc::clone(&limiter);
            tokio::spawn(async move {
                limiter.acquire().await;
                start.elapsed()
            })
        })
        .collect();
    let mut waited = Vec::new();
    for w in waiters {
        waited.push(w.await.unwrap());
    }
    waited.sort();
    // Every caller waits out the pause; the 1 s spacing still applies after it.
    assert!(waited[0] >= Duration::from_secs(120), "{waited:?}");
    assert!(waited[1] >= Duration::from_secs(121), "{waited:?}");
    assert!(waited[2] >= Duration::from_secs(122), "{waited:?}");
    assert!(waited[2] < Duration::from_secs(123), "{waited:?}");
}

#[tokio::test(start_paused = true)]
async fn pause_reaches_a_caller_already_waiting_for_its_slot() {
    let limiter = Arc::new(RateLimiter::new(SECOND));
    let start = Instant::now();
    limiter.acquire().await; // takes the immediate slot; the next one is at +1 s
    let waiter = {
        let limiter = Arc::clone(&limiter);
        tokio::spawn(async move {
            limiter.acquire().await;
            start.elapsed()
        })
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    limiter.note_rate_limited(Some(Duration::from_secs(120)));
    let waited = waiter.await.unwrap();
    assert!(
        waited >= Duration::from_millis(120_500),
        "waited {waited:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn cool_down_escalates_without_retry_after() {
    let limiter = RateLimiter::new(SECOND);
    let pauses: Vec<u64> = (0..7)
        .map(|_| limiter.note_rate_limited(None).as_secs())
        .collect();
    // 60 s doubling, capped at 15 min.
    assert_eq!(pauses, [60, 120, 240, 480, 900, 900, 900]);
    assert!(limiter.paused_for() >= Duration::from_secs(899));
}

#[tokio::test(start_paused = true)]
async fn a_run_of_successes_resets_the_cool_down() {
    let limiter = RateLimiter::new(SECOND);
    assert_eq!(limiter.note_rate_limited(None).as_secs(), 60);
    assert_eq!(limiter.note_rate_limited(None).as_secs(), 120);

    // A 429 in the middle of a success run restarts the count.
    for _ in 0..9 {
        limiter.note_success();
    }
    assert_eq!(limiter.note_rate_limited(None).as_secs(), 240);

    for _ in 0..10 {
        limiter.note_success();
    }
    assert_eq!(limiter.note_rate_limited(None).as_secs(), 60);
}

#[tokio::test(start_paused = true)]
async fn retry_after_is_capped_and_never_shortens_a_longer_pause() {
    let limiter = RateLimiter::new(SECOND);
    let huge = limiter.note_rate_limited(Some(Duration::from_secs(7 * 24 * 3600)));
    assert_eq!(huge, Duration::from_secs(3600));

    let limiter = RateLimiter::new(SECOND);
    limiter.note_rate_limited(Some(Duration::from_secs(300)));
    limiter.note_rate_limited(Some(Duration::from_secs(5)));
    assert!(limiter.paused_for() > Duration::from_secs(299));
}

#[tokio::test(start_paused = true)]
async fn not_paused_by_default() {
    let limiter = RateLimiter::new(SECOND);
    assert_eq!(limiter.paused_for(), Duration::ZERO);
    let start = Instant::now();
    limiter.acquire().await;
    assert!(start.elapsed() < Duration::from_millis(1));
}
