//! Uji lapisan FFI lewat API Rust objek `DownloadEngine`, persis seperti yang akan dipanggil
//! Swift (tanpa runtime async milik pemanggil). Binding Swift diverifikasi terpisah oleh
//! `scripts/build-core.sh`.

mod support;

use std::time::{Duration, Instant};

use opendownloader_core::ffi::{
    core_version, DownloadEngine, DownloadSnapshot, DownloadSpec, DownloadState, EngineError,
    EngineSettings, HeaderField,
};
use support::{pattern, ServerConfig, TestServer};

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;

/// Server tes butuh runtime sendiri karena `DownloadEngine` memiliki runtime-nya sendiri
/// dan tes FFI harus berjalan sinkron seperti pemanggil Swift.
struct World {
    _server_rt: tokio::runtime::Runtime,
    server: TestServer,
    dir: tempfile::TempDir,
    engine: std::sync::Arc<DownloadEngine>,
}

fn settings() -> EngineSettings {
    EngineSettings { max_segments: 4, min_segment_size_bytes: 64 * KIB as u64, max_retries: 2 }
}

fn world(cfg: ServerConfig) -> World {
    let server_rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let server = server_rt.block_on(TestServer::start(cfg));
    let dir = tempfile::tempdir().unwrap();
    let engine = DownloadEngine::new(dir.path().join("state.db").to_str().unwrap().to_owned(), settings()).unwrap();
    World { _server_rt: server_rt, server, dir, engine }
}

impl World {
    fn spec(&self, name: &str) -> DownloadSpec {
        DownloadSpec {
            url: self.server.url("/file.bin"),
            dest_path: self.dir.path().join(name).to_str().unwrap().to_owned(),
            headers: Vec::new(),
            expected_sha256: None,
            max_height: None,
            audio_format: None,
        }
    }

    fn wait_state(&self, id: u64, state: DownloadState) -> DownloadSnapshot {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let snap = self.engine.snapshot(id).unwrap();
            if snap.state == state {
                return snap;
            }
            assert!(Instant::now() < deadline, "timeout menunggu {state:?}, terakhir: {snap:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn core_version_matches_the_crate_version() {
    assert_eq!(core_version(), env!("CARGO_PKG_VERSION"));
}

#[test]
fn download_completes_through_the_ffi_object() {
    let body = pattern(400 * KIB);
    let w = world(ServerConfig::new(body.clone()));

    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    let snap = w.wait_state(id, DownloadState::Completed);

    assert_eq!(snap.total_bytes, Some(body.len() as u64));
    assert_eq!(snap.downloaded_bytes, body.len() as u64);
    assert_eq!(snap.error_message, None);
    assert_eq!(snap.dest_path, w.spec("a.bin").dest_path);
    assert_eq!(std::fs::read(w.dir.path().join("a.bin")).unwrap(), body);
    assert_eq!(w.engine.snapshots().len(), 1);
}

#[test]
fn pause_and_resume_work_through_the_ffi_object() {
    let body = pattern(2 * MIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(5);
    let w = world(cfg);

    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while w.engine.snapshot(id).unwrap().downloaded_bytes < 200 * KIB as u64 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    w.engine.pause(id).unwrap();
    w.wait_state(id, DownloadState::Paused);

    w.server.update(|c| c.chunk_delay = Duration::ZERO);
    w.engine.resume(id).unwrap();
    w.wait_state(id, DownloadState::Completed);
    assert_eq!(std::fs::read(w.dir.path().join("a.bin")).unwrap(), body);
}

#[test]
fn cancel_removes_partial_data() {
    let mut cfg = ServerConfig::new(pattern(2 * MIB));
    // 32 potongan per segmen: unduhan penuh butuh minimal 1,6 detik, jadi belum selesai
    // saat dibatalkan.
    cfg.chunk_delay = Duration::from_millis(50);
    let w = world(cfg);
    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while w.engine.snapshot(id).unwrap().downloaded_bytes == 0 {
        assert!(Instant::now() < deadline, "tidak ada data yang diterima");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(w.dir.path().join("a.bin.odpart").exists());
    w.engine.cancel(id).unwrap();
    w.wait_state(id, DownloadState::Cancelled);
    assert!(!w.dir.path().join("a.bin").exists());
    assert!(!w.dir.path().join("a.bin.odpart").exists());
}

#[test]
fn failures_surface_as_a_failed_snapshot_with_a_message() {
    let mut cfg = ServerConfig::new(pattern(10));
    cfg.fail_status = Some(404);
    let w = world(cfg);
    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    let snap = w.wait_state(id, DownloadState::Failed);
    assert!(snap.error_message.unwrap().contains("404"));
}

#[test]
fn headers_are_forwarded_to_the_server() {
    let w = world(ServerConfig::new(pattern(100 * KIB)));
    let mut spec = w.spec("a.bin");
    spec.headers = vec![HeaderField { name: "Cookie".into(), value: "session=abc".into() }];
    let id = w.engine.add_download(spec).unwrap();
    w.wait_state(id, DownloadState::Completed);
    assert!(w.server.requests().iter().all(|r| r.cookie.as_deref() == Some("session=abc")));
}

#[test]
fn checksum_is_enforced_through_the_ffi_object() {
    let w = world(ServerConfig::new(pattern(100 * KIB)));
    let mut spec = w.spec("a.bin");
    spec.expected_sha256 = Some("0".repeat(64));
    let id = w.engine.add_download(spec).unwrap();
    let snap = w.wait_state(id, DownloadState::Failed);
    assert!(snap.error_message.unwrap().to_lowercase().contains("checksum"));
    assert!(!w.dir.path().join("a.bin").exists());
}

#[test]
fn error_variants_are_mapped_for_swift() {
    let w = world(ServerConfig::new(pattern(10 * KIB)));

    let mut relative = w.spec("a.bin");
    relative.dest_path = "relative/out.bin".to_owned();
    assert!(matches!(w.engine.add_download(relative), Err(EngineError::InvalidRequest(_))));

    let mut bad_header = w.spec("a.bin");
    bad_header.headers = vec![HeaderField { name: "Range".into(), value: "bytes=1-".into() }];
    assert!(matches!(w.engine.add_download(bad_header), Err(EngineError::InvalidRequest(_))));

    let mut bad_sha = w.spec("a.bin");
    bad_sha.expected_sha256 = Some("xyz".into());
    assert!(matches!(w.engine.add_download(bad_sha), Err(EngineError::InvalidRequest(_))));

    assert!(matches!(w.engine.snapshot(404), Err(EngineError::UnknownDownload(_))));
    assert!(matches!(w.engine.pause(404), Err(EngineError::UnknownDownload(_))));

    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    w.wait_state(id, DownloadState::Completed);
    assert!(matches!(w.engine.pause(id), Err(EngineError::InvalidState(_))));
}

#[test]
fn unusable_database_path_fails_construction_with_internal_error() {
    let err = DownloadEngine::new("/nonexistent-dir/odl/state.db".to_owned(), settings()).err().unwrap();
    assert!(matches!(err, EngineError::Internal(_)), "dapat: {err:?}");
}

#[test]
fn settings_are_validated() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("s.db").to_str().unwrap().to_owned();
    let zero_segments = EngineSettings { max_segments: 0, ..settings() };
    let too_many = EngineSettings { max_segments: 33, ..settings() };
    for bad in [zero_segments, too_many] {
        let err = DownloadEngine::new(db.clone(), bad).err().unwrap();
        assert!(matches!(err, EngineError::InvalidRequest(_)), "dapat: {err:?}");
    }
}

#[test]
fn dropping_the_engine_while_a_download_runs_does_not_hang_or_panic() {
    let mut cfg = ServerConfig::new(pattern(4 * MIB));
    cfg.chunk_delay = Duration::from_millis(5);
    let w = world(cfg);
    w.engine.add_download(w.spec("a.bin")).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    drop(w.engine);
    assert!(started.elapsed() < Duration::from_secs(5), "drop menggantung: {:?}", started.elapsed());
}

#[test]
fn snapshots_carry_per_segment_progress_for_the_ui() {
    let body = pattern(2 * MIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.chunk_delay = Duration::from_millis(5);
    let w = world(cfg);
    let id = w.engine.add_download(w.spec("a.bin")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while w.engine.snapshot(id).unwrap().downloaded_bytes < 200 * KIB as u64 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    w.engine.pause(id).unwrap();
    let paused = w.wait_state(id, DownloadState::Paused);

    assert_eq!(paused.segments.len(), 4);
    assert_eq!(paused.segments.iter().map(|s| s.length_bytes).sum::<u64>(), body.len() as u64);
    assert_eq!(paused.segments[0].start_byte, 0);
    assert_eq!(paused.segments.iter().map(|s| s.done_bytes).sum::<u64>(), paused.downloaded_bytes);
}

// ---------------------------------------------------------------- IPC untuk native host

mod ipc {
    use super::*;
    use opendownloader_core::ffi::{IpcAddHandler, IpcAddRequest};
    use opendownloader_ipc::client::request;
    use opendownloader_ipc::message::{AddDownload, Request};
    use std::sync::{Arc, Mutex};

    type Seen = (String, Option<String>, Option<String>);

    struct Handler {
        seen: Mutex<Vec<Seen>>,
        fail: Option<String>,
    }

    impl IpcAddHandler for Handler {
        fn add_download(&self, r: IpcAddRequest) -> Result<u64, EngineError> {
            if let Some(m) = &self.fail {
                return Err(EngineError::InvalidRequest(m.clone()));
            }
            self.seen.lock().unwrap().push((r.url, r.cookies, r.filename));
            Ok(42)
        }
    }

    fn engine() -> (Arc<DownloadEngine>, tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let engine = DownloadEngine::new(dir.path().join("s.db").to_str().unwrap().to_owned(), settings()).unwrap();
        let socket = dir.path().join("sock").join("ipc.sock").to_str().unwrap().to_owned();
        (engine, dir, socket)
    }

    fn add(url: &str) -> Request {
        Request::AddDownload(AddDownload {
            url: url.into(),
            filename: Some("a.zip".into()),
            referrer: None,
            cookies: Some("s=1".into()),
            user_agent: None,
            audio_format: None,
            max_height: None,
        })
    }

    #[test]
    fn host_requests_reach_the_foreign_handler_through_the_engine() {
        let (engine, _dir, socket) = engine();
        let handler = Arc::new(Handler { seen: Mutex::new(vec![]), fail: None });
        engine.start_ipc(socket.clone(), handler.clone()).unwrap();

        let reply = request(std::path::Path::new(&socket), &add("https://x.com/a.zip"), Duration::from_secs(3)).unwrap();

        assert!(reply.ok, "{reply:?}");
        assert_eq!(reply.id, Some(42));
        assert_eq!(handler.seen.lock().unwrap().as_slice(), &[("https://x.com/a.zip".into(), Some("s=1".into()), Some("a.zip".into()))]);
        let ping = request(std::path::Path::new(&socket), &Request::Ping, Duration::from_secs(3)).unwrap();
        assert_eq!(ping.app_version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn handler_errors_become_rejections() {
        let (engine, _dir, socket) = engine();
        engine.start_ipc(socket.clone(), Arc::new(Handler { seen: Mutex::new(vec![]), fail: Some("tidak boleh".into()) })).unwrap();
        let reply = request(std::path::Path::new(&socket), &add("https://x.com/a.zip"), Duration::from_secs(3)).unwrap();
        assert!(!reply.ok);
        assert_eq!(reply.error.unwrap().message, "tidak boleh");
    }

    #[test]
    fn stop_and_drop_remove_the_socket_and_allow_restart() {
        let (engine, _dir, socket) = engine();
        let handler = Arc::new(Handler { seen: Mutex::new(vec![]), fail: None });
        engine.start_ipc(socket.clone(), handler.clone()).unwrap();
        assert!(std::path::Path::new(&socket).exists());
        engine.stop_ipc();
        assert!(!std::path::Path::new(&socket).exists());

        engine.start_ipc(socket.clone(), handler).unwrap();
        assert!(request(std::path::Path::new(&socket), &Request::Ping, Duration::from_secs(3)).unwrap().ok);
        drop(engine);
        assert!(!std::path::Path::new(&socket).exists(), "drop harus membersihkan soket");
    }

    #[test]
    fn a_second_engine_cannot_take_over_a_live_socket() {
        let (first, _d1, socket) = engine();
        let handler = Arc::new(Handler { seen: Mutex::new(vec![]), fail: None });
        first.start_ipc(socket.clone(), handler.clone()).unwrap();
        let (second, _d2, _) = engine();
        let err = second.start_ipc(socket, handler).unwrap_err();
        assert!(matches!(err, EngineError::InvalidState(_)), "{err:?}");
    }
}
