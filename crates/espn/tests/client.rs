use courtside_espn::{Endpoint, EspnClient, FetchError, RateLimiter, parse_retry_after};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use url::Url;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// Client pointed at the mock server with near-zero spacing and backoff so
/// retry tests run in milliseconds instead of half a minute.
fn test_client(server: &MockServer) -> EspnClient {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    let limiter = Arc::new(RateLimiter::new(Duration::ZERO));
    EspnClient::new(base, limiter).with_base_delay(Duration::from_millis(1))
}

async fn request_count(server: &MockServer) -> usize {
    server.received_requests().await.unwrap().len()
}

#[tokio::test(start_paused = true)]
async fn rate_limiter_spaces_requests() {
    let limiter = RateLimiter::new(Duration::from_secs(1));
    let start = Instant::now();
    for _ in 0..3 {
        limiter.acquire().await;
    }
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_secs(2), "elapsed {elapsed:?}");
    assert!(elapsed < Duration::from_millis(2100), "elapsed {elapsed:?}");
}

#[tokio::test]
async fn fetch_retries_then_succeeds() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/injuries"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/injuries"))
        .and(header("user-agent", "courtside/0.1 (personal project)"))
        .respond_with(ResponseTemplate::new(200).set_body_string(r#"{"ok":true}"#))
        .mount(&server)
        .await;

    let fetched = test_client(&server)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap();

    assert_eq!(fetched.endpoint, Endpoint::Injuries);
    assert_eq!(&fetched.body[..], br#"{"ok":true}"#);
    assert_eq!(fetched.sha256, hex::encode(Sha256::digest(&fetched.body)));
    assert_eq!(fetched.status, 200);
    assert_eq!(request_count(&server).await, 3);
}

#[tokio::test]
async fn fetch_404_no_retry() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;

    let err = test_client(&server)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap_err();

    assert!(matches!(err, FetchError::Status(404)), "got {err:?}");
    assert_eq!(request_count(&server).await, 1);
}

#[tokio::test]
async fn fetch_gives_up() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let err = test_client(&server)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap_err();

    assert!(
        matches!(
            err,
            FetchError::RetriesExhausted {
                last_status: Some(500)
            }
        ),
        "got {err:?}"
    );
    assert_eq!(request_count(&server).await, 5);
}

/// Client sharing `limiter` with the test, so the test can see the global pause.
fn client_with(server: &MockServer, limiter: &Arc<RateLimiter>) -> EspnClient {
    let base = Url::parse(&format!("{}/", server.uri())).unwrap();
    EspnClient::new(base, Arc::clone(limiter)).with_base_delay(Duration::from_millis(1))
}

#[tokio::test]
async fn fetch_429_with_retry_after_pauses_every_caller() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "120"))
        .mount(&server)
        .await;
    let limiter = Arc::new(RateLimiter::new(Duration::from_secs(1)));

    let err = client_with(&server, &limiter)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap_err();

    // No retry inside the request: the 429 becomes a global pause instead.
    assert!(
        matches!(
            err,
            FetchError::RateLimited {
                retry_after: Some(d),
                pause,
            } if d == Duration::from_secs(120) && pause == d
        ),
        "got {err:?}"
    );
    assert_eq!(request_count(&server).await, 1);

    // Network work is done; switch to the paused clock and check that every
    // caller of the shared limiter now waits out the 120 s.
    tokio::time::pause();
    let start = Instant::now();
    let waiters: Vec<_> = (0..2)
        .map(|_| {
            let limiter = Arc::clone(&limiter);
            tokio::spawn(async move {
                limiter.acquire().await;
                start.elapsed()
            })
        })
        .collect();
    for w in waiters {
        let waited = w.await.unwrap();
        assert!(waited >= Duration::from_secs(119), "waited {waited:?}");
    }
}

#[tokio::test]
async fn fetch_429_without_retry_after_starts_the_cool_down() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let limiter = Arc::new(RateLimiter::new(Duration::ZERO));

    let err = client_with(&server, &limiter)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap_err();

    assert!(
        matches!(
            err,
            FetchError::RateLimited {
                retry_after: None,
                pause,
            } if pause == Duration::from_secs(60)
        ),
        "got {err:?}"
    );
    assert!(limiter.paused_for() > Duration::from_secs(59));
    // The next 429 escalates (the doubling itself is covered in rate_limit.rs).
    assert_eq!(limiter.note_rate_limited(None), Duration::from_secs(120));
}

#[tokio::test]
async fn fetch_429_with_http_date_retry_after() {
    let server = MockServer::start().await;
    let at = chrono::Utc::now() + chrono::Duration::seconds(120);
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(429).insert_header(
            "retry-after",
            at.format("%a, %d %b %Y %H:%M:%S GMT").to_string(),
        ))
        .mount(&server)
        .await;
    let limiter = Arc::new(RateLimiter::new(Duration::ZERO));

    let err = client_with(&server, &limiter)
        .fetch(&Endpoint::Injuries)
        .await
        .unwrap_err();

    let FetchError::RateLimited {
        retry_after: Some(d),
        ..
    } = err
    else {
        panic!("got {err:?}");
    };
    // Whole-second header precision plus test latency.
    assert!(
        (Duration::from_secs(117)..=Duration::from_secs(120)).contains(&d),
        "{d:?}"
    );
}

#[test]
fn retry_after_parsing() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-07T21:00:00Z")
        .unwrap()
        .to_utc();
    let secs = |s| Some(Duration::from_secs(s));
    assert_eq!(parse_retry_after("120", now), secs(120));
    assert_eq!(parse_retry_after(" 7 ", now), secs(7));
    assert_eq!(parse_retry_after("0", now), secs(0));
    assert_eq!(
        parse_retry_after("Mon, 07 Dec 2026 21:02:30 GMT", now),
        secs(150)
    );
    // A date in the past means "now".
    assert_eq!(
        parse_retry_after("Mon, 07 Dec 2026 20:00:00 GMT", now),
        secs(0)
    );
    assert_eq!(parse_retry_after("soon", now), None);
    assert_eq!(parse_retry_after("-5", now), None);
    assert_eq!(parse_retry_after("", now), None);
}

/// A refused connection (what a laptop with no network, or a restarting
/// proxy, looks like) is transient: retried with backoff like a 5xx, then
/// reported as `RetriesExhausted` with no status, which callers treat as
/// "ESPN unreachable" rather than "this request is wrong".
#[tokio::test]
async fn fetch_retries_connection_refused() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port(); // listener dropped here: nothing listens on `port`
    let base = Url::parse(&format!("http://127.0.0.1:{port}/")).unwrap();
    let client = EspnClient::new(base, Arc::new(RateLimiter::new(Duration::ZERO)))
        .with_base_delay(Duration::from_millis(1));

    let err = client.fetch(&Endpoint::Injuries).await.unwrap_err();

    assert!(
        matches!(err, FetchError::RetriesExhausted { last_status: None }),
        "got {err:?}"
    );
    assert!(err.is_transient());
}

#[test]
fn only_outages_are_transient() {
    assert!(
        FetchError::RetriesExhausted {
            last_status: Some(503)
        }
        .is_transient()
    );
    assert!(!FetchError::Status(404).is_transient());
}
