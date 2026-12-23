//! Antarmuka UniFFI untuk Swift: satu objek `DownloadEngine` yang memiliki runtime
//! Tokio sendiri, plus tipe data sederhana (record/enum) untuk UI.
//!
//! Semua metode non-blocking: `add_download`/`pause`/`resume`/`cancel` hanya mengubah
//! status dan menjalankan kerja di runtime; UI membaca kemajuan lewat `snapshot(s)`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::engine::{BrowserMediaResolver, DownloadRequest, Engine, EngineConfig, Phase, SavedProgress, VideoPreview};
use crate::error::Error;
use crate::ipc_server::{AddHandler, IpcConfig, IpcServer};
use crate::manager::{Manager, TaskSnapshot, TaskState};
use opendownloader_ipc::message::AddDownload;
use crate::storage::Store;
pub use crate::ytdlp::AudioFormat;

/// Batas atas segmen paralel (plan: 2 sampai 32; 1 berarti tanpa pemecahan).
const MAX_SEGMENTS_LIMIT: u32 = 32;
const RUNTIME_WORKER_THREADS: usize = 4;

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum EngineError {
    /// Argumen salah: URL/header/path/checksum tidak valid, tujuan sudah dipakai.
    #[error("{0}")]
    InvalidRequest(String),
    #[error("{0}")]
    UnknownDownload(String),
    /// Operasi tidak boleh dilakukan pada status saat ini.
    #[error("{0}")]
    InvalidState(String),
    /// Kegagalan internal (database, I/O, runtime).
    #[error("{0}")]
    Internal(String),
}

impl From<Error> for EngineError {
    fn from(e: Error) -> Self {
        let message = e.to_string();
        match e {
            Error::InvalidRequest(_) | Error::DestinationExists(_) => EngineError::InvalidRequest(message),
            Error::UnknownTask(_) => EngineError::UnknownDownload(message),
            Error::InvalidState(_) | Error::IpcAlreadyRunning => EngineError::InvalidState(message),
            _ => EngineError::Internal(message),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineSettings {
    /// 1 sampai 32. Jumlah koneksi paralel per unduhan.
    #[uniffi(default = 8)]
    pub max_segments: u32,
    /// Ukuran minimum satu segmen; berkas kecil tidak dipecah berlebihan.
    #[uniffi(default = 1048576)]
    pub min_segment_size_bytes: u64,
    /// Percobaan ulang beruntun per segmen tanpa kemajuan.
    #[uniffi(default = 5)]
    pub max_retries: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct HeaderField {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadSpec {
    pub url: String,
    /// Path absolut berkas tujuan.
    pub dest_path: String,
    #[uniffi(default = [])]
    pub headers: Vec<HeaderField>,
    #[uniffi(default = None)]
    pub expected_sha256: Option<String>,
    /// Batas tinggi video dalam piksel untuk HLS, DASH, dan situs video. `None` atau 0 = terbaik.
    #[uniffi(default = None)]
    pub max_height: Option<u32>,
    /// Hanya audio (M4A atau MP3) untuk halaman video (yt-dlp). `None` = video.
    #[uniffi(default = None)]
    pub audio_format: Option<AudioFormat>,
}

impl DownloadSpec {
    fn into_request(self) -> Result<DownloadRequest, EngineError> {
        let dest = PathBuf::from(&self.dest_path);
        if !dest.is_absolute() {
            return Err(EngineError::InvalidRequest("dest_path must be an absolute path".to_owned()));
        }
        Ok(DownloadRequest {
            url: self.url,
            dest,
            headers: self.headers.into_iter().map(|h| (h.name, h.value)).collect(),
            expected_sha256: self.expected_sha256,
            max_height: self.max_height.filter(|h| *h > 0).map(u64::from),
            audio: self.audio_format,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadState {
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl From<TaskState> for DownloadState {
    fn from(state: TaskState) -> Self {
        match state {
            TaskState::Downloading => DownloadState::Downloading,
            TaskState::Paused => DownloadState::Paused,
            TaskState::Completed => DownloadState::Completed,
            TaskState::Failed => DownloadState::Failed,
            TaskState::Cancelled => DownloadState::Cancelled,
        }
    }
}

/// Lihat `engine::Phase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DownloadPhase {
    Preparing,
    TransferringSource,
    Processing,
}

impl From<Phase> for DownloadPhase {
    fn from(phase: Phase) -> Self {
        match phase {
            Phase::Preparing => DownloadPhase::Preparing,
            Phase::TransferringSource => DownloadPhase::TransferringSource,
            Phase::Processing => DownloadPhase::Processing,
        }
    }
}

/// Kemajuan satu segmen. `done_bytes` hanya byte yang sudah tertulis ke berkas.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SegmentSnapshot {
    pub start_byte: u64,
    pub length_bytes: u64,
    pub done_bytes: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadSnapshot {
    pub id: u64,
    pub dest_path: String,
    pub state: DownloadState,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bytes_per_sec: u64,
    /// Kosong untuk unduhan tanpa segmen (server tanpa Range) atau sebelum probe selesai.
    pub segments: Vec<SegmentSnapshot>,
    pub error_message: Option<String>,
    /// `false`: jeda lalu lanjut mengulang dari awal. `None`: belum diketahui.
    #[uniffi(default = None)]
    pub resumable: Option<bool>,
    /// `None`: transfer biasa.
    #[uniffi(default = None)]
    pub phase: Option<DownloadPhase>,
}

impl From<TaskSnapshot> for DownloadSnapshot {
    fn from(s: TaskSnapshot) -> Self {
        DownloadSnapshot {
            id: s.id,
            dest_path: s.dest.to_string_lossy().into_owned(),
            state: s.state.into(),
            total_bytes: s.total_bytes,
            downloaded_bytes: s.downloaded_bytes,
            speed_bytes_per_sec: s.speed_bytes_per_sec,
            segments: s
                .segments
                .into_iter()
                .map(|seg| SegmentSnapshot {
                    start_byte: seg.start,
                    length_bytes: seg.len,
                    done_bytes: seg.done,
                })
                .collect(),
            error_message: s.error,
            resumable: s.resumable,
            phase: s.phase.map(Into::into),
        }
    }
}

/// Permintaan unduhan dari native host Chrome.
#[derive(Clone, uniffi::Record)]
pub struct IpcAddRequest {
    pub url: String,
    pub filename: Option<String>,
    pub referrer: Option<String>,
    /// Nilai header `Cookie` untuk URL ini. Jangan dicatat ke log.
    pub cookies: Option<String>,
    pub user_agent: Option<String>,
    /// Hanya audio untuk halaman video (yt-dlp). `None` = video.
    #[uniffi(default = None)]
    pub audio_format: Option<AudioFormat>,
    /// Kualitas yang dipilih di menu extension. `None` = ikut pengaturan aplikasi.
    #[uniffi(default = None)]
    pub max_height: Option<u32>,
}

/// Diimplementasikan Swift: dipanggil dari thread latar belakang untuk setiap `ADD_DOWNLOAD`
/// dari native host. Galat dibalas ke extension sebagai penolakan.
#[uniffi::export(with_foreign)]
pub trait IpcAddHandler: Send + Sync {
    fn add_download(&self, request: IpcAddRequest) -> Result<u64, EngineError>;
}

struct HandlerAdapter(Arc<dyn IpcAddHandler>);

impl AddHandler for HandlerAdapter {
    fn add_download(&self, request: AddDownload) -> Result<u64, String> {
        self.0
            .add_download(IpcAddRequest {
                url: request.url,
                filename: request.filename,
                referrer: request.referrer,
                cookies: request.cookies,
                user_agent: request.user_agent,
                audio_format: request.audio_format.as_deref().and_then(AudioFormat::parse),
                max_height: request.max_height,
            })
            .map_err(|e| e.to_string())
    }
}

#[derive(uniffi::Object)]
pub struct DownloadEngine {
    manager: Manager,
    ipc: std::sync::Mutex<Option<IpcServer>>,
    /// `Option` agar `Drop` bisa mematikan runtime tanpa memblokir thread pemanggil.
    runtime: Option<tokio::runtime::Runtime>,
}

impl Drop for DownloadEngine {
    fn drop(&mut self) {
        // Unduhan yang masih berjalan dihentikan paksa; kemajuan terakhir yang sudah
        // di-checkpoint tetap tersimpan untuk resume di sesi berikutnya.
        self.stop_ipc();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[uniffi::export]
impl DownloadEngine {
    /// `db_path`: berkas SQLite untuk checkpoint resume (dibuat kalau belum ada).
    #[uniffi::constructor]
    pub fn new(db_path: String, settings: EngineSettings) -> Result<Arc<Self>, EngineError> {
        Self::with_browser(db_path, settings, None)
    }

    #[uniffi::constructor]
    pub fn with_browser(
        db_path: String, settings: EngineSettings, browser: Option<Arc<dyn BrowserMediaResolver>>,
    ) -> Result<Arc<Self>, EngineError> {
        if settings.max_segments == 0 || settings.max_segments > MAX_SEGMENTS_LIMIT {
            return Err(EngineError::InvalidRequest(format!(
                "max_segments must be 1 to {MAX_SEGMENTS_LIMIT}"
            )));
        }
        if settings.min_segment_size_bytes == 0 {
            return Err(EngineError::InvalidRequest("min_segment_size_bytes must be greater than 0".to_owned()));
        }

        let store = Arc::new(Store::open(Path::new(&db_path))?);
        let config = EngineConfig {
            max_segments: settings.max_segments,
            min_segment_size: settings.min_segment_size_bytes,
            max_retries: settings.max_retries,
            ..EngineConfig::default()
        };
        let engine = Arc::new(Engine::new(config, store)?.with_browser_resolver(browser));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(RUNTIME_WORKER_THREADS)
            .thread_name("opendownloader")
            .enable_all()
            .build()
            .map_err(|e| EngineError::Internal(format!("could not create the runtime: {e}")))?;
        let manager = Manager::new(engine, runtime.handle().clone());

        Ok(Arc::new(DownloadEngine { manager, ipc: std::sync::Mutex::new(None), runtime: Some(runtime) }))
    }

    pub fn add_download(&self, spec: DownloadSpec) -> Result<u64, EngineError> {
        Ok(self.manager.add(spec.into_request()?)?)
    }

    /// Daftarkan lagi unduhan yang belum selesai dari sesi sebelumnya, tanpa memulainya.
    /// Berstatus `Failed` kalau `error` diisi, selain itu `Paused`; `resume` melanjutkannya.
    pub fn restore_download(
        &self, spec: DownloadSpec, total_bytes: Option<u64>, downloaded_bytes: u64, resumable: Option<bool>,
        error: Option<String>,
    ) -> Result<u64, EngineError> {
        let saved = SavedProgress { total: total_bytes, downloaded: downloaded_bytes, resumable };
        Ok(self.manager.restore(spec.into_request()?, saved, error)?)
    }

    pub async fn inspect_video(
        &self, url: String, page: String, max_height: Option<u32>, audio: Option<AudioFormat>,
    ) -> Option<VideoPreview> {
        self.runtime.as_ref()?.spawn(async move {
            crate::engine::video_preview(&url, &page, max_height.map(u64::from), audio).await
        }).await.ok().flatten()
    }

    pub fn pause(&self, id: u64) -> Result<(), EngineError> {
        Ok(self.manager.pause(id)?)
    }

    pub fn resume(&self, id: u64) -> Result<(), EngineError> {
        Ok(self.manager.resume(id)?)
    }

    pub fn cancel(&self, id: u64) -> Result<(), EngineError> {
        Ok(self.manager.cancel(id)?)
    }

    pub fn snapshot(&self, id: u64) -> Result<DownloadSnapshot, EngineError> {
        Ok(self.manager.snapshot(id)?.into())
    }

    pub fn snapshots(&self) -> Vec<DownloadSnapshot> {
        self.manager.snapshots().into_iter().map(Into::into).collect()
    }

    /// Mulai menerima permintaan dari native host di soket UNIX `socket_path`.
    /// Folder induknya dibuat dan dibatasi ke 0700, jadi harus folder khusus aplikasi.
    /// Gagal dengan `InvalidState` kalau instance lain sudah mendengarkan di soket itu.
    pub fn start_ipc(&self, socket_path: String, handler: Arc<dyn IpcAddHandler>) -> Result<(), EngineError> {
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| EngineError::Internal("the engine has shut down".to_owned()))?;
        let mut slot = self.ipc.lock().unwrap_or_else(|e| e.into_inner());
        if slot.is_some() {
            return Err(EngineError::InvalidState("IPC is already running".to_owned()));
        }
        let server = runtime.block_on(IpcServer::start(
            Path::new(&socket_path),
            Arc::new(HandlerAdapter(handler)),
            crate::CORE_VERSION.to_owned(),
            IpcConfig::default(),
        ))?;
        *slot = Some(server);
        Ok(())
    }

    /// Berhenti menerima permintaan dan hapus soket. Aman dipanggil berulang.
    pub fn stop_ipc(&self) {
        let server = self.ipc.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let (Some(server), Some(runtime)) = (server, self.runtime.as_ref()) {
            runtime.block_on(server.stop());
        }
    }
}

/// `true` kalau URL adalah halaman situs video yang diunduh lewat yt-dlp (YouTube dll.).
/// Satu-satunya sumber daftar situs; UI memakainya untuk menamai berkas.
#[uniffi::export]
pub fn is_page_url(url: String) -> bool {
    crate::ytdlp::is_extractor_url(&url)
}

/// Versi library, untuk ditampilkan di layar About dan log diagnostik.
#[uniffi::export]
pub fn core_version() -> String {
    crate::CORE_VERSION.to_owned()
}
