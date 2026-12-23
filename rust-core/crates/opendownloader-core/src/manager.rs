//! Manajer tugas: siklus hidup unduhan (tambah, jeda, lanjut, batal) di atas `Engine`,
//! dengan snapshot status yang aman dibaca UI kapan saja.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use tokio::runtime::Handle;
use tokio_util::sync::CancellationToken;

use crate::checksum::normalize_sha256;
use crate::engine::{DownloadRequest, Engine, Outcome, Phase, Progress, SavedProgress, SegmentProgress};
use crate::error::{Error, Result};
use crate::http::RequestHeaders;
use crate::speed::SpeedMeter;

pub type TaskId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    /// Sedang berjalan (termasuk probe dan verifikasi). `total_bytes` masih `None` sampai probe selesai.
    Downloading,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl TaskState {
    /// Tidak akan berubah lagi tanpa tindakan pengguna.
    pub fn is_finished(self) -> bool {
        matches!(self, TaskState::Completed | TaskState::Cancelled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub dest: PathBuf,
    pub state: TaskState,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bytes_per_sec: u64,
    /// Lihat `Progress::resumable`.
    pub resumable: Option<bool>,
    /// Hanya terisi selama `state == Downloading`. Lihat `Progress::phase`.
    pub phase: Option<Phase>,
    /// Progres tiap segmen; kosong kalau unduhan tidak bersegmen.
    pub segments: Vec<SegmentProgress>,
    /// Pesan kegagalan terakhir; hanya terisi saat `state == Failed`.
    pub error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    None,
    Pause,
    Cancel,
}

struct Inner {
    state: TaskState,
    /// Alasan `cancel` dipicu; menentukan status akhir saat engine berhenti.
    intent: Intent,
    cancel: CancellationToken,
    error: Option<String>,
    speed: SpeedMeter,
}

struct Task {
    id: TaskId,
    request: DownloadRequest,
    progress: Arc<Progress>,
    inner: Mutex<Inner>,
}

impl Task {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Mutex teracuni hanya kalau ada panic saat memegang kunci; field-nya tetap valid.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Manager {
    engine: Arc<Engine>,
    handle: Handle,
    tasks: Mutex<HashMap<TaskId, Arc<Task>>>,
    next_id: AtomicU64,
    epoch: Instant,
}

impl Manager {
    pub fn new(engine: Arc<Engine>, handle: Handle) -> Manager {
        Manager {
            engine,
            handle,
            tasks: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            epoch: Instant::now(),
        }
    }

    fn tasks(&self) -> MutexGuard<'_, HashMap<TaskId, Arc<Task>>> {
        self.tasks.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn get(&self, id: TaskId) -> Result<Arc<Task>> {
        self.tasks().get(&id).cloned().ok_or(Error::UnknownTask(id))
    }

    /// Mulai unduhan baru. Menolak `dest` yang sedang dipakai unduhan lain yang belum selesai.
    pub fn add(&self, request: DownloadRequest) -> Result<TaskId> {
        let task = self.insert(request, Progress::default(), TaskState::Downloading, None)?;
        let id = task.id;
        self.spawn(task);
        Ok(id)
    }

    /// Daftarkan lagi unduhan dari sesi sebelumnya tanpa memulainya: `Failed` kalau ada `error`,
    /// selain itu `Paused`. `resume` melanjutkannya dari data parsial yang masih ada.
    pub fn restore(&self, request: DownloadRequest, saved: SavedProgress, error: Option<String>) -> Result<TaskId> {
        let progress = Progress::default();
        self.engine.load_saved_progress(&request, &saved, &progress);
        let state = if error.is_some() { TaskState::Failed } else { TaskState::Paused };
        Ok(self.insert(request, progress, state, error)?.id)
    }

    fn insert(
        &self, request: DownloadRequest, progress: Progress, state: TaskState, error: Option<String>,
    ) -> Result<Arc<Task>> {
        // Validasi lebih dulu supaya permintaan cacat ditolak langsung dan tidak jadi tugas `Failed`.
        RequestHeaders::new(&request.headers)?;
        if let Some(sha256) = &request.expected_sha256 {
            normalize_sha256(sha256)?;
        }

        let mut tasks = self.tasks();
        let in_use = tasks.values().any(|t| {
            t.request.dest == request.dest && !t.lock().state.is_finished()
        });
        if in_use {
            return Err(Error::InvalidRequest("another download is using this destination".to_owned()));
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let task = Arc::new(Task {
            id,
            request,
            progress: Arc::new(progress),
            inner: Mutex::new(Inner {
                state,
                intent: Intent::None,
                cancel: CancellationToken::new(),
                error,
                speed: SpeedMeter::new(),
            }),
        });
        tasks.insert(id, Arc::clone(&task));
        Ok(task)
    }

    /// Jeda unduhan yang sedang berjalan. Idempoten pada unduhan yang sudah `Paused`.
    pub fn pause(&self, id: TaskId) -> Result<()> {
        let task = self.get(id)?;
        let mut inner = task.lock();
        match inner.state {
            TaskState::Paused => Ok(()),
            TaskState::Downloading => {
                if inner.intent == Intent::None {
                    inner.intent = Intent::Pause;
                }
                inner.cancel.cancel();
                Ok(())
            }
            other => Err(Error::InvalidState(format!("cannot pause while {other:?}"))),
        }
    }

    /// Lanjutkan unduhan `Paused`, atau coba lagi unduhan `Failed`.
    pub fn resume(&self, id: TaskId) -> Result<()> {
        let task = self.get(id)?;
        {
            let mut inner = task.lock();
            match inner.state {
                TaskState::Paused | TaskState::Failed => {
                    inner.state = TaskState::Downloading;
                    inner.intent = Intent::None;
                    inner.cancel = CancellationToken::new();
                    inner.error = None;
                    inner.speed = SpeedMeter::new();
                }
                other => return Err(Error::InvalidState(format!("cannot resume while {other:?}"))),
            }
        }
        self.spawn(task);
        Ok(())
    }

    /// Batalkan dan hapus data parsial. Idempoten pada unduhan yang sudah `Cancelled`.
    pub fn cancel(&self, id: TaskId) -> Result<()> {
        let task = self.get(id)?;
        let mut inner = task.lock();
        match inner.state {
            TaskState::Cancelled => Ok(()),
            TaskState::Downloading => {
                // Status akhir ditetapkan oleh tugas yang sedang berjalan setelah engine berhenti.
                inner.intent = Intent::Cancel;
                inner.cancel.cancel();
                Ok(())
            }
            TaskState::Paused | TaskState::Failed => {
                self.engine.discard(&task.request.dest)?;
                inner.state = TaskState::Cancelled;
                inner.error = None;
                Ok(())
            }
            TaskState::Completed => Err(Error::InvalidState("the download is already complete".to_owned())),
        }
    }

    pub fn snapshot(&self, id: TaskId) -> Result<TaskSnapshot> {
        let task = self.get(id)?;
        Ok(self.snapshot_of(&task))
    }

    /// Semua tugas, urut menurut id.
    pub fn snapshots(&self) -> Vec<TaskSnapshot> {
        let mut tasks: Vec<Arc<Task>> = self.tasks().values().cloned().collect();
        tasks.sort_by_key(|t| t.id);
        tasks.iter().map(|t| self.snapshot_of(t)).collect()
    }

    fn snapshot_of(&self, task: &Task) -> TaskSnapshot {
        let mut inner = task.lock();
        let downloaded = task.progress.downloaded();
        let speed = if inner.state == TaskState::Downloading {
            inner.speed.sample(self.epoch.elapsed(), downloaded)
        } else {
            0
        };
        TaskSnapshot {
            id: task.id,
            dest: task.progress.final_path().unwrap_or_else(|| task.request.dest.clone()),
            state: inner.state,
            total_bytes: task.progress.total(),
            downloaded_bytes: downloaded,
            speed_bytes_per_sec: speed,
            resumable: task.progress.resumable(),
            phase: task.progress.phase().filter(|_| inner.state == TaskState::Downloading),
            segments: task.progress.segments(),
            error: inner.error.clone(),
        }
    }

    /// Jalankan engine untuk `task` di runtime dan tetapkan status akhirnya.
    fn spawn(&self, task: Arc<Task>) {
        let engine = Arc::clone(&self.engine);
        let token = task.lock().cancel.clone();
        self.handle.spawn(async move {
            let result = engine
                .download(task.request.clone(), Arc::clone(&task.progress), token)
                .await;

            let intent = std::mem::replace(&mut task.lock().intent, Intent::None);
            let (state, error, discard) = match (result, intent) {
                (Ok(Outcome::Completed { .. }), _) => (TaskState::Completed, None, false),
                (Ok(Outcome::Stopped), Intent::Cancel) | (Err(_), Intent::Cancel) => {
                    (TaskState::Cancelled, None, true)
                }
                (Ok(Outcome::Stopped), _) => (TaskState::Paused, None, false),
                (Err(e), _) => (TaskState::Failed, Some(e.to_string()), false),
            };

            // Berkas dihapus sebelum status berubah, supaya pengamat yang melihat
            // `Cancelled` tidak menemukan sisa data.
            if discard {
                let (engine, dest) = (Arc::clone(&engine), task.request.dest.clone());
                let _ = tokio::task::spawn_blocking(move || engine.discard(&dest)).await;
            }
            let mut inner = task.lock();
            inner.state = state;
            inner.error = error;
        });
    }
}
