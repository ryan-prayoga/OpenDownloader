mod support;

use std::time::{Duration, Instant};

use opendownloader_core::error::Error;
use opendownloader_core::http::{build_client, RequestHeaders};
use opendownloader_core::probe::probe;
use support::{pattern, ServerConfig, TestServer};

async fn probe_url(server: &TestServer, headers: &[(String, String)]) -> Result<opendownloader_core::probe::ProbeInfo, Error> {
    let client = build_client().unwrap();
    probe(&client, &server.url("/file.bin"), &RequestHeaders::new(headers).unwrap()).await
}

#[tokio::test]
async fn range_capable_server_reports_total_validator_and_ranges() {
    let server = TestServer::start(ServerConfig::new(pattern(5000))).await;
    let info = probe_url(&server, &[]).await.unwrap();
    assert_eq!(info.total, Some(5000));
    assert!(info.accepts_ranges);
    assert_eq!(info.validator.as_deref(), Some("\"v1\""));
    assert_eq!(info.final_url, server.url("/file.bin"));
}

#[tokio::test]
async fn probe_asks_for_one_byte_without_compression_and_forwards_custom_headers() {
    let server = TestServer::start(ServerConfig::new(pattern(100))).await;
    probe_url(&server, &[("Cookie".into(), "session=abc".into())]).await.unwrap();
    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].method, "GET");
    assert_eq!(reqs[0].range.as_deref(), Some("bytes=0-0"));
    assert_eq!(reqs[0].accept_encoding.as_deref(), Some("identity"));
    assert_eq!(reqs[0].cookie.as_deref(), Some("session=abc"));
}

#[tokio::test]
async fn server_without_range_support_reports_content_length_and_no_ranges() {
    let mut cfg = ServerConfig::new(pattern(777));
    cfg.support_ranges = false;
    let server = TestServer::start(cfg).await;
    let info = probe_url(&server, &[]).await.unwrap();
    assert_eq!(info.total, Some(777));
    assert!(!info.accepts_ranges);
}

#[tokio::test]
async fn unknown_length_without_ranges_has_no_total() {
    let mut cfg = ServerConfig::new(pattern(300));
    cfg.support_ranges = false;
    cfg.omit_content_length = true;
    let server = TestServer::start(cfg).await;
    let info = probe_url(&server, &[]).await.unwrap();
    assert_eq!(info.total, None);
    assert!(!info.accepts_ranges);
}

#[tokio::test]
async fn empty_file_is_zero_total_via_416() {
    let server = TestServer::start(ServerConfig::new(Vec::new())).await;
    let info = probe_url(&server, &[]).await.unwrap();
    assert_eq!(info.total, Some(0));
    assert!(info.accepts_ranges);
}

#[tokio::test]
async fn last_modified_is_the_validator_when_there_is_no_etag() {
    let mut cfg = ServerConfig::new(pattern(100));
    cfg.etag = None;
    cfg.last_modified = Some("Wed, 21 Oct 2026 07:28:00 GMT".to_owned());
    let server = TestServer::start(cfg).await;
    let info = probe_url(&server, &[]).await.unwrap();
    assert_eq!(info.validator.as_deref(), Some("Wed, 21 Oct 2026 07:28:00 GMT"));
}

#[tokio::test]
async fn weak_etag_is_not_a_validator() {
    let mut cfg = ServerConfig::new(pattern(100));
    cfg.etag = Some("W/\"weak\"".to_owned());
    let server = TestServer::start(cfg).await;
    assert_eq!(probe_url(&server, &[]).await.unwrap().validator, None);
}

#[tokio::test]
async fn http_error_status_is_reported() {
    let mut cfg = ServerConfig::new(pattern(10));
    cfg.fail_status = Some(404);
    let server = TestServer::start(cfg).await;
    let err = probe_url(&server, &[]).await.unwrap_err();
    assert!(matches!(err, Error::HttpStatus(404)), "dapat: {err:?}");
}

#[tokio::test]
async fn probe_does_not_wait_for_the_body() {
    // Tanpa dukungan Range server membalas 200 dengan body 10 MiB yang dikirim lambat
    // (sekitar 12 detik); probe cukup membaca header.
    let mut cfg = ServerConfig::new(pattern(10 * 1024 * 1024));
    cfg.support_ranges = false;
    cfg.chunk_delay = Duration::from_millis(20);
    let server = TestServer::start(cfg).await;
    let started = Instant::now();
    let info = probe_url(&server, &[]).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2), "probe menunggu body: {:?}", started.elapsed());
    assert_eq!(info.total, Some(10 * 1024 * 1024));
}

#[tokio::test]
async fn connection_failure_is_a_network_error_without_the_url() {
    let client = build_client().unwrap();
    let err = probe(&client, "http://127.0.0.1:1/secret-token-xyz", &RequestHeaders::default())
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Network(_)), "dapat: {err:?}");
    assert!(!err.to_string().contains("secret-token-xyz"), "pesan membocorkan URL: {err}");
}
