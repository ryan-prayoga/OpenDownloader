//! Benchmark skala throughput (`cargo test --test throughput -- --ignored --nocapture`).
//!
//! Server loopback membatasi laju PER KONEKSI (16 KiB per 4 ms, sekitar 4 MB/s), seperti
//! server nyata yang membatasi tiap koneksi. Dengan N segmen, waktu unduh seharusnya turun
//! mendekati 1/N. Ini mengukur perilaku engine, bukan kecepatan jaringan sungguhan, dan
//! bergantung pada timer sehingga diberi `#[ignore]` agar tidak membuat suite utama flaky.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use opendownloader_core::engine::{DownloadRequest, Engine, EngineConfig, Outcome, Progress};
use opendownloader_core::storage::Store;
use support::{pattern, ServerConfig, TestServer};
use tokio_util::sync::CancellationToken;

const MIB: usize = 1024 * 1024;

async fn timed_download(segments: u32) -> (Duration, f64) {
    let body = pattern(4 * MIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_size = 16 * 1024;
    cfg.chunk_delay = Duration::from_millis(4);
    let server = TestServer::start(cfg).await;

    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(&dir.path().join("s.db")).unwrap());
    let engine = Engine::new(
        EngineConfig {
            max_segments: segments,
            min_segment_size: 64 * 1024,
            ..EngineConfig::default()
        },
        store,
    )
    .unwrap();

    let started = Instant::now();
    let outcome = engine
        .download(
            DownloadRequest {
                url: server.url("/file.bin"),
                dest: dir.path().join("out.bin"),
                headers: Vec::new(),
                expected_sha256: None, max_height: None,
                audio: None,
            },
            Arc::new(Progress::default()),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let elapsed = started.elapsed();
    assert_eq!(outcome, Outcome::Completed { bytes: body.len() as u64 });
    assert!(std::fs::read(dir.path().join("out.bin")).unwrap() == body);
    (elapsed, body.len() as f64 / elapsed.as_secs_f64() / MIB as f64)
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark berbasis timer"]
async fn more_segments_scale_throughput_when_each_connection_is_throttled() {
    let (t1, mbps1) = timed_download(1).await;
    let (t4, mbps4) = timed_download(4).await;
    let (t8, mbps8) = timed_download(8).await;
    println!("1 segmen : {t1:>8.2?}  {mbps1:6.2} MiB/s");
    println!("4 segmen : {t4:>8.2?}  {mbps4:6.2} MiB/s  ({:.2}x)", mbps4 / mbps1);
    println!("8 segmen : {t8:>8.2?}  {mbps8:6.2} MiB/s  ({:.2}x)", mbps8 / mbps1);
    assert!(mbps4 / mbps1 > 2.5, "4 segmen harus jauh lebih cepat dari 1: {:.2}x", mbps4 / mbps1);
    assert!(mbps8 / mbps1 > 4.0, "8 segmen harus jauh lebih cepat dari 1: {:.2}x", mbps8 / mbps1);
}
