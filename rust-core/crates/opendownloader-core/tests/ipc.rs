use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use opendownloader_core::error::Error;
use opendownloader_core::ipc_server::{AddHandler, IpcConfig, IpcServer};
use opendownloader_ipc::client::{request, ClientError};
use opendownloader_ipc::framing::{read_frame, write_frame};
use opendownloader_ipc::message::{code, AddDownload, ListFormats, Request, Response};

#[derive(Default)]
struct Recorder {
    seen: Mutex<Vec<AddDownload>>,
    reject: Mutex<Option<String>>,
    next_id: AtomicUsize,
}

impl AddHandler for Recorder {
    fn add_download(&self, request: AddDownload) -> Result<u64, String> {
        if let Some(message) = self.reject.lock().unwrap().clone() {
            return Err(message);
        }
        self.seen.lock().unwrap().push(request);
        Ok(100 + self.next_id.fetch_add(1, Ordering::SeqCst) as u64)
    }
}

struct Env {
    dir: PathBuf,
    socket: PathBuf,
    handler: Arc<Recorder>,
    server: Option<IpcServer>,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn unique_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    PathBuf::from(format!("/tmp/odl-core-ipc-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)))
}

async fn start_with(config: IpcConfig) -> Env {
    let dir = unique_dir();
    let socket = dir.join("ipc.sock");
    let handler = Arc::new(Recorder::default());
    let server = IpcServer::start(&socket, handler.clone(), "9.9.9".to_owned(), config).await.unwrap();
    Env { dir, socket, handler, server: Some(server) }
}

async fn start() -> Env {
    start_with(IpcConfig::default()).await
}

async fn call(socket: &Path, req: Request) -> Result<Response, ClientError> {
    let socket = socket.to_owned();
    tokio::task::spawn_blocking(move || request(&socket, &req, Duration::from_secs(3))).await.unwrap()
}

fn add(url: &str) -> AddDownload {
    AddDownload { url: url.into(), filename: None, referrer: None, cookies: None, user_agent: None, audio_format: None, max_height: None }
}

#[tokio::test(flavor = "multi_thread")]
async fn list_formats_is_answered_by_the_server_without_the_add_handler() {
    let tools = tempfile::tempdir().unwrap();
    let ytdlp = tools.path().join("yt-dlp");
    std::fs::write(&ytdlp, "#!/bin/sh\necho '{\"formats\":[{\"vcodec\":\"h264\",\"width\":1280,\"height\":720}]}'\n").unwrap();
    std::fs::set_permissions(&ytdlp, std::fs::Permissions::from_mode(0o755)).unwrap();
    let env = start_with(IpcConfig { ytdlp: Some(ytdlp), ..IpcConfig::default() }).await;

    let ok = call(&env.socket, Request::ListFormats(ListFormats { url: "https://youtu.be/x".into(), cookies: None })).await.unwrap();
    assert!(ok.ok, "{ok:?}");
    assert_eq!(ok.action.as_deref(), Some("LIST_FORMATS"));
    assert_eq!(ok.formats.unwrap().iter().map(|f| f.height).collect::<Vec<_>>(), [720]);

    let rejected = call(&env.socket, Request::ListFormats(ListFormats { url: "https://example.com/a".into(), cookies: None })).await.unwrap();
    assert_eq!(rejected.error.unwrap().code, code::REJECTED);
    assert!(env.handler.seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn ping_reports_the_app_version() {
    let env = start().await;
    let r = call(&env.socket, Request::Ping).await.unwrap();
    assert!(r.ok);
    assert_eq!(r.action.as_deref(), Some("PONG"));
    assert_eq!(r.app_version.as_deref(), Some("9.9.9"));
}

#[tokio::test(flavor = "multi_thread")]
async fn add_download_reaches_the_handler_with_every_field_and_returns_the_id() {
    let env = start().await;
    let mut a = add("https://x.com/a.zip");
    a.filename = Some("a.zip".into());
    a.referrer = Some("https://x.com/".into());
    a.cookies = Some("s=1".into());
    a.user_agent = Some("UA".into());

    let r = call(&env.socket, Request::AddDownload(a.clone())).await.unwrap();

    assert!(r.ok, "{r:?}");
    assert_eq!(r.action.as_deref(), Some("ADD_DOWNLOAD"));
    assert_eq!(r.id, Some(100));
    assert_eq!(env.handler.seen.lock().unwrap().as_slice(), &[a]);
}

#[tokio::test(flavor = "multi_thread")]
async fn handler_rejections_are_reported_with_their_message() {
    let env = start().await;
    *env.handler.reject.lock().unwrap() = Some("sudah ada".to_owned());
    let r = call(&env.socket, Request::AddDownload(add("https://x.com/a"))).await.unwrap();
    assert!(!r.ok);
    let e = r.error.unwrap();
    assert_eq!((e.code.as_str(), e.message.as_str()), (code::REJECTED, "sudah ada"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_app_revalidates_requests_instead_of_trusting_the_host() {
    let env = start().await;
    // Klien jahat mengirim frame mentah yang tidak akan lolos validasi.
    let socket = env.socket.clone();
    let reply = tokio::task::spawn_blocking(move || {
        let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
        write_frame(&mut s, br#"{"action":"ADD_DOWNLOAD","payload":{"url":"file:///etc/passwd"}}"#).unwrap();
        Response::from_json(&read_frame(&mut s, 4096).unwrap().unwrap()).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(reply.error.unwrap().code, code::INVALID_PAYLOAD);
    assert!(env.handler.seen.lock().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn several_requests_can_share_one_connection() {
    let env = start().await;
    let socket = env.socket.clone();
    let ids = tokio::task::spawn_blocking(move || {
        let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
        (0..3)
            .map(|i| {
                write_frame(&mut s, &Request::AddDownload(add(&format!("https://x.com/{i}"))).encode()).unwrap();
                Response::from_json(&read_frame(&mut s, 4096).unwrap().unwrap()).unwrap().id.unwrap()
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    assert_eq!(ids, vec![100, 101, 102]);
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_frames_are_refused_and_the_connection_closed() {
    let env = start_with(IpcConfig { max_request_bytes: 1024, ..IpcConfig::default() }).await;
    let socket = env.socket.clone();
    let (reply, after) = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
        s.write_all(&(1_000_000u32).to_ne_bytes()).unwrap();
        let reply = Response::from_json(&read_frame(&mut s, 4096).unwrap().unwrap()).unwrap();
        (reply, read_frame(&mut s, 4096).unwrap())
    })
    .await
    .unwrap();
    assert_eq!(reply.error.unwrap().code, code::FRAME_TOO_LARGE);
    assert!(after.is_none(), "koneksi harus ditutup");
}

#[tokio::test(flavor = "multi_thread")]
async fn idle_connections_are_closed() {
    let env = start_with(IpcConfig { idle_timeout: Duration::from_millis(150), ..IpcConfig::default() }).await;
    let socket = env.socket.clone();
    let closed = tokio::task::spawn_blocking(move || {
        let mut s = std::os::unix::net::UnixStream::connect(socket).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        read_frame(&mut s, 4096).map(|f| f.is_none()).unwrap_or(false)
    })
    .await
    .unwrap();
    assert!(closed, "server harus menutup koneksi yang diam");
}

#[tokio::test(flavor = "multi_thread")]
async fn many_concurrent_clients_are_all_served() {
    let env = start().await;
    let tasks: Vec<_> = (0..40)
        .map(|i| {
            let socket = env.socket.clone();
            tokio::spawn(async move { call(&socket, Request::AddDownload(add(&format!("https://x.com/{i}")))).await })
        })
        .collect();
    for t in tasks {
        assert!(t.await.unwrap().unwrap().ok);
    }
    assert_eq!(env.handler.seen.lock().unwrap().len(), 40);
}

#[tokio::test(flavor = "multi_thread")]
async fn socket_and_folder_are_private_to_the_owner() {
    let env = start().await;
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&env.socket), 0o600);
    assert_eq!(mode(&env.dir), 0o700);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_server_on_a_live_socket_is_refused() {
    let env = start().await;
    let err = IpcServer::start(&env.socket, env.handler.clone(), "x".into(), IpcConfig::default()).await.err().unwrap();
    assert!(matches!(err, Error::IpcAlreadyRunning), "{err:?}");
    // Server pertama tidak terganggu.
    assert!(call(&env.socket, Request::Ping).await.unwrap().ok);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stale_socket_file_is_replaced() {
    let dir = unique_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let socket = dir.join("ipc.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap()); // berkas tertinggal, tanpa pendengar
    assert!(socket.exists());

    let handler = Arc::new(Recorder::default());
    let server = IpcServer::start(&socket, handler, "1".into(), IpcConfig::default()).await.unwrap();
    assert!(call(&socket, Request::Ping).await.unwrap().ok);
    server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_removes_the_socket_and_refuses_new_connections() {
    let mut env = start().await;
    env.server.take().unwrap().stop().await;
    assert!(!env.socket.exists());
    assert!(matches!(call(&env.socket, Request::Ping).await.unwrap_err(), ClientError::Connect(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn overlong_socket_paths_are_rejected_up_front() {
    let path = PathBuf::from(format!("/tmp/{}/ipc.sock", "x".repeat(120)));
    let err = IpcServer::start(&path, Arc::new(Recorder::default()), "1".into(), IpcConfig::default()).await.err().unwrap();
    assert!(matches!(err, Error::InvalidRequest(_)), "{err:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn shared_parent_directories_are_refused_and_left_untouched() {
    let before = std::fs::metadata("/tmp").unwrap().permissions().mode();
    let path = PathBuf::from(format!("/tmp/odl-shared-{}.sock", std::process::id()));
    let err = IpcServer::start(&path, Arc::new(Recorder::default()), "1".into(), IpcConfig::default()).await.err().unwrap();
    assert!(matches!(err, Error::InvalidRequest(_)), "{err:?}");
    assert_eq!(std::fs::metadata("/tmp").unwrap().permissions().mode(), before, "izin /tmp tidak boleh diubah");
    assert!(!path.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_existing_private_directory_is_accepted_and_tightened_to_0700() {
    let dir = unique_dir();
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let socket = dir.join("ipc.sock");
    let server = IpcServer::start(&socket, Arc::new(Recorder::default()), "1".into(), IpcConfig::default()).await.unwrap();
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
