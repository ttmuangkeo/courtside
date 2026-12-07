use courtside_espn::{Endpoint, EspnClient, FetchError, RateLimiter};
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
