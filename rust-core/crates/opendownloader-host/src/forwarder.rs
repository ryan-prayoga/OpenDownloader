//! Meneruskan permintaan extension ke aplikasi lewat soket UNIX, dan membuka aplikasi kalau
//! belum berjalan.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use opendownloader_ipc::client::{self, ClientError};
use opendownloader_ipc::message::{code, Request, Response};

/// Cara membuka aplikasi. Dipisah supaya tes tidak membuka aplikasi sungguhan.
pub trait Launcher {
    fn launch(&self) -> io::Result<()>;
}

#[derive(Debug, Clone)]
pub struct Timeouts {
    /// Batas satu permintaan ke aplikasi.
    pub request: Duration,
    /// Berapa lama menunggu soket muncul setelah aplikasi dibuka.
    pub launch: Duration,
    /// Selang antar percobaan sambung saat menunggu.
    pub poll: Duration,
    /// Batas `LIST_FORMATS`: lebih dari dua percobaan yt-dlp di aplikasi (20 detik per percobaan).
    pub list: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Timeouts { request: Duration::from_secs(5), launch: Duration::from_secs(15), poll: Duration::from_millis(100), list: Duration::from_secs(45) }
    }
}

pub struct Forwarder<L: Launcher> {
    pub socket: PathBuf,
    pub launcher: L,
    pub timeouts: Timeouts,
}

impl<L: Launcher> Forwarder<L> {
    /// Satu frame JSON dari Chrome menjadi satu balasan.
    pub fn handle(&self, frame: &[u8]) -> Response {
        match Request::decode(frame) {
            Err(error) => Response { ok: false, error: Some(error), ..Response::default() },
            Ok(Request::Ping) => self.ping(),
            Ok(request @ Request::ListFormats(_)) => self.list_formats(&request),
            Ok(request) => self.forward(&request),
        }
    }

    /// Menjawab selalu `ok`; status aplikasi hanya informasi dan tidak pernah membuka aplikasi.
    fn ping(&self) -> Response {
        let mut response = Response {
            ok: true,
            action: Some("PONG".to_owned()),
            host_version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            ..Response::default()
        };
        let timeout = self.timeouts.request.min(Duration::from_secs(1));
        match client::request(&self.socket, &Request::Ping, timeout) {
            Ok(app) if app.ok => {
                response.app_running = Some(true);
                response.app_version = app.app_version;
            }
            _ => response.app_running = Some(false),
        }
        response
    }

    /// Dipicu hanya karena menu dibuka: tidak pernah membuka aplikasi. Aplikasi menjalankan yt-dlp
    /// (bisa dua kali kalau cookie ditolak), jadi batas waktunya lebih panjang.
    fn list_formats(&self, request: &Request) -> Response {
        client::request(&self.socket, request, self.timeouts.list)
            .unwrap_or_else(|e| Response::error(code::APP_UNAVAILABLE, e.to_string()))
    }

    fn forward(&self, request: &Request) -> Response {
        match client::request(&self.socket, request, self.timeouts.request) {
            Ok(response) => response,
            Err(ClientError::Connect(_)) => self.launch_and_retry(request),
            Err(other) => Response::error(code::APP_UNAVAILABLE, other.to_string()),
        }
    }

    /// Aplikasi belum mendengarkan: buka sekali, lalu coba sambung sampai batas waktu.
    fn launch_and_retry(&self, request: &Request) -> Response {
        if let Err(e) = self.launcher.launch() {
            return Response::error(code::APP_UNAVAILABLE, format!("tidak bisa membuka OpenDownloader: {e}"));
        }
        let deadline = Instant::now() + self.timeouts.launch;
        loop {
            match client::request(&self.socket, request, self.timeouts.request) {
                Ok(response) => return response,
                Err(ClientError::Connect(_)) if Instant::now() < deadline => std::thread::sleep(self.timeouts.poll),
                Err(ClientError::Connect(_)) => {
                    return Response::error(
                        code::APP_UNAVAILABLE,
                        format!("OpenDownloader tidak merespons dalam {} detik", self.timeouts.launch.as_secs().max(1)),
                    )
                }
                Err(other) => return Response::error(code::APP_UNAVAILABLE, other.to_string()),
            }
        }
    }
}

/// Membuka aplikasi dengan `open`: bundel yang memuat biner ini kalau ada, kalau tidak lewat bundle ID.
pub struct OpenCommandLauncher {
    pub bundle: Option<PathBuf>,
}

impl Launcher for OpenCommandLauncher {
    fn launch(&self) -> io::Result<()> {
        let mut command = std::process::Command::new("/usr/bin/open");
        match &self.bundle {
            Some(path) => command.arg(path),
            None => command.args(["-b", "dev.opendownloader.app"]),
        };
        let status = command.status()?;
        if status.success() { Ok(()) } else { Err(io::Error::other(format!("open berakhir dengan {status}"))) }
    }
}

/// `…/OpenDownloader.app` dari path biner di `…/OpenDownloader.app/Contents/MacOS/<biner>`.
pub fn app_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    let named = |p: &Path, name: &str| p.file_name().is_some_and(|n| n == name);
    (named(macos, "MacOS") && named(contents, "Contents") && bundle.extension().is_some_and(|e| e == "app"))
        .then(|| bundle.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use opendownloader_ipc::framing::{read_frame, write_frame};
    use std::cell::{Cell, RefCell};
    use std::os::unix::net::UnixListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    fn socket_path() -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        PathBuf::from(format!("/tmp/odl-host-{}-{}.sock", std::process::id(), N.fetch_add(1, Ordering::SeqCst)))
    }

    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    /// Aplikasi palsa: membalas `Ping` dengan versi dan `AddDownload` dengan id 7, atau menolak.
    fn spawn_app(path: &Path, reject: Option<&'static str>) -> (Arc<Mutex<Vec<Request>>>, std::thread::JoinHandle<()>) {
        let listener = UnixListener::bind(path).unwrap();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&seen);
        let handle = std::thread::spawn(move || {
            // Satu koneksi per tes.
            let Some(Ok(mut stream)) = listener.incoming().next() else { return };
            let Ok(Some(frame)) = read_frame(&mut stream, 1 << 20) else { return };
            let request = Request::decode(&frame).unwrap();
            log.lock().unwrap().push(request.clone());
            let response = match (request, reject) {
                (Request::Ping, _) => Response { ok: true, action: Some("PONG".into()), app_version: Some("1.2.3".into()), ..Response::default() },
                (Request::ListFormats(_), _) => Response::error(code::REJECTED, "tidak dipakai tes ini"),
                (_, Some(message)) => Response::error(code::REJECTED, message),
                (_, None) => Response { ok: true, action: Some("ADD_DOWNLOAD".into()), id: Some(7), ..Response::default() },
            };
            write_frame(&mut stream, &response.to_json()).unwrap();
        });
        (seen, handle)
    }

    struct CountingLauncher {
        calls: Cell<usize>,
        on_launch: RefCell<Option<Box<dyn FnOnce()>>>,
        fail: bool,
    }

    impl CountingLauncher {
        fn new() -> Self {
            CountingLauncher { calls: Cell::new(0), on_launch: RefCell::new(None), fail: false }
        }
    }

    impl Launcher for &CountingLauncher {
        fn launch(&self) -> io::Result<()> {
            self.calls.set(self.calls.get() + 1);
            if self.fail {
                return Err(io::Error::other("tidak bisa membuka"));
            }
            if let Some(f) = self.on_launch.borrow_mut().take() {
                f();
            }
            Ok(())
        }
    }

    fn forwarder<'a>(socket: &Path, launcher: &'a CountingLauncher) -> Forwarder<&'a CountingLauncher> {
        Forwarder {
            socket: socket.to_owned(),
            launcher,
            timeouts: Timeouts { request: Duration::from_secs(2), launch: Duration::from_millis(600), poll: Duration::from_millis(20), list: Duration::from_secs(3) },
        }
    }

    const LIST: &[u8] = br#"{"action":"LIST_FORMATS","payload":{"url":"https://youtu.be/x"}}"#;

    #[test]
    fn listing_formats_never_launches_the_app() {
        let socket = socket_path();
        let launcher = CountingLauncher::new();
        let response = forwarder(&socket, &launcher).handle(LIST);
        assert_eq!(response.error.unwrap().code, code::APP_UNAVAILABLE);
        assert_eq!(launcher.calls.get(), 0, "membuka menu tidak boleh membuka aplikasi");
    }

    /// Aplikasi menjawab daftar kualitas lebih lambat dari batas permintaan biasa.
    #[test]
    fn listing_formats_waits_longer_than_a_normal_request() {
        let socket = socket_path();
        let _cleanup = Cleanup(socket.clone());
        let listener = UnixListener::bind(&socket).unwrap();
        let app = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            read_frame(&mut stream, 1 << 20).unwrap().unwrap();
            std::thread::sleep(Duration::from_millis(500));
            let reply = Response { ok: true, action: Some("LIST_FORMATS".into()), ..Response::default() };
            write_frame(&mut stream, &reply.to_json()).unwrap();
        });
        let launcher = CountingLauncher::new();
        let mut forwarder = forwarder(&socket, &launcher);
        forwarder.timeouts.request = Duration::from_millis(100);

        assert!(forwarder.handle(LIST).ok);
        app.join().unwrap();
    }

    const ADD: &[u8] = br#"{"action":"ADD_DOWNLOAD","payload":{"url":"https://x.com/a.zip","cookies":"s=1"}}"#;

    #[test]
    fn ping_reports_host_and_app_versions_when_the_app_is_running() {
        let path = socket_path();
        let _c = Cleanup(path.clone());
        let (_seen, app) = spawn_app(&path, None);
        let launcher = CountingLauncher::new();
        let r = forwarder(&path, &launcher).handle(br#"{"action":"PING"}"#);
        app.join().unwrap();
        assert!(r.ok);
        assert_eq!(r.action.as_deref(), Some("PONG"));
        assert_eq!(r.host_version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(r.app_running, Some(true));
        assert_eq!(r.app_version.as_deref(), Some("1.2.3"));
        assert_eq!(launcher.calls.get(), 0);
    }

    #[test]
    fn ping_never_launches_the_app() {
        let launcher = CountingLauncher::new();
        let r = forwarder(Path::new("/tmp/odl-host-nobody.sock"), &launcher).handle(br#"{"action":"PING"}"#);
        assert!(r.ok, "ping harus tetap ok walau aplikasi mati");
        assert_eq!(r.app_running, Some(false));
        assert_eq!(r.app_version, None);
        assert_eq!(launcher.calls.get(), 0);
    }

    #[test]
    fn add_download_is_forwarded_and_the_apps_id_is_returned() {
        let path = socket_path();
        let _c = Cleanup(path.clone());
        let (seen, app) = spawn_app(&path, None);
        let launcher = CountingLauncher::new();
        let r = forwarder(&path, &launcher).handle(ADD);
        app.join().unwrap();
        assert!(r.ok, "{r:?}");
        assert_eq!(r.id, Some(7));
        assert_eq!(launcher.calls.get(), 0);
        assert!(matches!(seen.lock().unwrap().as_slice(), [Request::AddDownload(a)] if a.url == "https://x.com/a.zip" && a.cookies.as_deref() == Some("s=1")));
        assert!(!String::from_utf8(r.to_json()).unwrap().contains("s=1"), "balasan tidak boleh memantulkan cookie");
    }

    #[test]
    fn a_stopped_app_is_launched_and_the_request_then_succeeds() {
        let path = socket_path();
        let _c = Cleanup(path.clone());
        let launcher = CountingLauncher::new();
        let app_handle = Arc::new(Mutex::new(None));
        {
            let (path, slot) = (path.clone(), Arc::clone(&app_handle));
            // "Aplikasi" baru mendengarkan 150 ms setelah diluncurkan.
            *launcher.on_launch.borrow_mut() = Some(Box::new(move || {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(150));
                    *slot.lock().unwrap() = Some(spawn_app(&path, None));
                });
            }));
        }
        let r = forwarder(&path, &launcher).handle(ADD);
        assert!(r.ok, "{r:?}");
        assert_eq!(r.id, Some(7));
        assert_eq!(launcher.calls.get(), 1, "aplikasi hanya boleh dibuka sekali");
        let started_app = app_handle.lock().unwrap().take();
        if let Some((_, h)) = started_app {
            h.join().unwrap();
        }
    }

    #[test]
    fn an_app_that_never_starts_gives_app_unavailable_after_the_launch_timeout() {
        let launcher = CountingLauncher::new();
        let started = std::time::Instant::now();
        let r = forwarder(Path::new("/tmp/odl-host-never.sock"), &launcher).handle(ADD);
        assert!(!r.ok);
        assert_eq!(r.error.unwrap().code, code::APP_UNAVAILABLE);
        assert_eq!(launcher.calls.get(), 1);
        assert!(started.elapsed() >= Duration::from_millis(500) && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn a_launcher_failure_is_reported_immediately() {
        let mut launcher = CountingLauncher::new();
        launcher.fail = true;
        let started = std::time::Instant::now();
        let r = forwarder(Path::new("/tmp/odl-host-never2.sock"), &launcher).handle(ADD);
        assert_eq!(r.error.unwrap().code, code::APP_UNAVAILABLE);
        assert!(started.elapsed() < Duration::from_millis(400));
    }

    #[test]
    fn app_rejections_are_passed_through() {
        let path = socket_path();
        let _c = Cleanup(path.clone());
        let (_seen, app) = spawn_app(&path, Some("tujuan sedang dipakai"));
        let launcher = CountingLauncher::new();
        let r = forwarder(&path, &launcher).handle(ADD);
        app.join().unwrap();
        let e = r.error.unwrap();
        assert_eq!((e.code.as_str(), e.message.as_str()), (code::REJECTED, "tujuan sedang dipakai"));
    }

    #[test]
    fn bad_requests_are_answered_locally_without_touching_the_app() {
        let launcher = CountingLauncher::new();
        let f = forwarder(Path::new("/tmp/odl-host-never3.sock"), &launcher);
        assert_eq!(f.handle(b"garbage").error.unwrap().code, code::INVALID_JSON);
        assert_eq!(f.handle(br#"{"action":"FORMAT_DISK"}"#).error.unwrap().code, code::UNKNOWN_ACTION);
        assert_eq!(f.handle(br#"{"action":"ADD_DOWNLOAD","payload":{"url":"file:///etc/passwd"}}"#).error.unwrap().code, code::INVALID_PAYLOAD);
        assert_eq!(launcher.calls.get(), 0);
    }

    #[test]
    fn bundle_path_is_derived_from_the_executable_location() {
        let exe = Path::new("/Applications/OpenDownloader.app/Contents/MacOS/opendownloader-host");
        assert_eq!(app_bundle_from_exe(exe), Some(PathBuf::from("/Applications/OpenDownloader.app")));
        assert_eq!(app_bundle_from_exe(Path::new("/usr/local/bin/opendownloader-host")), None);
        assert_eq!(app_bundle_from_exe(Path::new("/x/Contents/MacOS/host")), None, "induknya harus berakhiran .app");
    }
}
