mod support;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use opendownloader_core::engine::{part_path, DownloadRequest, Engine, EngineConfig, SavedProgress};
use opendownloader_core::error::Error;
use opendownloader_core::manager::{Manager, TaskId, TaskSnapshot, TaskState};
use opendownloader_core::storage::Store;
use support::{pattern, ServerConfig, TestServer};
use tokio::runtime::Handle;

const KIB: usize = 1024;
const MIB: usize = 1024 * 1024;

struct Harness {
    dir: tempfile::TempDir,
    store: Arc<Store>,
    manager: Manager,
    server: TestServer,
}

impl Harness {
    async fn new(server_cfg: ServerConfig) -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(&dir.path().join("state.db")).unwrap());
        let cfg = EngineConfig {
            max_segments: 4,
            min_segment_size: 64 * KIB as u64,
            max_retries: 2,
            retry_base_delay: Duration::from_millis(10),
            checkpoint_interval: Duration::from_millis(20),
            ..EngineConfig::default()
        };
        let engine = Arc::new(Engine::new(cfg, Arc::clone(&store)).unwrap());
        Harness {
            dir,
            store,
            manager: Manager::new(engine, Handle::current()),
            server: TestServer::start(server_cfg).await,
        }
    }

    fn dest(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn request(&self, name: &str) -> DownloadRequest {
        DownloadRequest {
            url: self.server.url("/file.bin"),
            dest: self.dest(name),
            headers: Vec::new(),
            expected_sha256: None, max_height: None,
            audio: None,
        }
    }

    fn has_resume_record(&self, name: &str) -> bool {
        self.store
            .find_resumable(&self.server.url("/file.bin"), self.dest(name).to_str().unwrap())
            .unwrap()
            .is_some()
    }

    async fn wait_state(&self, id: TaskId, state: TaskState) -> TaskSnapshot {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let snap = self.manager.snapshot(id).unwrap();
            if snap.state == state {
                return snap;
            }
            assert!(Instant::now() < deadline, "timeout menunggu {state:?}, terakhir: {snap:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn wait_downloaded(&self, id: TaskId, bytes: u64) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while self.manager.snapshot(id).unwrap().downloaded_bytes < bytes {
            assert!(Instant::now() < deadline, "timeout menunggu {bytes} byte");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn slow(body: Vec<u8>) -> ServerConfig {
    let mut cfg = ServerConfig::new(body);
    cfg.chunk_delay = Duration::from_millis(5);
    cfg
}

fn same_bytes(path: &std::path::Path, expected: &[u8]) -> bool {
    std::fs::read(path).map(|got| got == expected).unwrap_or(false)
}

#[tokio::test(flavor = "multi_thread")]
async fn add_runs_to_completion_and_reports_final_snapshot() {
    let body = pattern(500 * KIB);
    let h = Harness::new(ServerConfig::new(body.clone())).await;

    let id = h.manager.add(h.request("a.bin")).unwrap();
    let snap = h.wait_state(id, TaskState::Completed).await;

    assert_eq!(snap.id, id);
    assert_eq!(snap.dest, h.dest("a.bin"));
    assert_eq!(snap.total_bytes, Some(body.len() as u64));
    assert_eq!(snap.downloaded_bytes, body.len() as u64);
    assert_eq!(snap.error, None);
    assert!(same_bytes(&h.dest("a.bin"), &body));
}

#[tokio::test(flavor = "multi_thread")]
async fn task_ids_are_unique_and_snapshots_are_ordered() {
    let h = Harness::new(ServerConfig::new(pattern(100 * KIB))).await;
    let a = h.manager.add(h.request("a.bin")).unwrap();
    let b = h.manager.add(h.request("b.bin")).unwrap();
    assert_ne!(a, b);
    h.wait_state(a, TaskState::Completed).await;
    h.wait_state(b, TaskState::Completed).await;
    let ids: Vec<_> = h.manager.snapshots().iter().map(|s| s.id).collect();
    assert_eq!(ids, vec![a.min(b), a.max(b)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn operations_on_unknown_ids_fail_cleanly() {
    let h = Harness::new(ServerConfig::new(pattern(10))).await;
    assert!(matches!(h.manager.snapshot(99), Err(Error::UnknownTask(99))));
    assert!(matches!(h.manager.pause(99), Err(Error::UnknownTask(99))));
    assert!(matches!(h.manager.resume(99), Err(Error::UnknownTask(99))));
    assert!(matches!(h.manager.cancel(99), Err(Error::UnknownTask(99))));
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_then_resume_finishes_with_identical_bytes_and_only_missing_data() {
    let body = pattern(2 * MIB);
    let h = Harness::new(slow(body.clone())).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;

    h.manager.pause(id).unwrap();
    let paused = h.wait_state(id, TaskState::Paused).await;

    assert!(paused.downloaded_bytes > 0 && paused.downloaded_bytes < body.len() as u64);
    assert!(!h.dest("a.bin").exists());
    assert!(part_path(&h.dest("a.bin")).exists());
    assert!(h.has_resume_record("a.bin"));
    let sent_before_resume = h.server.body_bytes_sent();

    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    h.manager.resume(id).unwrap();
    let done = h.wait_state(id, TaskState::Completed).await;

    assert_eq!(done.downloaded_bytes, body.len() as u64);
    assert!(same_bytes(&h.dest("a.bin"), &body));
    let sent_after = h.server.body_bytes_sent() - sent_before_resume;
    assert!(
        sent_after < body.len() as u64 - 100 * KIB as u64,
        "resume mengunduh ulang terlalu banyak: {sent_after} byte"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn pause_is_idempotent_and_resume_while_running_is_rejected() {
    let h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 100 * KIB as u64).await;

    assert!(matches!(h.manager.resume(id), Err(Error::InvalidState(_))));
    h.manager.pause(id).unwrap();
    h.wait_state(id, TaskState::Paused).await;
    h.manager.pause(id).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_while_downloading_removes_everything() {
    let h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;

    h.manager.cancel(id).unwrap();
    h.wait_state(id, TaskState::Cancelled).await;

    assert!(!h.dest("a.bin").exists());
    assert!(!part_path(&h.dest("a.bin")).exists());
    assert!(!h.has_resume_record("a.bin"));
    h.manager.cancel(id).unwrap(); // idempoten
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_while_paused_removes_everything_immediately() {
    let h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;
    h.manager.pause(id).unwrap();
    h.wait_state(id, TaskState::Paused).await;

    h.manager.cancel(id).unwrap();

    assert_eq!(h.manager.snapshot(id).unwrap().state, TaskState::Cancelled);
    assert!(!part_path(&h.dest("a.bin")).exists());
    assert!(!h.has_resume_record("a.bin"));
}

#[tokio::test(flavor = "multi_thread")]
async fn failure_is_reported_and_retry_after_the_server_recovers_succeeds() {
    let body = pattern(300 * KIB);
    let mut cfg = ServerConfig::new(body.clone());
    cfg.fail_status = Some(503);
    let h = Harness::new(cfg).await;

    let id = h.manager.add(h.request("a.bin")).unwrap();
    let failed = h.wait_state(id, TaskState::Failed).await;
    assert!(failed.error.as_deref().is_some_and(|m| m.contains("503")), "{failed:?}");
    assert!(!h.dest("a.bin").exists());

    h.server.update(|c| c.fail_status = None);
    h.manager.resume(id).unwrap();
    let done = h.wait_state(id, TaskState::Completed).await;

    assert_eq!(done.error, None, "error lama harus dibersihkan");
    assert!(same_bytes(&h.dest("a.bin"), &body));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_destination_in_use_by_an_active_task_is_rejected() {
    let h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    let err = h.manager.add(h.request("a.bin")).unwrap_err();
    assert!(matches!(err, Error::InvalidRequest(_)), "dapat: {err:?}");
    h.manager.cancel(id).unwrap();
    h.wait_state(id, TaskState::Cancelled).await;
    // Setelah dibatalkan, dest boleh dipakai lagi.
    h.manager.add(h.request("a.bin")).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn finished_tasks_reject_pause_and_resume() {
    let h = Harness::new(ServerConfig::new(pattern(50 * KIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_state(id, TaskState::Completed).await;
    assert!(matches!(h.manager.pause(id), Err(Error::InvalidState(_))));
    assert!(matches!(h.manager.resume(id), Err(Error::InvalidState(_))));
    assert!(matches!(h.manager.cancel(id), Err(Error::InvalidState(_))));
    assert_eq!(h.manager.snapshot(id).unwrap().state, TaskState::Completed);
}

#[tokio::test(flavor = "multi_thread")]
async fn running_download_reports_nonzero_speed_and_paused_reports_zero() {
    let h = Harness::new(slow(pattern(4 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if h.manager.snapshot(id).unwrap().speed_bytes_per_sec > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "kecepatan tidak pernah > 0");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    h.manager.pause(id).unwrap();
    let paused = h.wait_state(id, TaskState::Paused).await;
    assert_eq!(paused.speed_bytes_per_sec, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn add_validates_headers_and_checksum_synchronously_without_creating_a_task() {
    let h = Harness::new(ServerConfig::new(pattern(10 * KIB))).await;

    let mut reserved_header = h.request("a.bin");
    reserved_header.headers = vec![("Range".into(), "bytes=1-".into())];
    assert!(matches!(h.manager.add(reserved_header), Err(Error::InvalidRequest(_))));

    let mut bad_sha = h.request("a.bin");
    bad_sha.expected_sha256 = Some("not-a-digest".into());
    assert!(matches!(h.manager.add(bad_sha), Err(Error::InvalidRequest(_))));

    assert!(h.manager.snapshots().is_empty(), "permintaan yang ditolak tidak boleh meninggalkan tugas");
    assert!(h.server.requests().is_empty());
    // Dest yang tadi ditolak tetap bebas dipakai.
    h.manager.add(h.request("a.bin")).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn snapshot_exposes_per_segment_progress_that_matches_the_download() {
    let body = pattern(2 * MIB);
    let h = Harness::new(slow(body.clone())).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;

    h.manager.pause(id).unwrap();
    let paused = h.wait_state(id, TaskState::Paused).await;

    assert_eq!(paused.segments.len(), 4);
    assert_eq!(paused.segments[0].start, 0);
    let mut next_start = 0;
    for seg in &paused.segments {
        assert_eq!(seg.start, next_start, "segmen harus berurutan tanpa celah");
        assert!(seg.done <= seg.len, "{seg:?}");
        next_start = seg.start + seg.len;
    }
    assert_eq!(next_start, body.len() as u64, "segmen harus menutup seluruh berkas");
    // Setelah jeda semua buffer sudah ditulis, jadi total per segmen = total terunduh.
    let done: u64 = paused.segments.iter().map(|s| s.done).sum();
    assert_eq!(done, paused.downloaded_bytes);
    assert!(done > 0);

    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    h.manager.resume(id).unwrap();
    let finished = h.wait_state(id, TaskState::Completed).await;
    assert!(finished.segments.iter().all(|s| s.done == s.len), "{:?}", finished.segments);
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_stream_downloads_report_no_segments() {
    let mut cfg = ServerConfig::new(pattern(100 * KIB));
    cfg.support_ranges = false;
    let h = Harness::new(cfg).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    let done = h.wait_state(id, TaskState::Completed).await;
    assert!(done.segments.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn segment_progress_follows_received_bytes_not_only_flushed_buffers() {
    // Tiap segmen hanya 512 KiB, di bawah buffer tulis 1 MiB: progres per segmen yang hanya
    // menghitung byte tertulis akan tetap 0 sampai segmen selesai, dan UI tampak macet.
    let h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;

    let snap = h.manager.snapshot(id).unwrap();
    let segment_sum: u64 = snap.segments.iter().map(|s| s.done).sum();
    assert!(segment_sum > 0, "progres segmen tidak bergerak: {:?}", snap.segments);
    assert!(
        segment_sum + 128 * KIB as u64 >= snap.downloaded_bytes,
        "jumlah segmen {segment_sum} tertinggal jauh dari total {}",
        snap.downloaded_bytes
    );
}

impl Harness {
    /// Manajer baru di atas database yang sama, seperti aplikasi yang dibuka ulang.
    fn reopened(&self) -> Manager {
        let engine = Engine::new(EngineConfig::default(), Arc::clone(&self.store)).unwrap();
        Manager::new(Arc::new(engine), Handle::current())
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restored_download_waits_and_then_continues_from_the_saved_data() {
    let body = pattern(2 * MIB);
    let mut h = Harness::new(slow(body.clone())).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;
    h.manager.pause(id).unwrap();
    let paused = h.wait_state(id, TaskState::Paused).await;
    // Permintaan, bukan byte: server uji masih bisa mengirim satu potongan ke koneksi yang baru ditutup.
    let requests = h.server.requests().len();

    h.manager = h.reopened();
    // Angka yang diingat aplikasi sengaja salah: catatan di database yang berlaku.
    let saved = SavedProgress { total: Some(5), downloaded: 1, resumable: Some(true) };
    let id = h.manager.restore(h.request("a.bin"), saved, None).unwrap();
    let restored = h.manager.snapshot(id).unwrap();
    assert_eq!(restored.state, TaskState::Paused);
    assert_eq!(restored.total_bytes, Some(body.len() as u64));
    assert!(restored.downloaded_bytes > 0 && restored.downloaded_bytes <= paused.downloaded_bytes);
    assert_eq!(restored.resumable, Some(true));
    assert_eq!(restored.segments.len(), paused.segments.len());
    assert_eq!(h.server.requests().len(), requests, "tidak boleh mulai sendiri");
    let sent = h.server.body_bytes_sent();

    h.server.update(|c| c.chunk_delay = Duration::ZERO);
    h.manager.resume(id).unwrap();
    h.wait_state(id, TaskState::Completed).await;
    assert!(same_bytes(&h.dest("a.bin"), &body));
    assert!(h.server.body_bytes_sent() - sent < body.len() as u64 - 100 * KIB as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn restoring_without_usable_data_shows_nothing_received() {
    let h = Harness::new(ServerConfig::new(pattern(64 * KIB))).await;
    let stream = SavedProgress { total: Some(900), downloaded: 500, resumable: Some(false) };
    let id = h.manager.restore(h.request("a.bin"), stream, None).unwrap();
    let snap = h.manager.snapshot(id).unwrap();
    assert_eq!((snap.total_bytes, snap.downloaded_bytes, snap.resumable), (Some(900), 0, Some(false)));

    // HLS dan sejenisnya tidak punya catatan di database, tetapi potongannya tersimpan.
    let pieces = SavedProgress { total: None, downloaded: 500, resumable: Some(true) };
    let id = h.manager.restore(h.request("b.bin"), pieces, Some("boom".to_owned())).unwrap();
    let snap = h.manager.snapshot(id).unwrap();
    assert_eq!((snap.state, snap.downloaded_bytes), (TaskState::Failed, 500));
    assert_eq!(snap.error.as_deref(), Some("boom"));
    h.manager.resume(id).unwrap();
    assert_eq!(h.wait_state(id, TaskState::Completed).await.error, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_a_restored_download_removes_its_saved_data() {
    let mut h = Harness::new(slow(pattern(2 * MIB))).await;
    let id = h.manager.add(h.request("a.bin")).unwrap();
    h.wait_downloaded(id, 300 * KIB as u64).await;
    h.manager.pause(id).unwrap();
    h.wait_state(id, TaskState::Paused).await;

    h.manager = h.reopened();
    let id = h.manager.restore(h.request("a.bin"), SavedProgress::default(), None).unwrap();
    h.manager.cancel(id).unwrap();
    assert!(!part_path(&h.dest("a.bin")).exists());
    assert!(!h.has_resume_record("a.bin"));
}
