//! Server IPC di soket UNIX: menerima `ADD_DOWNLOAD`/`LIST_FORMATS`/`PING` dari native host Chrome.
//!
//! Keamanan: folder soket 0700 dan berkas soket 0600 (hanya pemilik), UID peer wajib sama dengan
//! UID proses, setiap permintaan divalidasi ulang (host tidak dipercaya), dan ukuran frame,
//! jumlah koneksi, serta waktu diam dibatasi.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use opendownloader_ipc::client::validate_socket_path;
use opendownloader_ipc::framing::MAX_OUTGOING_BYTES;
use opendownloader_ipc::message::{code, AddDownload, Request, Response};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::error::{Error, Result};

/// Dipanggil untuk setiap `ADD_DOWNLOAD` yang lolos validasi. Mengembalikan ID unduhan,
/// atau pesan penolakan yang dibalas apa adanya ke pengirim.
pub trait AddHandler: Send + Sync + 'static {
    fn add_download(&self, request: AddDownload) -> std::result::Result<u64, String>;
}

#[derive(Debug, Clone)]
pub struct IpcConfig {
    /// Koneksi yang diam lebih lama dari ini ditutup.
    pub idle_timeout: Duration,
    pub max_connections: usize,
    /// Batas ukuran satu permintaan.
    pub max_request_bytes: u32,
    /// yt-dlp untuk `LIST_FORMATS`; `None` = cari yang terpasang.
    pub ytdlp: Option<PathBuf>,
}

impl Default for IpcConfig {
    fn default() -> Self {
        IpcConfig { idle_timeout: Duration::from_secs(10), max_connections: 16, max_request_bytes: 1024 * 1024, ytdlp: None }
    }
}

pub struct IpcServer {
    path: PathBuf,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl IpcServer {
    /// Folder induk `path` dibuat kalau belum ada lalu dibatasi ke 0700. Folder yang bukan milik
    /// pengguna atau bisa ditulis grup/lain ditolak, tanpa mengubah izinnya.
    pub async fn start(
        path: &Path,
        handler: Arc<dyn AddHandler>,
        app_version: String,
        config: IpcConfig,
    ) -> Result<IpcServer> {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};

        validate_socket_path(path).map_err(Error::InvalidRequest)?;
        let parent = path
            .parent()
            .ok_or_else(|| Error::InvalidRequest("the socket path has no parent folder".to_owned()))?;
        std::fs::create_dir_all(parent)?;
        // Jangan pernah mengubah izin folder milik orang lain atau folder bersama seperti /tmp.
        let meta = std::fs::metadata(parent)?;
        // SAFETY: geteuid tidak punya prasyarat dan tidak bisa gagal.
        if std::os::unix::fs::MetadataExt::uid(&meta) != unsafe { libc::geteuid() } {
            return Err(Error::InvalidRequest("the socket folder belongs to another user".to_owned()));
        }
        if meta.permissions().mode() & 0o022 != 0 {
            return Err(Error::InvalidRequest("the socket folder is writable by others".to_owned()));
        }
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))?;

        match std::fs::symlink_metadata(path) {
            Ok(meta) => {
                if !meta.file_type().is_socket() {
                    return Err(Error::InvalidRequest("the socket path is taken by another file".to_owned()));
                }
                // Ada pendengar hidup = instance lain; kalau tidak, berkas tertinggal dari proses yang mati.
                if std::os::unix::net::UnixStream::connect(path).is_ok() {
                    return Err(Error::IpcAlreadyRunning);
                }
                std::fs::remove_file(path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }

        let listener = UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;

        let cancel = CancellationToken::new();
        let task = tokio::spawn(accept_loop(
            listener,
            handler,
            Arc::from(app_version),
            config,
            cancel.clone(),
        ));
        Ok(IpcServer { path: path.to_owned(), cancel, task })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Hentikan penerimaan koneksi dan hapus berkas soket.
    pub async fn stop(self) {
        self.cancel.cancel();
        let _ = self.task.await;
        let _ = std::fs::remove_file(&self.path);
    }
}

async fn accept_loop(
    listener: UnixListener,
    handler: Arc<dyn AddHandler>,
    version: Arc<str>,
    config: IpcConfig,
    cancel: CancellationToken,
) {
    let slots = Arc::new(Semaphore::new(config.max_connections.max(1)));
    loop {
        // Koneksi berlebih menunggu giliran di backlog kernel alih-alih ditolak.
        let permit = tokio::select! {
            _ = cancel.cancelled() => return,
            permit = Arc::clone(&slots).acquire_owned() => match permit { Ok(p) => p, Err(_) => return },
        };
        let stream = tokio::select! {
            _ = cancel.cancelled() => return,
            accepted = listener.accept() => match accepted { Ok((stream, _)) => stream, Err(_) => continue },
        };
        tokio::spawn(serve(
            stream,
            Arc::clone(&handler),
            Arc::clone(&version),
            config.clone(),
            cancel.clone(),
            permit,
        ));
    }
}

fn peer_is_this_user(stream: &UnixStream) -> bool {
    // SAFETY: geteuid tidak punya prasyarat dan tidak bisa gagal.
    stream.peer_cred().map(|c| c.uid() == unsafe { libc::geteuid() }).unwrap_or(false)
}

enum ReadError {
    TooLarge,
    Io,
}

/// `Ok(None)` = koneksi ditutup bersih di batas frame.
async fn read_request(stream: &mut UnixStream, max: u32) -> std::result::Result<Option<Vec<u8>>, ReadError> {
    let mut header = [0u8; 4];
    let mut filled = 0;
    while filled < header.len() {
        match stream.read(&mut header[filled..]).await {
            Ok(0) if filled == 0 => return Ok(None),
            Ok(0) => return Err(ReadError::Io),
            Ok(n) => filled += n,
            Err(_) => return Err(ReadError::Io),
        }
    }
    let len = u32::from_ne_bytes(header);
    if len > max {
        return Err(ReadError::TooLarge);
    }
    let mut body = Vec::new();
    (&mut *stream)
        .take(u64::from(len))
        .read_to_end(&mut body)
        .await
        .map_err(|_| ReadError::Io)?;
    if body.len() != len as usize {
        return Err(ReadError::Io);
    }
    Ok(Some(body))
}

async fn write_reply(stream: &mut UnixStream, response: &Response) -> std::io::Result<()> {
    let body = response.to_json();
    if body.len() > MAX_OUTGOING_BYTES {
        return Err(std::io::Error::other("response too large"));
    }
    let mut buf = Vec::with_capacity(4 + body.len());
    buf.extend_from_slice(&(body.len() as u32).to_ne_bytes());
    buf.extend_from_slice(&body);
    stream.write_all(&buf).await?;
    stream.flush().await
}

async fn serve(
    mut stream: UnixStream,
    handler: Arc<dyn AddHandler>,
    version: Arc<str>,
    config: IpcConfig,
    cancel: CancellationToken,
    _slot: OwnedSemaphorePermit,
) {
    if !peer_is_this_user(&stream) {
        return;
    }
    loop {
        let read = tokio::select! {
            _ = cancel.cancelled() => return,
            r = tokio::time::timeout(config.idle_timeout, read_request(&mut stream, config.max_request_bytes)) => r,
        };
        let frame = match read {
            Err(_idle) => return,
            Ok(Ok(Some(frame))) => frame,
            Ok(Ok(None)) | Ok(Err(ReadError::Io)) => return,
            Ok(Err(ReadError::TooLarge)) => {
                // Body belum dibaca sehingga stream tidak bisa disinkronkan ulang: balas lalu tutup.
                let reply = Response::error(code::FRAME_TOO_LARGE, "request too large");
                let _ = write_reply(&mut stream, &reply).await;
                return;
            }
        };
        let response = tokio::select! {
            _ = cancel.cancelled() => return,
            r = respond(&frame, &handler, &version, &config) => r,
        };
        if write_reply(&mut stream, &response).await.is_err() {
            return;
        }
    }
}

async fn respond(frame: &[u8], handler: &Arc<dyn AddHandler>, version: &Arc<str>, config: &IpcConfig) -> Response {
    match Request::decode(frame) {
        Err(error) => Response { ok: false, error: Some(error), ..Response::default() },
        Ok(Request::Ping) => Response {
            ok: true,
            action: Some("PONG".to_owned()),
            app_version: Some(version.to_string()),
            ..Response::default()
        },
        // Dijawab core sendiri: aplikasi (Swift) tidak terlibat karena tidak ada yang diunduh.
        Ok(Request::ListFormats(list)) => {
            match crate::engine::list_video_qualities(&list.url, list.cookies.as_deref(), config.ytdlp.clone()).await {
                Ok(formats) => Response { ok: true, action: Some("LIST_FORMATS".to_owned()), formats: Some(formats), ..Response::default() },
                Err(message) => Response::error(code::REJECTED, message),
            }
        }
        Ok(Request::AddDownload(add)) => {
            let handler = Arc::clone(handler);
            // O handler bisa memblokir (mis. menunggu thread utama aplikasi), jangan di worker async.
            match tokio::task::spawn_blocking(move || handler.add_download(add)).await {
                Ok(Ok(id)) => Response {
                    ok: true,
                    action: Some("ADD_DOWNLOAD".to_owned()),
                    id: Some(id),
                    ..Response::default()
                },
                Ok(Err(message)) => Response::error(code::REJECTED, message),
                Err(_) => Response::error(code::REJECTED, "internal failure while adding the download"),
            }
        }
    }
}
