mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendownloader_core::checksum::sha256_file;
use opendownloader_core::engine::{part_path, DownloadRequest, Engine, EngineConfig, Outcome, Progress};
use opendownloader_core::error::Error;
use opendownloader_core::plan::plan_segments;
use opendownloader_core::storage::Store;
use support::{pattern, Cut, Logged, ServerConfig, TestServer};
use tokio_util::sync::CancellationToken;

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<Store>,
    engine: Arc<Engine>,
    server: TestServer,
}

fn test_config() -> EngineConfig {
    EngineConfig {
        max_segments: 4,
        min_segment_size: 64 * KIB as u64,
        max_retries: 3,
        retry_base_delay: Duration::from_millis(10),
        checkpoint_interval: Duration::from_millis(20),
        ..EngineConfig::default()
    }
}

impl Harness {
    async fn new(server_cfg: ServerConfig) -> Harness {
        Self::with_config(server_cfg, test_config()).await
    }

    async fn with_config(server_cfg: ServerConfig, cfg: EngineConfig) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
        let engine = Arc::new(Engine::new(cfg, Arc::clone(&store)).unwrap());
        Harness { dir, store, engine, server: TestServer::start(server_cfg).await }
    }

    fn dest(&self) -> PathBuf {
        self.dir.path().join("out.bin")
    }

    fn request(&self) -> DownloadRequest {
        DownloadRequest {
            url: self.server.url("/file.bin"),
            dest: self.dest(),
            headers: Vec::new(),
            expected_sha256: None, max_height: None,
            audio: None,
        }
    }

    async fn run(&self, request: DownloadRequest) -> (Result<Outcome, Error>, Arc<Progress>) {
        let progress = Arc::new(Progress::default());
        let result = self
            .engine
            .download(request, Arc::clone(&progress), CancellationToken::new())
            .await;
        (result, progress)
    }

    fn resumable(&self) -> Option<opendownloader_core::storage::DownloadRecord> {
        let req = self.request();
        self.store.find_resumable(&req.url, req.dest.to_str().unwrap()).unwrap()
    }
}

fn same_bytes(path: &std::path::Path, expected: &[u8]) -> bool {
    std::fs::read(path).map(|got| got == expected).unwrap_or(false)
}

/// Request ber-Range yang bukan probe (`bytes=0-0`).
fn segment_requests(server: &TestServer) -> Vec<Logged> {
    server
        .requests()
        .into_iter()
        .filter(|r| r.method == "GET" && r.range.as_deref().is_some_and(|v| v != "bytes=0-0"))
        .collect()
}

async fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while !cond() {
        assert!(Instant::now() < deadline, "timeout menunggu: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

// ---------------------------------------------------------------- unduhan dasar

#[tokio::test]
async fn multi_segment_download_is_byte_for_byte_identical() {
    let body = pattern(MIB + 12_345); // tidak habis dibagi jumlah segmen
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(2);
    let h = Harness::new(cfg).await;

    let (result, progress) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body), "isi berkas tidak sama dengan sumber");
    assert!(!part_path(&h.dest()).exists(), "berkas .odpart harus sudah diganti nama");
    assert!(h.resumable().is_none(), "catatan resume harus dihapus setelah selesai");
    assert_eq!(progress.total(), Some(body.len() as u64));
    assert_eq!(progress.downloaded(), body.len() as u64);

    let segs = segment_requests(&h.server);
    assert_eq!(segs.len(), 4, "harus 4 request segmen: {segs:?}");
    assert!(h.server.max_concurrent() >= 2, "segmen harus diunduh paralel");
    let planned = plan_segments(body.len() as u64, 4, 64 * KIB as u64);
    for p in &planned {
        assert!(
            segs.iter().any(|r| r.range_start() == Some(p.start)),
            "tidak ada request untuk segmen mulai di {}",
            p.start
        );
    }
}

#[tokio::test]
async fn every_request_asks_for_uncompressed_bytes() {
    let h = Harness::new(ServerConfig::new(pattern(300 * KIB))).await;
    h.run(h.request()).await.0.unwrap();
    let reqs = h.server.requests();
    assert!(!reqs.is_empty());
    assert!(reqs.iter().all(|r| r.accept_encoding.as_deref() == Some("identity")), "{reqs:?}");
}

#[tokio::test]
async fn small_file_uses_a_single_segment() {
    let body = pattern(10 * KIB);
    let h = Harness::new(ServerConfig::new(body.clone())).await;
    h.run(h.request()).await.0.unwrap();
    assert!(same_bytes(&h.dest(), &body));
    let segs = segment_requests(&h.server);
    assert_eq!(segs.len(), 1);
    assert_eq!(segs[0].range.as_deref(), Some("bytes=0-10239"));
}

#[tokio::test]
async fn segment_requests_carry_if_range_and_custom_headers() {
    let h = Harness::new(ServerConfig::new(pattern(300 * KIB))).await;
    let mut req = h.request();
    req.headers = vec![("Cookie".into(), "session=abc".into())];
    h.run(req).await.0.unwrap();
    let segs = segment_requests(&h.server);
    assert!(!segs.is_empty());
    assert!(segs.iter().all(|r| r.if_range.as_deref() == Some("\"v1\"")), "{segs:?}");
    assert!(h.server.requests().iter().all(|r| r.cookie.as_deref() == Some("session=abc")));
}

#[tokio::test]
async fn empty_remote_file_creates_an_empty_destination() {
    let h = Harness::new(ServerConfig::new(Vec::new())).await;
    let (result, _) = h.run(h.request()).await;
    assert_eq!(result.unwrap(), Outcome::Completed { bytes: 0 });
    assert_eq!(std::fs::metadata(h.dest()).unwrap().len(), 0);
    assert!(!part_path(&h.dest()).exists());
}

// ---------------------------------------------------------------- server tanpa Range

#[tokio::test]
async fn server_without_ranges_is_downloaded_as_one_plain_stream() {
    let body = pattern(300 * KIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.support_ranges = false;
    let h = Harness::new(cfg).await;

    let (result, progress) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));
    assert_eq!(progress.total(), Some(body.len() as u64));
    let gets: Vec<_> = h.server.requests().into_iter().filter(|r| r.method == "GET").collect();
    assert_eq!(gets.len(), 2, "satu probe + satu unduhan penuh: {gets:?}");
    assert_eq!(gets[1].range, None, "unduhan stream tidak boleh memakai Range");
    assert!(h.resumable().is_none(), "tanpa Range tidak ada catatan resume");
}

#[tokio::test]
async fn unknown_length_stream_downloads_and_reports_no_total() {
    let body = pattern(200 * KIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.support_ranges = false;
    cfg.omit_content_length = true;
    let h = Harness::new(cfg).await;

    let (result, progress) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));
    assert_eq!(progress.total(), None);
    assert_eq!(progress.downloaded(), body.len() as u64);
}

#[tokio::test]
async fn range_ignored_on_a_segment_request_is_an_error_and_never_corrupts() {
    let mut cfg = ServerConfig::new(pattern(MIB));
    cfg.break_ranges_after = Some(1); // probe sukses, request berikutnya dijawab 200 penuh
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request()).await;

    let err = result.unwrap_err();
    assert!(
        matches!(err, Error::RemoteChanged | Error::InvalidResponse(_)),
        "dapat: {err:?}"
    );
    assert!(!h.dest().exists(), "dest tidak boleh dibuat dari data yang salah");
    assert!(!part_path(&h.dest()).exists());
    assert!(h.resumable().is_none());
}

// ---------------------------------------------------------------- tujuan dan kegagalan HTTP

#[tokio::test]
async fn existing_destination_is_refused_before_any_network_request() {
    let h = Harness::new(ServerConfig::new(pattern(100 * KIB))).await;
    std::fs::write(h.dest(), b"keep me").unwrap();

    let (result, _) = h.run(h.request()).await;

    assert!(matches!(result.unwrap_err(), Error::DestinationExists(_)));
    assert_eq!(std::fs::read(h.dest()).unwrap(), b"keep me");
    assert!(h.server.requests().is_empty(), "tidak boleh ada request jaringan");
    assert!(!part_path(&h.dest()).exists());
}

#[tokio::test]
async fn missing_parent_directory_is_a_clear_error() {
    let h = Harness::new(ServerConfig::new(pattern(10 * KIB))).await;
    let mut req = h.request();
    req.dest = h.dir.path().join("no-such-dir").join("out.bin");
    let (result, _) = h.run(req).await;
    assert!(matches!(result.unwrap_err(), Error::InvalidRequest(_) | Error::Io(_)));
}

#[tokio::test]
async fn http_404_fails_without_leaving_files() {
    let mut cfg = ServerConfig::new(pattern(10));
    cfg.fail_status = Some(404);
    let h = Harness::new(cfg).await;
    let (result, _) = h.run(h.request()).await;
    assert!(matches!(result.unwrap_err(), Error::HttpStatus(404)));
    assert!(!h.dest().exists());
    assert!(!part_path(&h.dest()).exists());
}

#[tokio::test]
async fn invalid_custom_headers_are_rejected_before_any_network_request() {
    let h = Harness::new(ServerConfig::new(pattern(10 * KIB))).await;
    let mut req = h.request();
    req.headers = vec![("Range".into(), "bytes=5-".into())];
    let (result, _) = h.run(req).await;
    assert!(matches!(result.unwrap_err(), Error::InvalidRequest(_)));
    assert!(h.server.requests().is_empty());
}

// ---------------------------------------------------------------- retry

#[tokio::test]
async fn connection_cuts_are_retried_from_the_bytes_already_received() {
    let body = pattern(MIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.cut = Some(Cut { after_bytes: 100 * KIB, times: 2 });
    let h = Harness::new(cfg).await;

    let (result, _) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));

    // Segmen yang terputus harus lanjut dari offset di tengah segmen, bukan dari awal.
    let planned: Vec<u64> = plan_segments(body.len() as u64, 4, 64 * KIB as u64).iter().map(|s| s.start).collect();
    let segs = segment_requests(&h.server);
    assert!(segs.len() > planned.len(), "harus ada request ulang: {segs:?}");
    assert!(
        segs.iter().any(|r| r.range_start().is_some_and(|s| !planned.contains(&s))),
        "retry harus melanjutkan dari offset tengah segmen: {segs:?}"
    );
}

#[tokio::test]
async fn gives_up_after_max_retries_without_progress() {
    let mut cfg = ServerConfig::new(pattern(MIB));
    cfg.cut = Some(Cut { after_bytes: 0, times: 1000 });
    let h = Harness::new(cfg).await;

    let started = Instant::now();
    let (result, _) = h.run(h.request()).await;

    let err = result.unwrap_err();
    assert!(matches!(err, Error::Network(_)), "dapat: {err:?}");
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(!h.dest().exists());
}

// ---------------------------------------------------------------- stop dan resume

/// Mulai unduhan lambat di background, tunggu sampai `bytes_before_stop` terunduh, lalu hentikan.
async fn start_and_stop(h: &Harness, bytes_before_stop: u64) -> Outcome {
    let progress = Arc::new(Progress::default());
    let cancel = CancellationToken::new();
    let task = {
        let (engine, req, progress, cancel) = (Arc::clone(&h.engine), h.request(), Arc::clone(&progress), cancel.clone());
        tokio::spawn(async move { engine.download(req, progress, cancel).await })
    };
    wait_until("unduhan mencapai titik henti", || progress.downloaded() >= bytes_before_stop).await;
    cancel.cancel();
    task.await.unwrap().unwrap()
}

fn slow_server(body: Vec<u8>) -> ServerConfig {
    let mut cfg = ServerConfig::new(body);
    cfg.chunk_delay = Duration::from_millis(5);
    cfg
}

#[tokio::test]
async fn stop_keeps_partial_data_and_state_for_resume() {
    let body = pattern(2 * MIB);
    let h = Harness::new(slow_server(body.clone())).await;

    let outcome = start_and_stop(&h, 300 * KIB as u64).await;

    assert_eq!(outcome, Outcome::Stopped);
    assert!(!h.dest().exists(), "dest tidak boleh ada sebelum selesai");
    assert!(part_path(&h.dest()).exists());
    let rec = h.resumable().expect("catatan resume harus ada");
    let done: u64 = rec.segments.iter().map(|s| s.done).sum();
    assert!(done > 0 && done < body.len() as u64, "progres tersimpan: {done}");
}

#[tokio::test]
async fn resume_downloads_only_the_missing_bytes_and_result_is_identical() {
    let body = pattern(2 * MIB);
    let h = Harness::new(slow_server(body.clone())).await;
    assert_eq!(start_and_stop(&h, 300 * KIB as u64).await, Outcome::Stopped);
    let record = h.resumable().unwrap();
    let done_before: u64 = record.segments.iter().map(|s| s.done).sum();

    // Koneksi lama masih bisa menulis ke buffer TCP setelah pembatalan di klien.
    wait_until("koneksi sebelum resume ditutup", || h.server.active_connections() == 0).await;
    h.server.clear_requests();
    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    let (result, progress) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body), "hasil resume harus identik dengan sumber");
    assert!(h.resumable().is_none());
    assert_eq!(progress.downloaded(), body.len() as u64, "progres harus mencakup byte lama");

    // Server hanya boleh mengirim sisanya (+1 byte untuk probe).
    let remaining = body.len() as u64 - done_before;
    assert!(
        h.server.body_bytes_sent() <= remaining + 1,
        "server mengirim {} byte, sisa yang dibutuhkan {remaining}",
        h.server.body_bytes_sent()
    );
    // Setiap segmen yang belum selesai dilanjutkan dari start + done, bukan dari start.
    for seg in record.segments.iter().filter(|s| s.done > 0 && s.done < s.range.len()) {
        let expected = seg.range.start + seg.done;
        assert!(
            segment_requests(&h.server).iter().any(|r| r.range_start() == Some(expected)),
            "segmen {} harus lanjut dari offset {expected}",
            seg.range.index
        );
    }
}

#[tokio::test]
async fn resume_is_refused_when_the_remote_file_changed() {
    let old = pattern(2 * MIB);
    let h = Harness::new(slow_server(old.clone())).await;
    assert_eq!(start_and_stop(&h, 300 * KIB as u64).await, Outcome::Stopped);

    // Isi dan ETag berubah, ukuran sama: resume diam-diam akan menghasilkan berkas campuran.
    let new: Vec<u8> = old.iter().map(|b| b.wrapping_add(1)).collect();
    h.server.clear_requests();
    h.server.update(|c| {
        c.body = Arc::new(new.clone());
        c.etag = Some("\"v2\"".to_owned());
        c.chunk_delay = Duration::ZERO;
    });
    let (result, _) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: new.len() as u64 });
    assert!(same_bytes(&h.dest(), &new), "berkas harus sepenuhnya dari versi baru");
    assert!(h.server.body_bytes_sent() >= new.len() as u64, "harus mengunduh ulang dari awal");
}

#[tokio::test]
async fn resume_is_not_attempted_without_a_validator() {
    let body = pattern(2 * MIB);
    let mut cfg = slow_server(body.clone());
    cfg.etag = None;
    cfg.last_modified = None;
    let h = Harness::new(cfg).await;
    assert_eq!(start_and_stop(&h, 300 * KIB as u64).await, Outcome::Stopped);

    h.server.clear_requests();
    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    let (result, _) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));
    assert!(h.server.body_bytes_sent() >= body.len() as u64, "tanpa validator harus mulai dari nol");
}

#[tokio::test]
async fn resume_is_discarded_when_the_part_file_was_deleted() {
    let body = pattern(2 * MIB);
    let h = Harness::new(slow_server(body.clone())).await;
    assert_eq!(start_and_stop(&h, 300 * KIB as u64).await, Outcome::Stopped);
    std::fs::remove_file(part_path(&h.dest())).unwrap();

    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    let (result, _) = h.run(h.request()).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));
}

#[tokio::test]
async fn discard_removes_part_file_and_resume_record() {
    let h = Harness::new(slow_server(pattern(2 * MIB))).await;
    assert_eq!(start_and_stop(&h, 200 * KIB as u64).await, Outcome::Stopped);

    h.engine.discard(&h.dest()).unwrap();

    assert!(!part_path(&h.dest()).exists());
    assert!(h.resumable().is_none());
    h.engine.discard(&h.dest()).unwrap(); // idempoten
}

// ---------------------------------------------------------------- checksum

#[tokio::test]
async fn matching_sha256_completes_and_is_case_insensitive() {
    let body = pattern(200 * KIB);
    let h = Harness::new(ServerConfig::new(body.clone())).await;
    let reference = h.dir.path().join("reference.bin");
    std::fs::write(&reference, &body).unwrap();
    let digest = sha256_file(&reference).unwrap();

    let mut req = h.request();
    req.expected_sha256 = Some(digest.to_uppercase());
    let (result, _) = h.run(req).await;

    assert_eq!(result.unwrap(), Outcome::Completed { bytes: body.len() as u64 });
    assert!(same_bytes(&h.dest(), &body));
}

#[tokio::test]
async fn mismatching_sha256_fails_and_leaves_nothing_at_the_destination() {
    let h = Harness::new(ServerConfig::new(pattern(200 * KIB))).await;
    let mut req = h.request();
    req.expected_sha256 = Some("0".repeat(64));

    let (result, _) = h.run(req).await;

    match result.unwrap_err() {
        Error::ChecksumMismatch { expected, actual } => {
            assert_eq!(expected, "0".repeat(64));
            assert_eq!(actual.len(), 64);
        }
        other => panic!("harusnya ChecksumMismatch, dapat {other:?}"),
    }
    assert!(!h.dest().exists(), "berkas yang gagal verifikasi tidak boleh sampai ke dest");
    assert!(!part_path(&h.dest()).exists(), "data salah tidak boleh dipakai untuk resume");
    assert!(h.resumable().is_none());
}

#[tokio::test]
async fn malformed_sha256_is_rejected_before_any_network_request() {
    let h = Harness::new(ServerConfig::new(pattern(10 * KIB))).await;
    let mut req = h.request();
    req.expected_sha256 = Some("not-a-digest".into());
    let (result, _) = h.run(req).await;
    assert!(matches!(result.unwrap_err(), Error::InvalidRequest(_)));
    assert!(h.server.requests().is_empty());
}

// ---------------------------------------------------------------- halaman web bukan berkas

const PAGE: &str = "<!DOCTYPE html><html><title>Download App</title></html>";

async fn download_route(content_type: &str, dest_name: &str) -> (Result<Outcome, Error>, Harness, PathBuf) {
    let config = ServerConfig::new(pattern(KIB)).with_route("/get", PAGE, content_type);
    let harness = Harness::new(config).await;
    let dest = harness.dir.path().join(dest_name);
    let request = DownloadRequest { url: harness.server.url("/get"), dest: dest.clone(), ..harness.request() };
    let result = harness.engine.download(request, Arc::new(Progress::default()), CancellationToken::new()).await;
    (result, harness, dest)
}

#[tokio::test]
async fn a_web_page_is_never_saved_as_the_requested_file() {
    for (content_type, name) in [("text/html; charset=utf-8", "app.ipa"), ("TEXT/HTML", "a.zip"), ("application/xhtml+xml", "v.mp4")] {
        let (result, harness, dest) = download_route(content_type, name).await;

        assert!(matches!(result, Err(Error::WebPage)), "{content_type} {name}: {result:?}");
        assert!(!dest.exists() && !part_path(&dest).exists(), "{name}");
        assert!(!harness.dir.path().join(name).exists());
    }
}

#[tokio::test]
async fn pages_are_still_saved_when_a_page_is_what_was_asked_for() {
    for name in ["index.html", "Page.HTM", "report.php", "tanpa-ekstensi"] {
        let (result, _harness, dest) = download_route("text/html", name).await;

        assert!(matches!(result, Ok(Outcome::Completed { .. })), "{name}: {result:?}");
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), PAGE);
    }
}

#[tokio::test]
async fn other_content_types_are_not_treated_as_pages() {
    for content_type in ["application/octet-stream", "text/plain", "application/zip", "text/htmlx"] {
        let (result, _harness, _) = download_route(content_type, "app.ipa").await;

        assert!(matches!(result, Ok(Outcome::Completed { .. })), "{content_type}: {result:?}");
    }
}

/// Tautan sekali pakai: probe mendapat berkas, request berikutnya mendapat halaman.
#[tokio::test]
async fn a_link_that_turns_into_a_page_after_the_probe_fails_without_leaving_a_file() {
    for ranges in [false, true] {
        let mut config = ServerConfig::new(pattern(256 * KIB)).with_route("/file.bin", PAGE, "text/html");
        config.routes_after = 1;
        config.support_ranges = ranges;
        let harness = Harness::new(config).await;

        let result = harness.engine.download(harness.request(), Arc::new(Progress::default()), CancellationToken::new()).await;

        assert!(result.is_err(), "ranges={ranges}: {result:?}");
        assert!(!harness.dest().exists(), "ranges={ranges}");
        if !ranges {
            assert!(matches!(result, Err(Error::WebPage)), "{result:?}");
        }
    }
}

// ---------------------------------------------------------------- bisa dilanjutkan atau tidak

async fn reported_resumability(change: impl FnOnce(&mut ServerConfig)) -> Option<bool> {
    let mut config = ServerConfig::new(pattern(256 * KIB));
    change(&mut config);
    let harness = Harness::new(config).await;
    let progress = Arc::new(Progress::default());
    assert_eq!(progress.resumable(), None, "belum diketahui sebelum probe");
    let result = harness.engine.download(harness.request(), Arc::clone(&progress), CancellationToken::new()).await;
    assert!(matches!(result, Ok(Outcome::Completed { .. })), "{result:?}");
    progress.resumable()
}

#[tokio::test]
async fn resume_needs_ranges_a_known_size_and_a_validator() {
    assert_eq!(reported_resumability(|_| {}).await, Some(true), "Range + ETag");
    assert_eq!(
        reported_resumability(|c| { c.etag = None; c.last_modified = Some("Mon, 01 Jan 2024 00:00:00 GMT".to_owned()); }).await,
        Some(true),
        "Range + Last-Modified"
    );
    // Tanpa validator, lanjut tidak bisa dipastikan berkasnya sama: engine mengulang dari 0.
    assert_eq!(reported_resumability(|c| c.etag = None).await, Some(false), "tanpa validator");
    assert_eq!(reported_resumability(|c| c.support_ranges = false).await, Some(false), "tanpa Range");
}

#[tokio::test]
async fn a_host_that_limits_connections_is_learned_not_failed() {
    // Cukup lambat supaya koneksi saling tumpang tindih; server hanya melayani 3 sekaligus.
    let body = pattern(2 * 1024 * 1024);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_size = 16 * 1024;
    cfg.chunk_delay = Duration::from_millis(4);
    cfg.concurrency_limit = Some(3);
    let engine_cfg = EngineConfig { max_segments: 8, min_segment_size: 128 * KIB as u64, ..test_config() };
    let harness = Harness::with_config(cfg, engine_cfg).await;

    let (result, _) = harness.run(harness.request()).await;

    assert!(matches!(result, Ok(Outcome::Completed { .. })), "hasil: {result:?}");
    assert_eq!(std::fs::read(harness.dest()).unwrap(), body);
    assert!(harness.server.rejected() > 0, "server harus benar-benar menolak sebagian koneksi");
}

#[tokio::test]
async fn a_host_without_a_connection_limit_is_never_throttled_and_starts_with_four_connections() {
    let body = pattern(2 * 1024 * 1024);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(2);
    let engine_cfg = EngineConfig { max_segments: 8, min_segment_size: 128 * KIB as u64, ..test_config() };
    let harness = Harness::with_config(cfg, engine_cfg).await;

    let (result, _) = harness.run(harness.request()).await;

    assert!(matches!(result, Ok(Outcome::Completed { .. })), "hasil: {result:?}");
    assert_eq!(std::fs::read(harness.dest()).unwrap(), body);
    assert_eq!(harness.server.rejected(), 0);
    assert_eq!(harness.server.max_concurrent(), 4, "kontak pertama: slow start, belum 8 sekaligus");
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

#[tokio::test]
async fn what_was_learned_is_saved_and_the_next_download_does_not_hit_the_limit_again() {
    let body = pattern(2 * 1024 * 1024);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(4);
    cfg.concurrency_limit = Some(3);
    let engine_cfg = EngineConfig { max_segments: 8, min_segment_size: 128 * KIB as u64, ..test_config() };
    let harness = Harness::with_config(cfg, engine_cfg).await;

    let (first, _) = harness.run(harness.request()).await;
    assert!(matches!(first, Ok(Outcome::Completed { .. })), "hasil: {first:?}");
    let rejected_after_first = harness.server.rejected();
    assert!(rejected_after_first > 0);

    let key = format!("127.0.0.1:{}", harness.server.addr.port());
    let (limit, ceiling) = harness.store.host_limit(&key, unix_now(), 3600).unwrap().expect("batas tersimpan");
    assert!(limit <= 3 && ceiling >= 4, "batas yang dipelajari ({limit}, {ceiling}) harus mengapit 3");

    let mut request = harness.request();
    request.dest = harness.dir.path().join("second.bin");
    let (second, _) = harness.run(request).await;
    assert!(matches!(second, Ok(Outcome::Completed { .. })), "hasil: {second:?}");
    assert_eq!(harness.server.rejected(), rejected_after_first, "unduhan kedua mulai dari batas yang sudah diketahui");
}

#[tokio::test]
async fn retry_after_from_the_server_is_honoured() {
    let body = pattern(2 * 1024 * 1024);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(4);
    cfg.concurrency_limit = Some(3);
    cfg.retry_after = Some(1);
    let engine_cfg = EngineConfig { max_segments: 8, min_segment_size: 128 * KIB as u64, ..test_config() };
    let harness = Harness::with_config(cfg, engine_cfg).await;

    let started = std::time::Instant::now();
    let (result, _) = harness.run(harness.request()).await;

    assert!(matches!(result, Ok(Outcome::Completed { .. })), "hasil: {result:?}");
    assert!(harness.server.rejected() > 0);
    assert!(started.elapsed() >= Duration::from_millis(950), "menunggu sesuai Retry-After: {:?}", started.elapsed());
}
