//! Engine unduhan bersegmen: probe, pre-allocation, segmen paralel lewat HTTP Range,
//! retry, checkpoint, resume, dan verifikasi SHA-256.
//!
//! Alur `Engine::download`:
//! 1. validasi permintaan (header, sha256, tujuan) tanpa menyentuh jaringan,
//! 2. probe server (`GET Range: bytes=0-0`),
//! 3. server mendukung Range dan ukurannya diketahui: unduhan bersegmen ke `<dest>.odpart`
//!    dengan checkpoint ke SQLite; selain itu satu aliran polos tanpa resume,
//! 4. fsync, verifikasi SHA-256 (kalau diminta), lalu rename atomik ke `dest`.

use std::fs::{File, OpenOptions};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering, AtomicU8};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::header::{ACCEPT_ENCODING, IF_RANGE, RANGE, RETRY_AFTER};
use tokio::task::{spawn_blocking, JoinSet};
use tokio_util::sync::CancellationToken;

use crate::checksum::{normalize_sha256, sha256_file};
use crate::error::{Error, Result};
use crate::http::RequestHeaders;
use crate::limiter::{parse_retry_after, ConnectionGate};
use crate::plan::{plan_segments, SegmentRange};
use crate::preallocate::preallocate;
use crate::probe::{parse_content_range, probe, ProbeInfo};
use crate::storage::{DownloadRecord, Store};

mod dash_download;
mod browser_download;
mod hls_download;
mod ytdlp_download;

/// Data diakumulasi sebesar ini per segmen sebelum ditulis, supaya tidak ada satu
/// `spawn_blocking` per potongan jaringan.
const WRITE_BUFFER: usize = 1024 * 1024;
const MAX_BACKOFF: Duration = Duration::from_secs(8);

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Jumlah segmen paralel maksimum (plan: 2 sampai 32).
    pub max_segments: u32,
    /// Ukuran minimum satu segmen; file kecil tidak dipecah berlebihan.
    pub min_segment_size: u64,
    /// Percobaan ulang beruntun per segmen tanpa kemajuan.
    pub max_retries: u32,
    /// Jeda dasar backoff eksponensial.
    pub retry_base_delay: Duration,
    /// Selang antar checkpoint ke database.
    pub checkpoint_interval: Duration,
    /// Biner ffmpeg untuk merakit stream HLS berbasis TS menjadi MP4. `None` = cari otomatis;
    /// kalau tidak ada, hasilnya berkas `.ts`.
    pub ffmpeg: Option<PathBuf>,
    /// Batas tinggi rendisi HLS saat memilih dari master playlist (`None` = terbaik).
    pub hls_max_height: Option<u64>,
    /// Biner yt-dlp untuk situs video (YouTube dll.). `None` = cari otomatis.
    pub ytdlp: Option<PathBuf>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig {
            max_segments: 8,
            min_segment_size: 1024 * 1024,
            max_retries: 5,
            retry_base_delay: Duration::from_millis(250),
            checkpoint_interval: Duration::from_secs(1),
            ffmpeg: None,
            hls_max_height: None,
            ytdlp: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DownloadRequest {
    pub url: String,
    /// Lokasi akhir. Selama unduhan data ditulis ke `<dest>.odpart`.
    pub dest: PathBuf,
    /// Header kustom: Cookie, Referer, User-Agent, dst.
    pub headers: Vec<(String, String)>,
    /// SHA-256 heksadesimal yang diharapkan; kalau diisi, hasil diverifikasi sebelum diganti nama.
    pub expected_sha256: Option<String>,
    /// Batas tinggi video (piksel) untuk HLS, DASH, dan situs video (yt-dlp). `None` = pakai
    /// `EngineConfig::hls_max_height`, lalu terbaik.
    pub max_height: Option<u64>,
    /// Hanya audio (M4A atau MP3) dari halaman video yang diunduh yt-dlp. Berkas dan stream biasa
    /// mengabaikannya.
    pub audio: Option<crate::ytdlp::AudioFormat>,
}

/// Kemajuan yang diingat aplikasi untuk unduhan dari sesi sebelumnya.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SavedProgress {
    pub total: Option<u64>,
    pub downloaded: u64,
    pub resumable: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Berkas lengkap, terverifikasi (kalau diminta), dan sudah berada di `dest`.
    Completed { bytes: u64 },
    /// Dihentikan lewat `CancellationToken`. Unduhan bersegmen tersimpan untuk resume;
    /// unduhan aliran polos (tanpa Range) dibuang karena tidak bisa dilanjutkan.
    Stopped,
}

/// Kemajuan satu segmen untuk visualisasi di UI. `done` adalah byte yang sudah diterima
/// dari jaringan, termasuk yang masih di buffer tulis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SegmentProgress {
    pub start: u64,
    pub len: u64,
    pub done: u64,
}

/// Tahap unduhan yang tidak tergambar oleh jumlah byte saja (sekarang hanya dari yt-dlp).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Info video sedang diambil; belum ada byte media.
    Preparing,
    /// Byte yang diterima adalah audio sumber; berkas akhirnya di-encode ulang, jadi ukurannya lain.
    TransferringSource,
    /// Semua byte sudah diterima; video dan audio sedang digabung atau dikonversi.
    Processing,
}

/// Penghitung kemajuan yang dibaca UI. Aman dibaca dari thread mana pun.
#[derive(Debug, Default)]
pub struct Progress {
    total: AtomicU64,
    total_known: AtomicBool,
    downloaded: AtomicU64,
    segments: std::sync::Mutex<Option<SegmentSource>>,
    /// 0 belum diketahui, 1 bisa dilanjutkan, 2 tidak.
    resumable: AtomicU8,
    final_path: std::sync::Mutex<Option<PathBuf>>,
    phase: std::sync::Mutex<Option<Phase>>,
}

/// Sumber data kemajuan segmen: rentang tetap dan penghitung yang dipakai tugas segmen.
#[derive(Debug)]
struct SegmentSource {
    ranges: Vec<SegmentRange>,
    done: Arc<Vec<AtomicU64>>,
}

impl Progress {
    /// Ukuran penuh, `None` kalau server tidak memberitahu.
    pub fn total(&self) -> Option<u64> {
        self.total_known
            .load(Ordering::Acquire)
            .then(|| self.total.load(Ordering::Relaxed))
    }

    /// Byte yang sudah diterima (termasuk yang masih di buffer tulis).
    pub fn downloaded(&self) -> u64 {
        self.downloaded.load(Ordering::Relaxed)
    }

    /// Kemajuan per segmen; kosong untuk unduhan aliran polos atau sebelum probe selesai.
    pub fn segments(&self) -> Vec<SegmentProgress> {
        let source = self.segments.lock().unwrap_or_else(|e| e.into_inner());
        match &*source {
            None => Vec::new(),
            Some(source) => source
                .ranges
                .iter()
                .zip(source.done.iter())
                .map(|(range, done)| SegmentProgress {
                    start: range.start,
                    len: range.len(),
                    done: done.load(Ordering::Acquire),
                })
                .collect(),
        }
    }

    /// Apakah jeda lalu lanjut meneruskan data yang sudah ada. `Some(false)` berarti mengulang
    /// dari awal; `None` sebelum server diperiksa.
    pub fn resumable(&self) -> Option<bool> {
        match self.resumable.load(Ordering::Acquire) {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }

    fn set_resumable(&self, resumable: bool) {
        self.resumable.store(if resumable { 1 } else { 2 }, Ordering::Release);
    }

    /// `None` = transfer biasa.
    pub fn phase(&self) -> Option<Phase> {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_phase(&self, phase: Option<Phase>) {
        *self.phase.lock().unwrap_or_else(|e| e.into_inner()) = phase;
    }

    fn set_segments(&self, ranges: Vec<SegmentRange>, done: Arc<Vec<AtomicU64>>) {
        *self.segments.lock().unwrap_or_else(|e| e.into_inner()) = Some(SegmentSource { ranges, done });
    }

    /// Lokasi berkas akhir kalau berbeda dari yang diminta (HLS TS tanpa ffmpeg menjadi `.ts`).
    pub fn final_path(&self) -> Option<PathBuf> {
        self.final_path.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn set_final_path(&self, path: PathBuf) {
        *self.final_path.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
    }

    fn take_final_path(&self) -> Option<PathBuf> {
        self.final_path.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    fn clear_segments(&self) {
        *self.segments.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn set_total(&self, total: Option<u64>) {
        match total {
            Some(t) => {
                self.total.store(t, Ordering::Relaxed);
                self.total_known.store(true, Ordering::Release);
            }
            None => self.total_known.store(false, Ordering::Release),
        }
    }

    fn set_downloaded(&self, bytes: u64) {
        self.downloaded.store(bytes, Ordering::Relaxed);
    }

    fn add(&self, bytes: u64) {
        self.downloaded.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Lokasi berkas parsial untuk `dest`.
pub use hls_download::{find_executable, find_ffmpeg, parts_dir};
pub use ytdlp_download::{VideoPreview, find_ytdlp, list_video_qualities, video_preview};

pub fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".odpart");
    dest.with_file_name(name)
}

fn join_error(e: tokio::task::JoinError) -> Error {
    Error::Io(std::io::Error::other(e.to_string()))
}

/// Tulis `data` di `offset` tanpa memblokir runtime async. Buffer dikembalikan dalam keadaan
/// kosong (kapasitas tetap) supaya pemanggil memakainya lagi: alokasi 1 MiB baru per flush
/// berarti page fault baru di setiap flush.
async fn write_at(file: &Arc<File>, offset: u64, mut data: Vec<u8>) -> Result<Vec<u8>> {
    let file = Arc::clone(file);
    spawn_blocking(move || {
        file.write_all_at(&data, offset)?;
        data.clear();
        Ok::<_, std::io::Error>(data)
    })
    .await
    .map_err(join_error)?
    .map_err(Error::from)
}

/// Data satu permintaan unduhan yang sudah divalidasi dan di-probe.
struct Job {
    url: String,
    dest: PathBuf,
    dest_key: String,
    headers: RequestHeaders,
    expected_sha256: Option<String>,
    info: ProbeInfo,
}

pub struct Engine {
    cfg: EngineConfig,
    store: Arc<Store>,
    client: reqwest::Client,
    browser: Option<Arc<dyn browser_download::BrowserMediaResolver>>,
}

pub use browser_download::{BrowserMedia, BrowserMediaResolver};

/// `true` kalau nama tujuan memang untuk sebuah halaman: berekstensi halaman web, atau tanpa
/// ekstensi (tidak ada jenis berkas yang dijanjikan).
fn expects_web_page(dest: &Path) -> bool {
    const PAGE_EXTENSIONS: [&str; 8] = ["html", "htm", "xhtml", "shtml", "php", "asp", "aspx", "jsp"];
    dest.extension()
        .and_then(|e| e.to_str())
        .is_none_or(|ext| PAGE_EXTENSIONS.iter().any(|page| ext.eq_ignore_ascii_case(page)))
}

impl Engine {
    /// Batas tinggi video untuk `request`: milik permintaan, kalau tidak bawaan engine.
    fn max_height_for(&self, request: &DownloadRequest) -> Option<u64> {
        request.max_height.or(self.cfg.hls_max_height)
    }

    pub fn new(cfg: EngineConfig, store: Arc<Store>) -> Result<Engine> {
        Ok(Engine { cfg, store, client: crate::http::build_client()?, browser: None })
    }

    pub fn with_browser_resolver(mut self, resolver: Option<Arc<dyn BrowserMediaResolver>>) -> Self {
        self.browser = resolver;
        self
    }

    /// Jalankan satu unduhan sampai selesai, gagal, atau `cancel` dipicu.
    pub async fn download(
        &self,
        request: DownloadRequest,
        progress: Arc<Progress>,
        cancel: CancellationToken,
    ) -> Result<Outcome> {
        let headers = RequestHeaders::new(&request.headers)?;
        let expected_sha256 = request.expected_sha256.as_deref().map(normalize_sha256).transpose()?;
        let dest_key = dest_key(&request.dest)?;
        if request.dest.try_exists()? {
            return Err(Error::DestinationExists(dest_key));
        }
        match request.dest.parent() {
            Some(parent) if parent.as_os_str().is_empty() || parent.is_dir() => {}
            _ => return Err(Error::InvalidRequest("the destination folder does not exist".to_owned())),
        }

        if crate::ytdlp::is_extractor_url(&request.url) {
            let job = hls_download::HlsJob::new(request, dest_key, headers, expected_sha256);
            return self.download_page(job, progress, cancel, true).await?.ok_or(Error::WebPage);
        }
        if crate::hls::is_hls_url(&request.url) {
            return self.download_hls(hls_download::HlsJob::new(request, dest_key, headers, expected_sha256), progress, cancel).await;
        }
        if crate::dash::is_dash_url(&request.url) {
            return self.download_dash(hls_download::HlsJob::new(request, dest_key, headers, expected_sha256), progress, cancel).await;
        }

        let info = tokio::select! {
            result = probe(&self.client, &request.url, &headers) => result?,
            _ = cancel.cancelled() => return Ok(Outcome::Stopped),
        };
        if info.content_type.as_deref().is_some_and(crate::hls::is_hls_content_type) {
            return self.download_hls(hls_download::HlsJob::new(request, dest_key, headers, expected_sha256), progress, cancel).await;
        }
        if info.content_type.as_deref().is_some_and(crate::dash::is_dash_content_type) {
            return self.download_dash(hls_download::HlsJob::new(request, dest_key, headers, expected_sha256), progress, cancel).await;
        }
        if info.is_web_page {
            // Tujuan berkas eksplisit seperti .ipa/.zip tetap mendapat galat saat server
            // mengirim halaman login. Tautan halaman biasa boleh dicoba lewat yt-dlp.
            if !expects_web_page(&request.dest) {
                return Err(Error::WebPage);
            }
            if crate::ytdlp::is_generic_page_candidate(&request.url) {
                let job = hls_download::HlsJob::new(request.clone(), dest_key.clone(), headers.clone(), expected_sha256.clone());
                if let Some(outcome) = self.download_page(job, Arc::clone(&progress), cancel.clone(), false).await? {
                    return Ok(outcome);
                }
            }
        }
        let job = Job {
            url: request.url,
            dest: request.dest,
            dest_key,
            headers,
            expected_sha256,
            info,
        };
        self.download_file(&job, progress, cancel).await
    }

    async fn download_file(&self, job: &Job, progress: Arc<Progress>, cancel: CancellationToken) -> Result<Outcome> {
        match (job.info.accepts_ranges, job.info.total) {
            (_, Some(0)) => self.download_empty(job).await,
            (true, Some(total)) => self.download_segmented(job, total, progress, cancel).await,
            _ => self.download_stream(job, progress, cancel).await,
        }
    }

    /// Isi `progress` untuk unduhan dari sesi sebelumnya sebelum dilanjutkan. Catatan di database
    /// lebih dipercaya daripada `saved`, karena diperbarui terus selama unduhan berjalan.
    pub fn load_saved_progress(&self, request: &DownloadRequest, saved: &SavedProgress, progress: &Progress) {
        progress.set_total(saved.total);
        if let Some(resumable) = saved.resumable {
            progress.set_resumable(resumable);
        }
        // Yang tidak bisa dilanjutkan akan mengulang dari awal, jadi tidak ada yang sudah diterima.
        progress.set_downloaded(if saved.resumable == Some(true) { saved.downloaded } else { 0 });

        let Some(record) = dest_key(&request.dest)
            .and_then(|key| self.store.find_resumable(&request.url, &key))
            .ok()
            .flatten()
        else {
            return;
        };
        // Syarat yang sama dengan `prepare_segments`, kecuali jawaban server yang belum diketahui.
        let part_intact = std::fs::metadata(part_path(&request.dest)).is_ok_and(|m| m.len() == record.total);
        progress.set_total(Some(record.total));
        progress.set_resumable(record.validator.is_some());
        if record.validator.is_none() || !part_intact {
            progress.set_downloaded(0);
            return;
        }
        progress.set_downloaded(record.segments.iter().map(|s| s.done).sum());
        progress.set_segments(
            record.segments.iter().map(|s| s.range).collect(),
            Arc::new(record.segments.iter().map(|s| AtomicU64::new(s.done)).collect()),
        );
    }

    /// Hapus data parsial dan catatan resume untuk `dest` (dipakai saat unduhan dibatalkan).
    /// Idempoten.
    pub fn discard(&self, dest: &Path) -> Result<()> {
        self.discard_files(&part_path(dest), &dest_key(dest)?)
    }

    fn discard_files(&self, part: &Path, dest_key: &str) -> Result<()> {
        match std::fs::remove_file(part) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        hls_download::remove_leftovers(Path::new(dest_key))?;
        self.store.delete_by_dest(dest_key)
    }

    // ------------------------------------------------------------------ berkas kosong

    async fn download_empty(&self, job: &Job) -> Result<Outcome> {
        let part = part_path(&job.dest);
        let file = OpenOptions::new().write(true).create(true).truncate(true).open(&part)?;
        self.finalize(job, &Arc::new(file), &part, None, Some(0)).await
    }

    // ------------------------------------------------------------------ bersegmen

    async fn download_segmented(
        &self,
        job: &Job,
        total: u64,
        progress: Arc<Progress>,
        cancel: CancellationToken,
    ) -> Result<Outcome> {
        let part = part_path(&job.dest);
        // Sama dengan syarat di `prepare_segments`: tanpa validator, lanjut mengulang dari awal.
        progress.set_resumable(job.info.validator.is_some());
        let (record, file) = {
            let (store, cfg, part) = (Arc::clone(&self.store), self.cfg.clone(), part.clone());
            let prepared = (job.url.clone(), job.dest_key.clone(), job.info.validator.clone());
            spawn_blocking(move || prepare_segments(&store, &cfg, &prepared, &part, total))
                .await
                .map_err(join_error)??
        };

        let file = Arc::new(file);
        let seg_done: Arc<Vec<AtomicU64>> =
            Arc::new(record.segments.iter().map(|s| AtomicU64::new(s.done)).collect());
        progress.set_total(Some(total));
        progress.set_downloaded(record.segments.iter().map(|s| s.done).sum());
        // Untuk UI: byte yang sudah *diterima* per segmen. Berbeda dari `seg_done` (byte yang sudah
        // tertulis, dasar checkpoint) yang baru naik saat buffer tulis 1 MiB dikosongkan.
        let seg_received: Arc<Vec<AtomicU64>> =
            Arc::new(record.segments.iter().map(|s| AtomicU64::new(s.done)).collect());
        progress.set_segments(record.segments.iter().map(|s| s.range).collect(), Arc::clone(&seg_received));

        let stop = cancel.child_token();
        // Segmen tetap dipecah sebanyak rencana (juga pada resume); berapa yang boleh mengunduh
        // bersamaan dipelajari dari balasan 429 host-nya.
        let ctx = Arc::new(SegmentContext {
            gate: ConnectionGate::open(&job.info.final_url, record.segments.len(), Arc::clone(&self.store)).await,
            retry_after_ms: AtomicU64::new(0),
            throttle_pause: self.cfg.retry_base_delay.saturating_mul(4),
            client: self.client.clone(),
            url: job.info.final_url.clone(),
            headers: job.headers.clone(),
            validator: job.info.validator.clone(),
            total,
            file: Arc::clone(&file),
            seg_done: Arc::clone(&seg_done),
            seg_received,
            progress,
            stop: stop.clone(),
            max_retries: self.cfg.max_retries,
            retry_base_delay: self.cfg.retry_base_delay,
        });

        let mut set = JoinSet::new();
        for seg in record.segments.iter().filter(|s| s.done < s.range.len()) {
            let (ctx, range) = (Arc::clone(&ctx), seg.range);
            set.spawn(async move { ctx.fetch_segment(range).await });
        }

        let mut first_error: Option<Error> = None;
        let mut ticker = tokio::time::interval(self.cfg.checkpoint_interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await; // tick pertama langsung selesai

        loop {
            tokio::select! {
                joined = set.join_next() => match joined {
                    None => break,
                    Some(Ok(Ok(()))) => {}
                    Some(Ok(Err(e))) => { first_error.get_or_insert(e); stop.cancel(); }
                    Some(Err(e)) => { first_error.get_or_insert(join_error(e)); stop.cancel(); }
                },
                _ = ticker.tick() => {
                    if let Err(e) = self.checkpoint(&file, record.id, &seg_done).await {
                        first_error.get_or_insert(e);
                        stop.cancel();
                    }
                },
            }
        }

        let final_checkpoint = self.checkpoint(&file, record.id, &seg_done).await;
        if let Some(e) = first_error {
            if matches!(e, Error::RemoteChanged) {
                let _ = self.discard_files(&part, &job.dest_key);
            }
            return Err(e);
        }
        final_checkpoint?;

        let complete = record
            .segments
            .iter()
            .zip(seg_done.iter())
            .all(|(s, done)| done.load(Ordering::Acquire) == s.range.len());
        if !complete {
            // `stop` adalah child dari `cancel`: saat pemanggil membatalkan, semua segmen
            // berhenti sendiri dan loop di atas bisa selesai tanpa melihat `cancel` lebih dulu,
            // jadi alasan berhenti harus dibaca dari token itu sendiri.
            return if cancel.is_cancelled() {
                Ok(Outcome::Stopped)
            } else {
                Err(Error::Network("the download stopped before it was complete".to_owned()))
            };
        }
        self.finalize(job, &file, &part, Some(record.id), Some(total)).await
    }

    /// Simpan kemajuan: snapshot dulu, baru fsync, supaya setiap byte yang dicatat
    /// sudah pasti ikut ter-flush.
    async fn checkpoint(&self, file: &Arc<File>, id: i64, seg_done: &Arc<Vec<AtomicU64>>) -> Result<()> {
        let snapshot: Vec<(u32, u64)> = seg_done
            .iter()
            .enumerate()
            .map(|(i, done)| (i as u32, done.load(Ordering::Acquire)))
            .collect();
        let (file, store) = (Arc::clone(file), Arc::clone(&self.store));
        spawn_blocking(move || -> Result<()> {
            file.sync_data()?;
            store.checkpoint(id, &snapshot)
        })
        .await
        .map_err(join_error)?
    }

    // ------------------------------------------------------------------ aliran polos

    async fn download_stream(&self, job: &Job, progress: Arc<Progress>, cancel: CancellationToken) -> Result<Outcome> {
        let part = part_path(&job.dest);
        let total = job.info.total;
        progress.set_resumable(false);
        self.store.delete_by_dest(&job.dest_key)?;
        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&part)?;
        if let Some(t) = total {
            if let Err(e) = preallocate(&file, t) {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
        }
        let file = Arc::new(file);
        progress.set_total(total);
        progress.clear_segments();

        let mut failures = 0u32;
        loop {
            progress.set_downloaded(0);
            match self.stream_attempt(job, &file, total, &progress, &cancel).await {
                Ok(Some(bytes)) => {
                    let f = Arc::clone(&file);
                    spawn_blocking(move || f.set_len(bytes)).await.map_err(join_error)??;
                    return self.finalize(job, &file, &part, None, Some(bytes)).await;
                }
                Ok(None) => {
                    let _ = self.discard_files(&part, &job.dest_key);
                    return Ok(Outcome::Stopped);
                }
                Err(e) if e.is_retryable() && failures < self.cfg.max_retries => {
                    failures += 1;
                    let delay = backoff(self.cfg.retry_base_delay, failures);
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        _ = cancel.cancelled() => {
                            let _ = self.discard_files(&part, &job.dest_key);
                            return Ok(Outcome::Stopped);
                        }
                    }
                }
                Err(e) => {
                    let _ = self.discard_files(&part, &job.dest_key);
                    return Err(e);
                }
            }
        }
    }

    /// Satu percobaan unduhan polos dari awal. `Ok(Some(bytes))` selesai, `Ok(None)` dibatalkan.
    async fn stream_attempt(
        &self,
        job: &Job,
        file: &Arc<File>,
        total: Option<u64>,
        progress: &Progress,
        cancel: &CancellationToken,
    ) -> Result<Option<u64>> {
        let request = job
            .headers
            .apply(self.client.get(&job.info.final_url))
            .header(ACCEPT_ENCODING, "identity");
        let response = tokio::select! {
            r = request.send() => r.map_err(Error::from_reqwest)?,
            _ = cancel.cancelled() => return Ok(None),
        };
        if response.status().as_u16() != 200 {
            return Err(Error::HttpStatus(response.status().as_u16()));
        }
        if crate::probe::is_web_page(response.headers()) && !expects_web_page(&job.dest) {
            return Err(Error::WebPage);
        }

        let mut stream = std::pin::pin!(response.bytes_stream());
        let mut buffer: Vec<u8> = Vec::with_capacity(WRITE_BUFFER);
        let mut offset = 0u64;
        loop {
            let next = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Ok(None),
                next = stream.next() => next,
            };
            match next {
                Some(Ok(chunk)) => {
                    progress.add(chunk.len() as u64);
                    buffer.extend_from_slice(&chunk);
                    if buffer.len() >= WRITE_BUFFER {
                        let len = buffer.len() as u64;
                        buffer = write_at(file, offset, std::mem::take(&mut buffer)).await?;
                        offset += len;
                    }
                }
                Some(Err(e)) => return Err(Error::from_reqwest(e)),
                None => break,
            }
        }
        let tail = buffer.len() as u64;
        if tail > 0 {
            write_at(file, offset, buffer).await?;
            offset += tail;
        }
        if total.is_some_and(|t| t != offset) {
            return Err(Error::Network("the connection closed before the whole file arrived".to_owned()));
        }
        Ok(Some(offset))
    }

    // ------------------------------------------------------------------ penyelesaian

    /// fsync, verifikasi ukuran dan SHA-256, lalu rename `part` ke `dest`.
    async fn finalize(
        &self,
        job: &Job,
        file: &Arc<File>,
        part: &Path,
        record_id: Option<i64>,
        expected_len: Option<u64>,
    ) -> Result<Outcome> {
        let f = Arc::clone(file);
        spawn_blocking(move || f.sync_all()).await.map_err(join_error)??;

        let len = std::fs::metadata(part)?.len();
        if expected_len.is_some_and(|e| e != len) {
            let _ = self.discard_files(part, &job.dest_key);
            return Err(Error::InvalidResponse(format!("the final size of {len} bytes does not match")));
        }

        if let Some(expected) = &job.expected_sha256 {
            let path = part.to_path_buf();
            let actual = spawn_blocking(move || sha256_file(&path)).await.map_err(join_error)??;
            if &actual != expected {
                let _ = self.discard_files(part, &job.dest_key);
                return Err(Error::ChecksumMismatch { expected: expected.clone(), actual });
            }
        }

        if job.dest.try_exists()? {
            return Err(Error::DestinationExists(job.dest_key.clone()));
        }
        std::fs::rename(part, &job.dest)?;
        if let Some(id) = record_id {
            self.store.delete(id)?;
        }
        Ok(Outcome::Completed { bytes: len })
    }
}

fn dest_key(dest: &Path) -> Result<String> {
    dest.to_str()
        .map(str::to_owned)
        .ok_or_else(|| Error::InvalidRequest("the destination path must be UTF-8".to_owned()))
}

/// Backoff eksponensial: base, 2x base, 4x base, ... dibatasi `MAX_BACKOFF`.
pub(crate) fn backoff(base: Duration, failures: u32) -> Duration {
    base.saturating_mul(1u32 << failures.saturating_sub(1).min(10)).min(MAX_BACKOFF)
}

/// Lanjutkan catatan lama kalau masih cocok, kalau tidak mulai dari nol.
///
/// Resume hanya dilakukan kalau server memberi validator (ETag kuat / Last-Modified)
/// yang sama persis, ukurannya sama, dan berkas parsial masih utuh. Tanpa validator
/// tidak ada cara membuktikan isi berkas belum berubah, jadi unduhan diulang dari awal.
fn prepare_segments(
    store: &Store,
    cfg: &EngineConfig,
    (url, dest_key, validator): &(String, String, Option<String>),
    part: &Path,
    total: u64,
) -> Result<(DownloadRecord, File)> {
    if let Some(record) = store.find_resumable(url, dest_key)? {
        let part_intact = std::fs::metadata(part).is_ok_and(|m| m.len() == total);
        if validator.is_some() && record.validator == *validator && record.total == total && part_intact {
            let file = OpenOptions::new().read(true).write(true).open(part)?;
            return Ok((record, file));
        }
        store.delete(record.id)?;
    }

    let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(part)?;
    let created = (|| {
        preallocate(&file, total)?;
        let segments: Vec<SegmentRange> = plan_segments(total, cfg.max_segments, cfg.min_segment_size);
        store.create(url, dest_key, total, validator.as_deref(), &segments)
    })();
    match created {
        Ok(record) => Ok((record, file)),
        Err(e) => {
            drop(file);
            let _ = std::fs::remove_file(part);
            Err(e)
        }
    }
}

/// Keadaan bersama semua tugas segmen satu unduhan.
struct SegmentContext {
    /// Membatasi segmen yang mengunduh bersamaan; batasnya dipelajari dari balasan 429.
    gate: Arc<ConnectionGate>,
    /// Jeda sebelum segmen yang ditolak 429 antre lagi.
    throttle_pause: Duration,
    /// `Retry-After` terakhir dari balasan 429 (milidetik), 0 = tidak ada.
    retry_after_ms: AtomicU64,
    client: reqwest::Client,
    url: String,
    headers: RequestHeaders,
    validator: Option<String>,
    total: u64,
    file: Arc<File>,
    /// Byte yang sudah *tertulis* ke berkas per segmen (dasar checkpoint dan resume).
    seg_done: Arc<Vec<AtomicU64>>,
    /// Byte yang sudah diterima per segmen, hanya untuk tampilan progres.
    seg_received: Arc<Vec<AtomicU64>>,
    progress: Arc<Progress>,
    stop: CancellationToken,
    max_retries: u32,
    retry_base_delay: Duration,
}

impl SegmentContext {
    /// Unduh satu segmen sampai lengkap, mencoba ulang dari byte terakhir yang tertulis.
    /// Kembali `Ok(())` juga saat dihentikan; kelengkapan dinilai dari `seg_done`.
    async fn fetch_segment(&self, seg: SegmentRange) -> Result<()> {
        let slot = &self.seg_done[seg.index as usize];
        let mut failures = 0u32;
        loop {
            let done_before = slot.load(Ordering::Acquire);
            if self.stop.is_cancelled() || done_before >= seg.len() {
                return Ok(());
            }
            let slot_held = tokio::select! {
                held = self.gate.acquire() => held,
                _ = self.stop.cancelled() => return Ok(()),
            };
            let outcome = self.attempt(seg, done_before).await;
            drop(slot_held);
            // Server yang menyebut kapan boleh datang lagi didahulukan atas jeda bawaan.
            let server_wait = Duration::from_millis(self.retry_after_ms.swap(0, Ordering::Relaxed));
            match outcome {
                Ok(()) => {}
                // Batas koneksi host: bukan kegagalan segmen, jadi tidak dihitung ke `max_retries`.
                Err(Error::HttpStatus(429)) if self.gate.throttled() => {
                    tokio::select! {
                        _ = tokio::time::sleep(self.throttle_pause.max(server_wait)) => {}
                        _ = self.stop.cancelled() => return Ok(()),
                    }
                }
                Err(e) if e.is_retryable() => {
                    if slot.load(Ordering::Acquire) > done_before {
                        failures = 0; // ada kemajuan: hitung ulang dari awal
                    }
                    failures += 1;
                    if failures > self.max_retries {
                        return Err(e);
                    }
                    tokio::select! {
                        _ = tokio::time::sleep(backoff(self.retry_base_delay, failures).max(server_wait)) => {}
                        _ = self.stop.cancelled() => return Ok(()),
                    }
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Satu request Range untuk sisa segmen mulai dari `done` byte.
    async fn attempt(&self, seg: SegmentRange, done: u64) -> Result<()> {
        let offset = seg.start + done;
        let mut request = self
            .headers
            .apply(self.client.get(&self.url))
            .header(RANGE, format!("bytes={offset}-{}", seg.end))
            .header(ACCEPT_ENCODING, "identity");
        if let Some(validator) = &self.validator {
            request = request.header(IF_RANGE, validator);
        }

        let response = tokio::select! {
            r = request.send() => r.map_err(Error::from_reqwest)?,
            _ = self.stop.cancelled() => return Ok(()),
        };
        match response.status().as_u16() {
            206 => {}
            // If-Range tidak cocok (isi berubah) atau server mengabaikan Range.
            200 if self.validator.is_some() => return Err(Error::RemoteChanged),
            200 => return Err(Error::InvalidResponse("the server ignored the Range header".to_owned())),
            429 => {
                let wait = response
                    .headers()
                    .get(RETRY_AFTER)
                    .and_then(|v| v.to_str().ok())
                    .and_then(parse_retry_after);
                if let Some(wait) = wait {
                    self.retry_after_ms.fetch_max(wait.as_millis() as u64, Ordering::Relaxed);
                }
                return Err(Error::HttpStatus(429));
            }
            code => return Err(Error::HttpStatus(code)),
        }

        let range = response
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok())
            .and_then(parse_content_range)
            .ok_or_else(|| Error::InvalidResponse("invalid Content-Range in a 206 response".to_owned()))?;
        if range.start != offset || range.end > seg.end {
            return Err(Error::InvalidResponse("the response range does not match the request".to_owned()));
        }
        if range.total.is_some_and(|t| t != self.total) {
            return Err(Error::RemoteChanged);
        }
        let expected = range.end - range.start + 1;

        let slot = &self.seg_done[seg.index as usize];
        let mut stream = std::pin::pin!(response.bytes_stream());
        let mut buffer: Vec<u8> = Vec::with_capacity(WRITE_BUFFER);
        let mut received = 0u64;
        let outcome: Result<()> = loop {
            let next = tokio::select! {
                biased;
                _ = self.stop.cancelled() => break Ok(()),
                next = stream.next() => next,
            };
            match next {
                None => break Ok(()),
                Some(Err(e)) => break Err(Error::from_reqwest(e)),
                Some(Ok(chunk)) => {
                    if received + chunk.len() as u64 > expected {
                        break Err(Error::InvalidResponse("the server sent more than the requested range".to_owned()));
                    }
                    received += chunk.len() as u64;
                    self.progress.add(chunk.len() as u64);
                    self.seg_received[seg.index as usize].fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    buffer.extend_from_slice(&chunk);
                    if buffer.len() >= WRITE_BUFFER {
                        match self.flush(seg, slot, std::mem::take(&mut buffer)).await {
                            Ok(emptied) => buffer = emptied,
                            Err(e) => break Err(e),
                        }
                    }
                }
            }
        };

        // Byte yang sudah diterima selalu disimpan, juga saat berhenti atau gagal,
        // supaya retry dan resume lanjut dari titik terjauh.
        let flushed = if buffer.is_empty() { Ok(()) } else { self.flush(seg, slot, buffer).await.map(drop) };
        outcome?;
        flushed?;
        if !self.stop.is_cancelled() && received < expected {
            return Err(Error::Network("the response ended before its Content-Range".to_owned()));
        }
        Ok(())
    }

    /// Tulis `data` lalu naikkan penanda kemajuan. Mengembalikan buffer kosong untuk dipakai ulang.
    async fn flush(&self, seg: SegmentRange, slot: &AtomicU64, data: Vec<u8>) -> Result<Vec<u8>> {
        let len = data.len() as u64;
        let emptied = write_at(&self.file, seg.start + slot.load(Ordering::Acquire), data).await?;
        slot.fetch_add(len, Ordering::Release);
        Ok(emptied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_path_appends_suffix_next_to_dest() {
        assert_eq!(part_path(Path::new("/a/b/file.zip")), PathBuf::from("/a/b/file.zip.odpart"));
        assert_eq!(part_path(Path::new("noext")), PathBuf::from("noext.odpart"));
    }

    #[test]
    fn backoff_doubles_and_is_capped() {
        let base = Duration::from_millis(250);
        assert_eq!(backoff(base, 1), Duration::from_millis(250));
        assert_eq!(backoff(base, 2), Duration::from_millis(500));
        assert_eq!(backoff(base, 3), Duration::from_millis(1000));
        assert_eq!(backoff(base, 20), MAX_BACKOFF);
        assert_eq!(backoff(base, 0), base);
    }
}
